use super::*;

impl ShellGuiState {
    pub(super) fn is_scrollbar_hit_id(id: &str) -> bool {
        let base = id.strip_suffix(":track").unwrap_or(id);
        base == "scrollbar" || base == "sidebar-scrollbar" || base.ends_with("-scrollbar")
    }

    pub(super) fn scrollbar_params_for(
        &self,
        hit_id: &str,
        hit_rect: Rect,
    ) -> Option<(Rect, f32, f32)> {
        let base_id = hit_id.strip_suffix(":track").unwrap_or(hit_id);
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
            PanelId::Launcher => {
                let cats = self.launcher_categories();
                let max_body =
                    self.panel_max_body_size(self.last_panel_monitor.0, self.last_panel_monitor.1);
                let metrics = parity_bridge::launcher_metrics_for_sized(
                    &self.settings.config,
                    &cats,
                    self.launcher_section,
                    self.launcher.results().len(),
                    Some(max_body),
                );
                let vp = if track_rect.height >= metrics.list_viewport.height * 0.5 {
                    track_rect
                } else {
                    metrics.list_viewport
                };
                Some((vp, metrics.content_extent, self.launcher.pixel_scroll))
            }
            PanelId::ControlCenter | PanelId::Notifications => {
                if base_id == "sidebar-scrollbar" {
                    Some((
                        track_rect,
                        track_rect.height + 600.0,
                        self.cc_sidebar_scroll,
                    ))
                } else {
                    Some((track_rect, track_rect.height + 2000.0, self.cc_scroll))
                }
            }
            PanelId::Custom(name) if name == "settings" => {
                if base_id == "sidebar-scrollbar" {
                    Some((
                        track_rect,
                        parity_session::settings_sidebar_extent(),
                        self.settings_sidebar_scroll,
                    ))
                } else {
                    Some((
                        track_rect,
                        self.settings_content_extent(),
                        self.settings_scroll,
                    ))
                }
            }
            PanelId::Clipboard => {
                if track_rect.x >= 290.0 {
                    Some((
                        track_rect,
                        track_rect.height + 4000.0,
                        self.clipboard_preview_scroll,
                    ))
                } else {
                    let max_scroll = self.clipboard_indices().len().saturating_sub(6) as f32 * 52.0;
                    Some((
                        track_rect,
                        track_rect.height + max_scroll,
                        self.clipboard_scroll,
                    ))
                }
            }
            PanelId::Calendar => Some((
                track_rect,
                track_rect.height + 1200.0,
                self.calendar_agenda_scroll,
            )),
            PanelId::Custom(name) if name == "wallpaper" => {
                let rows = self
                    .wallpaper_panel
                    .filtered_indices()
                    .len()
                    .div_ceil(5)
                    .saturating_sub(1) as f32;
                let max_scroll = rows * 120.0;
                Some((
                    track_rect,
                    track_rect.height + max_scroll,
                    self.wallpaper_panel.scroll_offset as f32 * 120.0,
                ))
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
            PanelId::Custom(name) if name == "vm" => Some((
                track_rect,
                track_rect.height + self.vm_hub_max_scroll(),
                self.vm_hub_scroll,
            )),
            _ => None,
        }
    }

    fn apply_scrollbar_offset(&mut self, base_id: &str, viewport_x: f32, next_offset: f32) -> bool {
        let next = next_offset.max(0.0);
        match self.panel_manager.active().cloned() {
            Some(PanelId::Launcher) => {
                let cats = self.launcher_categories();
                let max_body =
                    self.panel_max_body_size(self.last_panel_monitor.0, self.last_panel_monitor.1);
                let metrics = parity_bridge::launcher_metrics_for_sized(
                    &self.settings.config,
                    &cats,
                    self.launcher_section,
                    self.launcher.results().len(),
                    Some(max_body),
                );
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
                    let clamped = next.clamp(0.0, 2000.0);
                    let changed = (clamped - self.cc_scroll).abs() > 0.05;
                    self.cc_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                }
            }
            Some(PanelId::Custom(name)) if name == "settings" => {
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
                if viewport_x >= 290.0 {
                    let clamped = next.clamp(0.0, 4000.0);
                    let changed = (clamped - self.clipboard_preview_scroll).abs() > 0.05;
                    self.clipboard_preview_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                } else {
                    let max_scroll = self.clipboard_indices().len().saturating_sub(6) as f32 * 52.0;
                    let clamped = next.clamp(0.0, max_scroll);
                    let changed = (clamped - self.clipboard_scroll).abs() > 0.05;
                    self.clipboard_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                }
            }
            Some(PanelId::Calendar) => {
                let clamped = next.clamp(0.0, 1200.0);
                let changed = (clamped - self.calendar_agenda_scroll).abs() > 0.05;
                self.calendar_agenda_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name)) if name == "wallpaper" => {
                let rows = self
                    .wallpaper_panel
                    .filtered_indices()
                    .len()
                    .div_ceil(5)
                    .saturating_sub(1);
                let next_row = ((next / 120.0).round() as usize).min(rows);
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
            Some(PanelId::Custom(name)) if name == "vm" => {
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
        if !Self::is_scrollbar_hit_id(&hit.id) {
            return false;
        }
        let Some((viewport, extent, current_offset)) = self.scrollbar_params_for(&hit.id, hit.rect)
        else {
            return false;
        };
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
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
        if let Some(base_id) = hit.id.strip_suffix(":track") {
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

    pub(super) fn handle_panel_input(&mut self, event: &InputEvent) -> Option<bool> {
        if self.locked
            || self.rendered_panel.is_none()
            || self.rendered_panel.as_ref() != self.panel_manager.active()
        {
            return None;
        }
        if matches!(event, InputEvent::Release { .. }) && self.active_scrollbar.is_some() {
            if let Some(mut drag) = self.active_scrollbar.take() {
                drag.scrollbar
                    .release_thumb(!self.settings.config.shell.animation.enabled);
            }
            self.mark_panel_dirty();
            return Some(true);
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
        let hovered_hit = position.and_then(|position| self.panel_hit(position));
        let hovered = hovered_hit.map(|hit| hit.id.clone());
        let glidable = hovered_hit
            .filter(|hit| is_glidable_panel_hit(hit))
            .map(|hit| (hit.id.clone(), hit.rect));
        self.motion
            .notify_panel_hover(glidable.as_ref().map(|(id, rect)| (id.as_str(), *rect)));
        let changed = self.panel_hover != hovered;
        self.panel_hover = hovered;
        if changed {
            self.mark_panel_dirty();
        }
        Some(changed)
    }

    pub(super) fn panel_hit(&self, position: Point) -> Option<&HitRegion> {
        self.last_panel_hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(position))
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
                let Some(path) =
                    parity_session::setting_resolved_path(index, &self.settings.config)
                else {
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

    pub(super) fn parity_control_action(&mut self, id: &str) -> Option<ControlCenterAction> {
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
                self.avatar_dialog_query.clear();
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
                    let password = prompt.password.value().to_owned();
                    let username = prompt.username.value().to_owned();
                    if let Some(ap_path) = prompt.ap_path {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::WifiConnect {
                                ap_path,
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
                self.dirty = true;
                return None;
            }
            "cc-cal-today" => {
                let (y, m, d) = current_local_ymd();
                self.cc_cal_year = y;
                self.cc_cal_month = m;
                self.cc_cal_today = Some(d);
                self.cc_cal_selected_day = Some(d);
                self.dirty = true;
                return None;
            }
            "weather-refresh" => {
                self.cc_weather_refresh_requested = true;
                self.dirty = true;
                return None;
            }
            "weather-forecast-mode:0" => {
                self.cc_weather_forecast_mode = 0;
                self.dirty = true;
                return None;
            }
            "weather-forecast-mode:1" => {
                self.cc_weather_forecast_mode = 1;
                self.dirty = true;
                return None;
            }
            "weather-forecast-mode" => {
                self.cc_weather_forecast_mode = 1 - self.cc_weather_forecast_mode.min(1);
                self.dirty = true;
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
                        } else if ap.secure {
                            let mut pw_input = TextInput::new("");
                            pw_input.focus(true, self.motion_elapsed_ms());
                            self.cc_network_prompt = Some(CcNetworkPrompt {
                                id: String::new(),
                                title: ap.ssid.clone(),
                                subtitle: "Enter Wi-Fi password".to_owned(),
                                ap_path: Some(ap.id.clone()),
                                is_enterprise: false,
                                username: TextInput::new(""),
                                password: pw_input,
                                revealed: false,
                                error: String::new(),
                                focus_identity: false,
                            });
                        } else {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::WifiConnect {
                                    ap_path: ap_id.to_owned(),
                                    password: None,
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
                    let now_ms = self.motion_elapsed_ms();
                    if let Some((_, ref mut input, _)) = self.cc_reply_state {
                        input.focus(true, now_ms);
                        self.mark_panel_dirty();
                    }
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-reply-send:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    let matches_id = self
                        .cc_reply_state
                        .as_ref()
                        .is_some_and(|(rid, _, _)| *rid == nid);
                    if matches_id {
                        let non_empty = self
                            .cc_reply_state
                            .as_ref()
                            .is_some_and(|(_, input, _)| !input.value().trim().is_empty());
                        if non_empty {
                            if let Some((_, input, key)) = self.cc_reply_state.take() {
                                self.pending_notif_actions.push((
                                    nid,
                                    key,
                                    input.value().to_owned(),
                                    String::new(),
                                ));
                                self.remove_notification_from_history(nid);
                                self.mark_panel_dirty();
                            }
                        } else if self.cc_reply_state.is_some() {
                            let now_ms = self.motion_elapsed_ms();
                            if let Some((_, ref mut input, _)) = self.cc_reply_state {
                                input.focus(true, now_ms);
                            }
                            self.mark_panel_dirty();
                        }
                    }
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-reply-cancel:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if self
                        .cc_reply_state
                        .as_ref()
                        .is_some_and(|(rid, _, _)| *rid == nid)
                    {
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
                            self.pending_screenshot = Some("region".to_owned());
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(sort_key) = id.strip_prefix("sys-sort:") {
                    self.process_sort_ram = sort_key == "ram";
                    let mut rows = std::mem::take(&mut self.top_processes);
                    self.sort_top_processes(&mut rows);
                    self.top_processes = rows;
                    self.dirty = true;
                    return None;
                }
                if let Some(pid) = id
                    .strip_prefix("sys-kill:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if pid > 1 && pid != std::process::id() {
                        let _ = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
                        self.top_processes.retain(|(p, _, _, _)| *p != pid);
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
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-mirror --tui-window",
                            );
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
                            self.pending_screenshot = Some("fullscreen".to_owned());
                        }
                        "region" => {
                            self.panel_manager.close();
                            self.pending_screenshot = Some("region".to_owned());
                        }
                        "window" => {
                            self.panel_manager.close();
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

    pub(super) fn apply_control_center_action(&mut self, action: ControlCenterAction) {
        match action {
            ControlCenterAction::SwitchTab(tab) => {
                self.control_center.active_tab = tab;
                self.cc_scroll = 0.0;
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
                self.save_persisted_notifications();
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearAll);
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
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.toast_reply_state = None;
        }
        if !self.settings.config.notification.keep_dismissed_in_history {
            self.notification_history.retain(|item| item.id != id);
            self.save_persisted_notifications();
        }
        if self.hovered_toast_id == Some(id) {
            self.hovered_toast_id = None;
        }
        self.pending_notification_ops
            .push(NotificationSyncOp::Dismiss(id));
        self.dirty = true;
    }

    pub(super) fn remove_notification_from_history(&mut self, id: u32) {
        self.notifications.dismiss(id);
        self.notification_history.retain(|item| item.id != id);
        self.save_persisted_notifications();
        if self.hovered_toast_id == Some(id) {
            self.hovered_toast_id = None;
        }
        self.pending_notification_ops
            .push(NotificationSyncOp::Dismiss(id));
        self.dirty = true;
    }

    pub(super) fn parity_launcher_action(&mut self, id: &str) -> Option<LauncherAction> {
        if id == "ctx:close" {
            self.launcher_context_menu_index = None;
            self.dirty = true;
            return None;
        }
        if let Some(ctx_idx) = self.launcher_context_menu_index {
            if id == "ctx:launch" {
                self.launcher_context_menu_index = None;
                let res_id = self.launcher.results().get(ctx_idx)?.id.clone();
                return Some(LauncherAction::Activate(res_id));
            }
            if let Some(action_id) = id.strip_prefix("ctx:action:") {
                if let Some(res_id) = self.launcher.results().get(ctx_idx).map(|r| r.id.clone()) {
                    if let Some(entry) = self
                        .desktop_entries
                        .iter()
                        .find(|e| e.path == Path::new(&res_id))
                        .cloned()
                    {
                        if let Some(act) = entry.actions.iter().find(|a| a.id == action_id) {
                            let _ = crate::live_features::spawn_detached_shell_command(&act.exec);
                            self.launcher_context_menu_index = None;
                            self.panel_manager.close();
                            self.dirty = true;
                            return None;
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
                    self.launcher_context_menu_index = None;
                    self.sync_launcher_from_config();
                    self.dirty = true;
                }
                return None;
            }
        }
        if let Some(prov_id) = id.strip_prefix("provider:") {
            let prefix = match prov_id {
                "window" | "windows" => "/win ",
                "calc" | "calculator" => "/calc ",
                "wallpaper" | "wallpapers" => "/wall ",
                "panel" | "panels" => "/pan ",
                "session" => "/session ",
                "vm" | "vms" => "/vm ",
                "projects" => "/p ",
                "clipboard" => "/clip ",
                "keybinds" => "/k ",
                "theme" => "/theme ",
                "ssh" => "/ssh ",
                "kill" => "/kill ",
                "services" => "/svc ",
                other => {
                    if let Some((_, _, pfx, _, _)) = self
                        .launcher_dmenu_overview
                        .iter()
                        .find(|(pid, _, _, _, _)| pid == other)
                    {
                        self.launcher.search(format!("{pfx} "));
                        self.launcher_section = 0;
                        self.update_launcher_extras();
                        self.dirty = true;
                        return None;
                    }
                    "/"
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
                self.launcher_context_menu_index = None;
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
                    self.launcher_context_menu_index = None;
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
                    self.launcher_context_menu_index = None;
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
        self.clipboard_cursor = self.clipboard_cursor.min(self.clipboard_query.len());
        while self.clipboard_cursor > 0
            && !self.clipboard_query.is_char_boundary(self.clipboard_cursor)
        {
            self.clipboard_cursor -= 1;
        }
        let now_ms = self.motion_elapsed_ms();
        match event {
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
                    self.clipboard_scroll = 0.0;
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
                        self.clipboard_scroll = 0.0;
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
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
                        return Some(ClipboardAction::Select(target));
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
                                self.clipboard_scroll = 0.0;
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                    }
                    "u" | "U" => {
                        self.clipboard_query.drain(..self.clipboard_cursor);
                        self.clipboard_cursor = 0;
                        self.clipboard_editor
                            .search_input
                            .set_value(&self.clipboard_query);
                        self.clipboard_editor.search_input.set_selection(0, 0);
                        self.clipboard_scroll = 0.0;
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    "w" | "W" => {
                        let before = &self.clipboard_query[..self.clipboard_cursor];
                        let trimmed = before.trim_end();
                        let cut = trimmed.rfind(char::is_whitespace).map_or(0, |idx| idx + 1);
                        self.clipboard_query.drain(cut..self.clipboard_cursor);
                        self.clipboard_cursor = cut;
                        self.clipboard_editor
                            .search_input
                            .set_value(&self.clipboard_query);
                        self.clipboard_editor.search_input.set_selection(cut, cut);
                        self.clipboard_scroll = 0.0;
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
                        self.clipboard_scroll = 0.0;
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
            }
            InputEvent::Scroll { position, dy, .. } => {
                let delta = Self::scroll_step_px(*dy, scroll_meta, 48.0);
                if position.x >= 290.0 {
                    self.clipboard_preview_scroll =
                        (self.clipboard_preview_scroll + delta).clamp(0.0, 4000.0);
                } else {
                    let count = self.clipboard_indices().len();
                    let max_scroll = count.saturating_sub(6) as f32 * 52.0;
                    let list_delta = Self::scroll_step_px(*dy, scroll_meta, 52.0);
                    self.clipboard_scroll =
                        (self.clipboard_scroll + list_delta).clamp(0.0, max_scroll);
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
                match key.as_str() {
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
                    "ArrowDown" | "Down" | "ArrowUp" | "Up" => {
                        let position = if matches!(key.as_str(), "ArrowDown" | "Down") {
                            (position + 1).min(indices.len().saturating_sub(1))
                        } else {
                            position.saturating_sub(1)
                        };
                        self.clipboard.selected = *indices.get(position)?;
                        self.clipboard_scroll = position.saturating_sub(5) as f32 * 52.0;
                        self.clipboard_preview_scroll = 0.0;
                    }
                    "Tab" | "ISO_Left_Tab" => {
                        let backward = key == "ISO_Left_Tab" || modifiers.shift;
                        self.clipboard_filter = self.clipboard_filter.cycle(!backward);
                        self.clipboard_scroll = 0.0;
                        self.clipboard_preview_scroll = 0.0;
                        self.clipboard_confirm_delete = None;
                        if let Some(&first) = self.clipboard_indices().first() {
                            self.clipboard.selected = first;
                        }
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    "Enter" | "Return" | "KP_Enter" => {
                        return indices.get(position).copied().map(ClipboardAction::Select)
                    }
                    "Escape" => {
                        if self.clipboard_confirm_clear || self.clipboard_confirm_delete.is_some() {
                            self.clipboard_confirm_clear = false;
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
                            self.clipboard_scroll = 0.0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return None;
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
                            if target < self.clipboard.entries.len() {
                                if self.clipboard.entries.get(target).is_some_and(|e| e.pinned) {
                                    self.clipboard_confirm_delete = Some(target);
                                    self.clipboard_confirm_clear = false;
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return None;
                                }
                                self.clipboard.entries.remove(target);
                                if target < self.clipboard_meta.len() {
                                    self.clipboard_meta.remove(target);
                                }
                                self.pending_clipboard_ops
                                    .push(PendingClipboardOp::Delete(target));
                                self.clipboard.selected = self
                                    .clipboard
                                    .selected
                                    .min(self.clipboard.entries.len().saturating_sub(1));
                                return Some(ClipboardAction::Delete(target));
                            }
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

    fn toggle_pin_clipboard_entry(&mut self, target: usize) -> Option<ClipboardAction> {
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
            self.pending_clipboard_ops
                .push(PendingClipboardOp::TogglePin(target));
            self.dirty = true;
            self.mark_panel_dirty();
            return Some(ClipboardAction::Pin(target));
        }
        None
    }

    pub(super) fn parity_clipboard_action(&mut self, id: &str) -> Option<ClipboardAction> {
        let resolve_index = |raw: Option<usize>, this: &Self| -> Option<usize> {
            match raw {
                Some(filtered_pos) => this.clipboard_indices().get(filtered_pos).copied(),
                None => Some(this.clipboard.selected),
            }
        };
        if let Some(filt_name) = id.strip_prefix("clip-filter:") {
            if let Some(filt) = extras::ClipboardFilter::parse(filt_name) {
                self.clipboard_filter = filt;
                self.clipboard_scroll = 0.0;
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
            self.clipboard_confirm_clear = false;
            self.dirty = true;
            return None;
        }
        if id == "clear-keep-pinned" {
            self.clipboard_confirm_clear = false;
            self.pending_clipboard_ops
                .push(PendingClipboardOp::ClearUnpinned);
            let action = self.clipboard.clear();
            let keep = self.clipboard.entries.len();
            self.clipboard_meta.truncate(keep);
            self.dirty = true;
            return Some(action);
        }
        if id == "clear-confirm" {
            self.clipboard_confirm_clear = false;
            self.pending_clipboard_ops
                .push(PendingClipboardOp::ClearAll);
            self.clipboard.entries.clear();
            self.clipboard_meta.clear();
            self.clipboard.selected = 0;
            self.dirty = true;
            return Some(ClipboardAction::Clear);
        }
        if id == "delete-cancel" {
            self.clipboard_confirm_delete = None;
            self.dirty = true;
            return None;
        }
        if id.starts_with("delete-confirm:") {
            let target = resolve_index(hit_index(id, "delete-confirm:"), self);
            self.clipboard_confirm_delete = None;
            if let Some(target) = target.filter(|&t| t < self.clipboard.entries.len()) {
                self.clipboard.entries.remove(target);
                if target < self.clipboard_meta.len() {
                    self.clipboard_meta.remove(target);
                }
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::Delete(target));
                self.clipboard.selected = self
                    .clipboard
                    .selected
                    .min(self.clipboard.entries.len().saturating_sub(1));
                self.dirty = true;
                return Some(ClipboardAction::Delete(target));
            }
            return None;
        }
        if id == "copy" || id.starts_with("copy:") {
            let target = resolve_index(hit_index(id, "copy:"), self)?;
            return Some(ClipboardAction::Select(target));
        }
        if id == "delete" || id.starts_with("delete:") {
            let target = resolve_index(hit_index(id, "delete:"), self)?;
            if target < self.clipboard.entries.len() {
                let is_pinned = self.clipboard.entries.get(target).is_some_and(|e| e.pinned);
                if id == "delete" || is_pinned {
                    self.clipboard_confirm_delete = Some(target);
                    self.clipboard_confirm_clear = false;
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return None;
                }
                self.clipboard.entries.remove(target);
                if target < self.clipboard_meta.len() {
                    self.clipboard_meta.remove(target);
                }
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::Delete(target));
                self.clipboard.selected = self
                    .clipboard
                    .selected
                    .min(self.clipboard.entries.len().saturating_sub(1));
                return Some(ClipboardAction::Delete(target));
            }
            return None;
        }
        if id == "pin" || id.starts_with("pin:") {
            let target = resolve_index(hit_index(id, "pin:"), self)?;
            return self.toggle_pin_clipboard_entry(target);
        }
        match id {
            "clear" => {
                if self.settings.config.shell.clipboard_confirm_clear_history {
                    self.clipboard_confirm_clear = true;
                    self.clipboard_confirm_delete = None;
                    self.dirty = true;
                    None
                } else {
                    self.pending_clipboard_ops
                        .push(PendingClipboardOp::ClearUnpinned);
                    let action = self.clipboard.clear();
                    self.clipboard_meta.truncate(self.clipboard.entries.len());
                    Some(action)
                }
            }
            "search:clear" | "search/clear" | "filter:clear" | "filter/clear" => {
                self.clipboard_query.clear();
                self.clipboard_preedit.clear();
                self.clipboard_editor.reset();
                self.clipboard_cursor = 0;
                self.clipboard_scroll = 0.0;
                self.clipboard_confirm_delete = None;
                self.clipboard_confirm_clear = false;
                self.dirty = true;
                None
            }
            _ => {
                let target = *self
                    .clipboard_indices()
                    .get(hit_index(id, "entry:").or_else(|| hit_index(id, "clip:"))?)?;
                if target == self.clipboard.selected {
                    return Some(ClipboardAction::Select(target));
                }
                self.clipboard.selected = target;
                self.clipboard_preview_scroll = 0.0;
                self.clipboard_confirm_delete = None;
                self.clipboard_confirm_clear = false;
                self.dirty = true;
                None
            }
        }
    }

    pub(super) fn parity_wallpaper_action(&mut self, id: &str) -> Option<WallpaperPanelAction> {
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
                let modes = ["fill", "fit", "stretch", "center", "tile", "span"];
                let index = modes
                    .iter()
                    .position(|mode| *mode == self.wallpaper_panel.fill_mode)
                    .map_or(0, |index| (index + 1) % modes.len());
                self.wallpaper_panel.fill_mode = modes[index].to_owned();
                self.pending_settings_patches.push(SettingsPatch {
                    path: "wallpaper.fill_mode".to_owned(),
                    value: serde_json::Value::String(self.wallpaper_panel.fill_mode.clone()),
                });
                self.persist_settings_patches();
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
                let mtime = |path: &str| {
                    fs::metadata(path)
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH)
                };
                match self.wallpaper_sort_mode {
                    0 => self
                        .wallpaper_panel
                        .items
                        .sort_by_key(|a| a.name.to_lowercase()),
                    1 => self
                        .wallpaper_panel
                        .items
                        .sort_by_key(|a| std::cmp::Reverse(a.name.to_lowercase())),
                    2 => self
                        .wallpaper_panel
                        .items
                        .sort_by_key(|a| std::cmp::Reverse(mtime(&a.path))),
                    3 => self.wallpaper_panel.items.sort_by_key(|a| mtime(&a.path)),
                    _ => {
                        let mut seed = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map_or(1_u64, |d| u64::from(d.subsec_nanos()));
                        let len = self.wallpaper_panel.items.len();
                        for i in (1..len).rev() {
                            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                            let j = (seed as usize) % (i + 1);
                            self.wallpaper_panel.items.swap(i, j);
                        }
                    }
                }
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
                if let Some(path) = self.wallpaper_path.clone() {
                    self.wallpaper_shuffle_state.toggle_favorite(path.clone());
                    if !self.wallpaper_favorites.remove(&path) {
                        self.wallpaper_favorites.insert(path);
                    }
                    if self.wallpaper_favorites_only {
                        self.clamp_wallpaper_selection();
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
                None
            }
            "theme-mode/0" | "theme-mode/1" | "theme-mode/2" => {
                let mode = match id {
                    "theme-mode/0" => "dark",
                    "theme-mode/1" => "light",
                    _ => "auto",
                };
                self.settings
                    .set("theme.mode", serde_json::Value::String(mode.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            "palette-source/0" | "palette-source/1" | "palette-source/2" => {
                let src = match id {
                    "palette-source/0" => "builtin",
                    "palette-source/1" => "wallpaper",
                    _ => "custom",
                };
                self.settings
                    .set("theme.source", serde_json::Value::String(src.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            _ => {
                if let Some(mon) = id.strip_prefix("monitor-select:") {
                    self.wallpaper_target_monitor = mon.to_owned();
                    self.wallpaper_monitor_menu_open = false;
                    self.dirty = true;
                    return None;
                }
                if let Some(palette_name) = id.strip_prefix("palette-select:") {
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
                    self.style = style;
                    self.dark_mode = dark;
                    self.trigger_theme_templates(generated, dark);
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
                        self.wallpaper_shuffle_state.toggle_favorite(path.clone());
                        if !self.wallpaper_favorites.remove(&path) {
                            self.wallpaper_favorites.insert(path);
                        }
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

    pub(super) fn activate_session_entry_at(&mut self, index: usize) -> bool {
        let session = SessionParity::from_config(&self.settings.config);
        let Some(entry) = session.entries.get(index) else {
            return false;
        };
        let action_name = entry.action.clone();
        let command = entry.command.clone();
        let countdown_secs = entry.countdown_seconds;
        self.session_selected_idx = index;
        if let Some((armed_idx, _, _)) = self.session_countdown {
            if armed_idx == index {
                self.execute_session_entry(&action_name, command.as_deref());
                return true;
            }
            self.session_countdown = None;
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
        }
        let needs_confirm = countdown_secs > 0.0
            || (self.session_menu.require_confirmation
                && !matches!(action_name.as_str(), "lock" | "suspend"));
        if needs_confirm {
            let duration = if countdown_secs > 0.0 {
                countdown_secs
            } else {
                5.0
            };
            self.session_pending_entry = Some(index);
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
        if id == "confirm-cancel" {
            self.session_countdown = None;
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
            self.dirty = true;
            return true;
        }
        let Some(index) = hit_index(id, "action:") else {
            return false;
        };
        self.activate_session_entry_at(index)
    }

    pub(super) fn shift_calendar(&mut self, delta: i32) {
        let month = i32::from(self.calendar.month.clamp(1, 12)) - 1 + delta;
        self.calendar.year = self.calendar.year.saturating_add(month.div_euclid(12));
        self.calendar.month = (month.rem_euclid(12) + 1) as u8;
        let max_day = match self.calendar.month {
            2 if self.calendar.year % 4 == 0
                && (self.calendar.year % 100 != 0 || self.calendar.year % 400 == 0) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        self.calendar.selected_day = self.calendar.selected_day.clamp(1, max_day);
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

    pub(super) fn finish_region_outcome(
        &mut self,
        outcome: kaze_capture::RegionOutcome,
        frozen: Option<kaze_capture::ScreencopyImage>,
    ) {
        use kaze_capture::screenshot_image::{encode, ScreenshotFormat};
        use kaze_capture::{ConfirmAction, RegionOutcome};

        let (rect, confirm) = match outcome {
            RegionOutcome::Selected(rect, confirm) => {
                self.last_region_rect = Some(rect);
                (rect, confirm)
            }
            RegionOutcome::Fullscreen(_) | RegionOutcome::Cancelled(_) => {
                self.pending_region_geom_tx.take();
                return;
            }
        };
        if let Some(tx) = self.pending_region_geom_tx.take() {
            let output_name = self.single_output_containing_rect(rect);
            let reply = if let Some(out) = output_name {
                format!(
                    "{},{} {}x{}\n{}\n",
                    rect.x,
                    rect.y,
                    rect.width.max(1),
                    rect.height.max(1),
                    out
                )
            } else {
                "error: selection does not belong to a single output\n".to_owned()
            };
            let _ = tx.send(reply);
            return;
        }
        let Some(img) = frozen else {
            self.pending_screenshot = Some("region".to_owned());
            return;
        };
        let (ox, oy, ow, oh) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        let sx = f64::from(img.width()) / f64::from(ow.max(1));
        let sy = f64::from(img.height()) / f64::from(oh.max(1));
        let rel_x = f64::from(rect.x - ox).max(0.0);
        let rel_y = f64::from(rect.y - oy).max(0.0);
        let x = ((rel_x * sx).floor() as u32).min(img.width().saturating_sub(1));
        let y = ((rel_y * sy).floor() as u32).min(img.height().saturating_sub(1));
        let w = ((f64::from(rect.width.max(1)) * sx).round().max(1.0) as u32)
            .min(img.width().saturating_sub(x));
        let h = ((f64::from(rect.height.max(1)) * sy).round().max(1.0) as u32)
            .min(img.height().saturating_sub(y));
        if w == 0 || h == 0 {
            return;
        }
        let mut cropped_buf = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for row in y..y + h {
            for col in x..x + w {
                cropped_buf.extend_from_slice(&img.get_pixel(col, row).0);
            }
        }
        let Some(cropped) = kaze_capture::ScreencopyImage::from_raw(w, h, cropped_buf) else {
            return;
        };
        match confirm {
            ConfirmAction::Pin => {
                self.open_pin_overlay(cropped, rect);
                return;
            }
            ConfirmAction::Ocr => {
                self.spawn_capture_extract_job(cropped, true);
                return;
            }
            ConfirmAction::Qr => {
                self.spawn_capture_extract_job(cropped, false);
                return;
            }
            _ => {}
        }
        let sc = &self.settings.config.shell.screenshot;
        if sc.annotate && confirm == ConfirmAction::Default {
            self.open_annotation_overlay(Some(cropped));
            return;
        }
        let copy = match confirm {
            ConfirmAction::ForceClipboard => true,
            ConfirmAction::ForceSave => false,
            ConfirmAction::Default => sc.copy_to_clipboard,
            ConfirmAction::Pin | ConfirmAction::Ocr | ConfirmAction::Qr => false,
        };
        let save = match confirm {
            ConfirmAction::ForceSave => true,
            ConfirmAction::ForceClipboard => false,
            ConfirmAction::Default => sc.save_to_file,
            ConfirmAction::Pin | ConfirmAction::Ocr | ConfirmAction::Qr => false,
        };
        let format = match sc.format {
            kaze_config::config_types::ScreenshotFormat::Jpeg => ScreenshotFormat::Jpeg,
            _ => ScreenshotFormat::Png,
        };
        let mut encoded = Vec::new();
        let quality = sc.quality.clamp(1, 100) as u8;
        if encode(&cropped, format, quality, &mut encoded).is_err() {
            return;
        }
        if copy {
            let mime = match format {
                ScreenshotFormat::Jpeg => "image/jpeg",
                ScreenshotFormat::Png => "image/png",
            };
            if matches!(format, ScreenshotFormat::Png) {
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::CopyImagePng(encoded.clone()));
            }
            if self.live_mode {
                spawn_detached_wl_copy_bytes(mime, encoded.clone());
            }
            self.push_transient_notification(
                9962,
                "Kaze Shell".to_owned(),
                "Screenshot copied".to_owned(),
                "Copied region to clipboard.".to_owned(),
                Duration::from_secs(3),
            );
        }
        if save && self.live_mode && !cfg!(test) {
            let dir = self.pin_screenshot_dir();
            let ext = match format {
                ScreenshotFormat::Jpeg => "jpg",
                ScreenshotFormat::Png => "png",
            };
            let suffix = format!("-region.{ext}");
            let bytes = encoded;
            let tx = self.capture_job_tx.clone();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            let _ = std::thread::Builder::new()
                .name("kaze-region-save".to_owned())
                .spawn(move || {
                    let res = save_png_atomic_unique(&bytes, &dir, "screenshot", &suffix);
                    let _ = tx.send(CaptureJobResult::RegionSaved(res));
                    if let Some(wake) = wakeup {
                        wake();
                    }
                });
        }
    }

    fn active_settings_page_index(&self) -> usize {
        let active_tab = self.settings.active_tab();
        self.settings_page
            .filter(|(tab, _)| *tab == active_tab)
            .map_or_else(|| settings_page(active_tab), |(_, index)| index)
    }

    fn select_settings_page(&mut self, index: usize) {
        let clamped = index.min(parity_session::SETTINGS_TABS.len().saturating_sub(1));
        if let Some(tab) = SettingsTab::ALL
            .into_iter()
            .find(|&tab| settings_page(tab) == clamped)
        {
            self.settings.select_tab(tab);
        }
        self.settings_page = Some((self.settings.active_tab(), clamped));
        self.settings_subtab = 0;
        self.settings_subview = 0;
        self.settings_target_widget = None;
        self.settings_text_input = None;
        self.settings_menu_open = false;
        self.settings_scroll = 0.0;
    }

    pub(super) fn parity_settings_input(
        &mut self,
        event: &InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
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
            InputEvent::Release { .. } => {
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
                if modifiers.control && matches!(key.as_str(), "f" | "F") =>
            {
                self.settings_focus = Some("search".to_owned());
                self.settings_search_input = TextInput::new(self.settings.query());
                self.settings_search_input.focus(true, now_ms);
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
                self.settings_overridden_only = !self.settings_overridden_only;
                self.settings_scroll = 0.0;
            }
            InputEvent::KeyPress { key, modifiers }
                if modifiers.control
                    && !modifiers.alt
                    && matches!(key.as_str(), "u" | "U")
                    && self.settings_focus.as_deref() == Some("search") =>
            {
                self.settings_search_input = TextInput::new("");
                self.settings_search_input.focus(true, now_ms);
                self.settings_preedit.clear();
                self.settings.set_query("");
                self.settings_scroll = 0.0;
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
                        f.starts_with("setting:") || f.starts_with("widget-setting:")
                    });
                    if focused_match {
                        if let Some(changed) = drive_text_input(ti, event, now_ms) {
                            if changed {
                                let next_val = ti.value().to_owned();
                                let target_path = path.clone();
                                self.settings
                                    .set(&target_path, serde_json::Value::String(next_val));
                                self.persist_settings_patches();
                            }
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
                    if let Some(path) =
                        parity_session::setting_resolved_path(index, &self.settings.config)
                    {
                        if parity_session::setting_is_text(&path) {
                            let cur = self.read_config_string_at(&path);
                            let mut ti = TextInput::new(&cur);
                            ti.focus(true, now_ms);
                            let end = ti.value().len();
                            ti.set_selection(end, end);
                            let changed = drive_text_input(&mut ti, event, now_ms).unwrap_or(false);
                            if changed {
                                self.settings
                                    .set(&path, serde_json::Value::String(ti.value().to_owned()));
                                self.persist_settings_patches();
                            }
                            self.settings_text_input = Some((path, ti));
                            return true;
                        }
                    }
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
                    if let Some(changed) =
                        drive_text_input(&mut self.settings_search_input, event, now_ms)
                    {
                        if changed {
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

    fn read_config_string_at(&self, path: &str) -> String {
        let Ok(config) = serde_json::to_value(&self.settings.config) else {
            return String::new();
        };
        path.split('.')
            .try_fold(&config, |value, key| {
                value
                    .get(key)
                    .or_else(|| key.parse::<usize>().ok().and_then(|idx| value.get(idx)))
            })
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    pub(super) fn parity_settings_press(&mut self, hit: HitRegion, position: Point) -> bool {
        let id = hit.id.as_str();
        let now_ms = self.motion_elapsed_ms();
        if id == "header-drag" {
            self.pending_toplevel_move = true;
            return true;
        }
        if id == "subview:back" || id == "widget-inspector:back" {
            self.settings_subview = 0;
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
            if let Ok(toml_text) = toml::to_string_pretty(&self.settings.config) {
                let dir = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let target = dir.join("kaze-shell-export.toml");
                let tmp = dir.join(format!(".kaze-shell-export.{}.tmp", std::process::id()));
                if fs::write(&tmp, toml_text.as_bytes()).is_ok() {
                    if fs::rename(&tmp, &target).is_ok() {
                        self.push_notification(
                            9903,
                            "Kaze Shell".to_owned(),
                            "Config Exported".to_owned(),
                            target.to_string_lossy().into_owned(),
                        );
                    } else {
                        let _ = fs::remove_file(&tmp);
                    }
                }
            }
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
        if let Some(plugin_id) = id
            .strip_prefix("plugin:")
            .and_then(|s| s.strip_suffix(":toggle"))
        {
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
        if id == "menu:reset-defaults" {
            self.settings_menu_open = false;
            let paths = self.settings_overridden_paths.clone();
            self.pending_settings_clears.extend(paths);
            return true;
        }
        if id == "reset-page" {
            let active_tab = self.settings.active_tab();
            let tab_idx = self
                .settings_page
                .filter(|(tab, _)| *tab == active_tab)
                .map_or_else(|| settings_page(active_tab), |(_, index)| index);
            let paths = parity_session::settings_tab_paths(tab_idx, &self.settings.config);
            self.pending_settings_clears.extend(paths);
            return true;
        }
        if id == "settings-scrollbar" || id == "content-scroll" {
            let reduced = !self.settings.config.shell.animation.enabled;
            let extent = self.settings_content_extent();
            let max_scroll = self.settings_content_max_scroll();
            let vp = Rect {
                x: hit.rect.x - 900.0,
                y: hit.rect.y,
                width: 920.0,
                height: hit.rect.height.max(100.0),
            };
            if let Some(next) = self.settings_scrollbar_drag.press(
                id,
                position.y,
                vp,
                extent,
                self.settings_scroll,
                reduced,
            ) {
                self.settings_scroll = next.clamp(0.0, max_scroll);
                return true;
            }
        }
        if id == "settings-sidebar-scrollbar" || id == "sidebar-scroll" {
            let reduced = !self.settings.config.shell.animation.enabled;
            let extent = parity_session::settings_sidebar_extent();
            let max_scroll = self.settings_sidebar_max_scroll();
            let vp = Rect {
                x: 0.0,
                y: hit.rect.y,
                width: parity_session::SETTINGS_RAIL_WIDTH,
                height: hit.rect.height.max(100.0),
            };
            if let Some(next) = self.settings_sidebar_drag.press(
                id,
                position.y,
                vp,
                extent,
                self.settings_sidebar_scroll,
                reduced,
            ) {
                self.settings_sidebar_scroll = next.clamp(0.0, max_scroll);
                return true;
            }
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
            self.push_notification(
                9905,
                "Kaze Shell".to_owned(),
                format!("Copied {tok_name}"),
                hex,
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
                                self.settings
                                    .set(&path, serde_json::Value::from(cur.saturating_add(step)));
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
            self.settings_overridden_only = !self.settings_overridden_only;
            self.settings_scroll = 0.0;
        } else if let Some(index) = hit_index(id, "reset:") {
            if let Some(path) = parity_session::setting_resolved_path(index, &self.settings.config)
            {
                self.pending_settings_clears.push(path);
            }
        } else if let Some(index) = id
            .strip_prefix("setting:")
            .and_then(|suffix| suffix.split(['-', ':']).next()?.parse().ok())
        {
            if let Some(path) = parity_session::setting_resolved_path(index, &self.settings.config)
            {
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
            } else if let Some(action_title) = parity_session::setting_action_title(index) {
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
        let Some(current) = path.split('.').try_fold(&config, |value, key| {
            value
                .get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| value.get(idx)))
        }) else {
            return;
        };
        let id = hit.id.as_str();
        let next = match current {
            Value::Bool(enabled) => Value::Bool(!enabled),
            Value::Number(number) if id.ends_with("-dec") || id.ends_with("-inc") => {
                let Some(value) = number.as_i64() else {
                    return;
                };
                let step = if id.ends_with("-dec") { -1 } else { 1 };
                let raw = value.saturating_add(step);
                let clamped = parity_session::setting_stepper_bounds(path)
                    .map_or(raw, |(min, max)| raw.clamp(min, max));
                Value::from(clamped)
            }
            Value::Number(_) => {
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
            Value::String(current) => {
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

    pub(super) fn open_annotation_overlay(
        &mut self,
        captured: Option<kaze_capture::ScreencopyImage>,
    ) {
        use kaze_capture::annotation_document::AnnotationRect;
        use kaze_capture::annotation_overlay::{AnnotationMode, AnnotationOverlay};
        use kaze_capture::screenshot_image::{CursorToggleStatus, ScreenshotImage};

        let (w, h) = captured
            .as_ref()
            .map(|img| img.dimensions())
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or((self.monitor_w.max(640), self.monitor_h.max(480)));
        let background = captured.map(|image| ScreenshotImage {
            image,
            alternative: None,
            cursor_visible: false,
            cursor_status: CursorToggleStatus::NotCaptured,
        });
        let mode = if background.is_some() {
            AnnotationMode::Frozen
        } else {
            AnnotationMode::Image
        };
        let overlay = AnnotationOverlay::new(
            mode,
            (f64::from(w), f64::from(h)),
            background,
            AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: f64::from(self.monitor_w.max(640)),
                height: f64::from(self.monitor_h.max(480)),
            },
        );
        self.annotation_overlay = Some(overlay);
        self.annotation_preview = None;
        self.annotation_preview_dirty = true;
        self.panel_manager
            .open(PanelId::Custom("annotate".to_owned()));
        self.dirty = true;
    }

    const ANNOTATION_SWATCHES: [[u8; 4]; 6] = [
        [245, 51, 71, 255],
        [255, 232, 51, 255],
        [34, 197, 94, 255],
        [56, 189, 248, 255],
        [168, 85, 247, 255],
        [248, 250, 252, 255],
    ];

    fn annotation_width_presets(
        tool: kaze_capture::annotation_document::AnnotationTool,
    ) -> [f64; 3] {
        use kaze_capture::annotation_document::AnnotationTool;
        match tool {
            AnnotationTool::Highlighter
            | AnnotationTool::Text
            | AnnotationTool::Blur
            | AnnotationTool::Eraser
            | AnnotationTool::Numbering => [14.0, 24.0, 40.0],
            _ => [3.0, 6.0, 14.0],
        }
    }

    fn pin_annotation(&mut self) {
        use kaze_capture::annotation_raster::BitmapText;
        use kaze_capture::screenshot_geometry::LogicalRect;

        let Some(overlay) = self.annotation_overlay.as_mut() else {
            return;
        };
        let Ok(exported) = overlay.export(&BitmapText) else {
            return;
        };
        let (ew, eh) = exported.dimensions();
        let (ox, oy, _, _) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        self.annotation_overlay = None;
        self.annotation_preview = None;
        self.annotation_preview_dirty = false;
        self.panel_manager.close();
        self.open_pin_overlay(
            exported,
            LogicalRect {
                x: ox + 32,
                y: oy + 32,
                width: ew as i32,
                height: eh as i32,
            },
        );
        self.dirty = true;
    }

    fn export_annotation(&mut self, save_file: bool, copy_clip: bool) {
        use kaze_capture::annotation_raster::BitmapText;
        use kaze_capture::screenshot_image::{encode, ScreenshotFormat};

        let Some(overlay) = self.annotation_overlay.as_mut() else {
            return;
        };
        let Ok(exported) = overlay.export(&BitmapText) else {
            return;
        };
        let mut png_bytes = Vec::new();
        if encode(&exported, ScreenshotFormat::Png, 90, &mut png_bytes).is_err() {
            return;
        }
        if copy_clip {
            self.pending_clipboard_ops
                .push(PendingClipboardOp::CopyImagePng(png_bytes.clone()));
            if self.live_mode {
                spawn_detached_wl_copy_png(png_bytes.clone());
            }
            self.push_transient_notification(
                9961,
                "Kaze Capture".to_owned(),
                "Annotated screenshot copied".to_owned(),
                "Copied PNG to clipboard.".to_owned(),
                Duration::from_secs(3),
            );
        }
        if save_file {
            if !self.live_mode || cfg!(test) {
                return;
            }
            let dir = self.pin_screenshot_dir();
            let tx = self.capture_job_tx.clone();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            let _ = std::thread::Builder::new()
                .name("kaze-annot-save".to_owned())
                .spawn(move || {
                    let res =
                        save_png_atomic_unique(&png_bytes, &dir, "screenshot", "-annotated.png");
                    let _ = tx.send(CaptureJobResult::AnnotationSaved(res));
                    if let Some(cb) = wakeup {
                        cb();
                    }
                });
        }
    }

    pub(super) fn handle_annotation_input(&mut self, event: &InputEvent) -> bool {
        use kaze_capture::annotation_document::{AnnotationColor, AnnotationPoint, AnnotationTool};

        match event {
            InputEvent::KeyPress { key, modifiers } => {
                if modifiers.control {
                    match key.to_ascii_lowercase().as_str() {
                        "z" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                if modifiers.shift {
                                    overlay.document.redo();
                                } else {
                                    overlay.document.undo();
                                }
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "y" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.redo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "c" => {
                            self.export_annotation(false, true);
                            if self.settings.config.shell.screenshot.close_on_copy {
                                self.annotation_overlay = None;
                                self.annotation_preview = None;
                                self.panel_manager.close();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "s" => {
                            self.export_annotation(true, false);
                            if self.settings.config.shell.screenshot.close_on_save {
                                self.annotation_overlay = None;
                                self.annotation_preview = None;
                                self.panel_manager.close();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "p" => {
                            self.pin_annotation();
                            return true;
                        }
                        _ => {}
                    }
                }
                match key.as_str() {
                    "Escape" => {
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
                        self.panel_manager.close();
                        self.dirty = true;
                        return true;
                    }
                    "BackSpace" | "Backspace" => {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            if overlay.backspace() {
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                    }
                    "Return" | "Enter" | "KP_Enter" => {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            overlay.finish();
                            self.annotation_preview_dirty = true;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    _ => {}
                }
                let editing_text = self
                    .annotation_overlay
                    .as_ref()
                    .is_some_and(|o| o.is_editing_text());
                if !modifiers.control && !modifiers.alt && !editing_text {
                    let tool_shortcut = match key.as_str() {
                        "1" | "KP_1" => Some(AnnotationTool::Brush),
                        "2" | "KP_2" => Some(AnnotationTool::Arrow),
                        "3" | "KP_3" => Some(AnnotationTool::Rectangle),
                        "4" | "KP_4" => Some(AnnotationTool::Circle),
                        "5" | "KP_5" => Some(AnnotationTool::Line),
                        "6" | "KP_6" => Some(AnnotationTool::Highlighter),
                        "7" | "KP_7" => Some(AnnotationTool::Text),
                        "8" | "KP_8" => Some(AnnotationTool::Blur),
                        "9" | "KP_9" => Some(AnnotationTool::Eraser),
                        _ => None,
                    };
                    if let Some(tool) = tool_shortcut {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            overlay.tools.tool = tool;
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                        return true;
                    }
                    match key.as_str() {
                        "[" | "bracketleft" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let w = overlay.tools.width();
                                let step = if w > 16.0 { 4.0 } else { 2.0 };
                                overlay.tools.set_width(w - step);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "]" | "bracketright" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let w = overlay.tools.width();
                                let step = if w >= 16.0 { 4.0 } else { 2.0 };
                                overlay.tools.set_width(w + step);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "f" | "F" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.fill = overlay.tools.fill.cycle(true);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "p" | "P" => {
                            self.pin_annotation();
                            return true;
                        }
                        _ => {}
                    }
                }
                false
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.insert_text(text) {
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            InputEvent::Press {
                position,
                button: 0x110 | 1,
            } => {
                if let Some(hit) = self.panel_hit(*position).cloned() {
                    if let Some(tool_name) = hit.id.strip_prefix("annotate:tool:") {
                        if let Some(tool) = AnnotationTool::from_name(tool_name) {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.tool = tool;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                    }
                    if let Some(idx_s) = hit.id.strip_prefix("annotate:color:") {
                        if let Some(rgba) = idx_s
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| Self::ANNOTATION_SWATCHES.get(i))
                            .copied()
                        {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let tool = overlay.tools.tool;
                                overlay.tools.colors.insert(tool, AnnotationColor(rgba));
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                    }
                    if let Some(preset) = hit.id.strip_prefix("annotate:width:") {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            let presets = Self::annotation_width_presets(overlay.tools.tool);
                            let next = match preset {
                                "s" => Some(presets[0]),
                                "m" => Some(presets[1]),
                                "l" => Some(presets[2]),
                                _ => None,
                            };
                            if let Some(w) = next {
                                overlay.tools.set_width(w);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                        }
                        return true;
                    }
                    match hit.id.as_str() {
                        "annotate:fill" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.fill = overlay.tools.fill.cycle(true);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:clear" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.finish();
                                overlay.document.clear();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:undo" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.undo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:redo" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.redo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:pin" => {
                            self.pin_annotation();
                            return true;
                        }
                        "annotate:copy" => {
                            self.export_annotation(false, true);
                            if self.settings.config.shell.screenshot.close_on_copy {
                                self.annotation_overlay = None;
                                self.annotation_preview = None;
                                self.panel_manager.close();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "annotate:save" => {
                            self.export_annotation(true, false);
                            if self.settings.config.shell.screenshot.close_on_save {
                                self.annotation_overlay = None;
                                self.annotation_preview = None;
                                self.panel_manager.close();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "annotate:close" => {
                            self.annotation_overlay = None;
                            self.annotation_preview = None;
                            self.panel_manager.close();
                            self.dirty = true;
                            return true;
                        }
                        _ => {}
                    }
                }
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    overlay.press(
                        AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                        false,
                    );
                    self.annotation_preview_dirty = true;
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return true;
                }
                false
            }
            InputEvent::Move(position) => {
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.has_active_gesture() {
                        overlay.motion(
                            AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                            self.current_modifiers.shift,
                        );
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            InputEvent::Release { .. } => {
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.has_active_gesture() {
                        overlay.release();
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn render_annotation_panel(
        &mut self,
        monitor_w: u32,
        monitor_h: u32,
    ) -> RenderedPanel {
        use kaze_capture::annotation_document::{AnnotationColor, AnnotationRect, AnnotationTool};
        use kaze_capture::annotation_overlay::AnnotationFillMode;
        use kaze_capture::annotation_raster::{compose_export, BitmapText};
        use kaze_render::core::styles::{FillStyle, ImageStyle, Mat3, Radii, RectStyle};
        use kaze_render::core::Rect as RenderRect;
        use kaze_render::scene::graph::{TextAlign, TextBaselineMode, TextPayload, TextWrap};
        use kaze_render::{PaintOp, PaintScene};
        use kaze_ui::kit_layout::{ColorRole, Palette};

        let w = monitor_w.max(640);
        let h = monitor_h.max(480);
        if let Some(overlay) = self.annotation_overlay.as_mut() {
            overlay.resize(AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: f64::from(w),
                height: f64::from(h),
            });
            if self.annotation_preview_dirty || self.annotation_preview.is_none() {
                if let Ok(img) = compose_export(
                    overlay.background(),
                    (f64::from(w), f64::from(h)),
                    &overlay.document,
                    &BitmapText,
                ) {
                    self.annotation_preview =
                        kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw());
                }
                self.annotation_preview_dirty = false;
            }
        }
        let palette = Palette::from_theme_style(&self.style);
        let surface = palette.color(ColorRole::SurfaceContainer);
        let border = palette.color(ColorRole::OutlineVariant);
        let primary = palette.color(ColorRole::Primary);
        let on_primary = palette.color(ColorRole::OnPrimary);
        let fg = palette.color(ColorRole::OnSurface);
        let (active_tool, active_color, active_width, fill_mode, can_undo, can_redo, has_items) =
            self.annotation_overlay.as_ref().map_or(
                (
                    AnnotationTool::Brush,
                    AnnotationColor(Self::ANNOTATION_SWATCHES[0]),
                    6.0,
                    AnnotationFillMode::Off,
                    false,
                    false,
                    false,
                ),
                |o| {
                    let tool = o.tools.tool;
                    let color = o
                        .tools
                        .colors
                        .get(&tool)
                        .copied()
                        .unwrap_or(AnnotationColor(Self::ANNOTATION_SWATCHES[0]));
                    (
                        tool,
                        color,
                        o.tools.width(),
                        o.tools.fill,
                        o.document.can_undo(),
                        o.document.can_redo(),
                        !o.document.annotations().is_empty(),
                    )
                },
            );

        let mut paint = PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops: Vec::new(),
        };
        paint.ops.push(PaintOp::Rect {
            rect: RenderRect::new(0.0, 0.0, w as f32, h as f32),
            style: RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(0.06, 0.07, 0.09, 0.92)),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        if let Some(tex) = self.annotation_preview.clone() {
            paint.ops.push(PaintOp::Image {
                rect: RenderRect::new(0.0, 0.0, w as f32, h as f32),
                texture: tex,
                style: ImageStyle::default(),
                transform: Mat3::identity(),
            });
        }

        let buttons: [(&str, &str, Option<AnnotationTool>, bool); 15] = [
            (
                "annotate:tool:brush",
                "Brush",
                Some(AnnotationTool::Brush),
                true,
            ),
            (
                "annotate:tool:arrow",
                "Arrow",
                Some(AnnotationTool::Arrow),
                true,
            ),
            (
                "annotate:tool:rectangle",
                "Rect",
                Some(AnnotationTool::Rectangle),
                true,
            ),
            (
                "annotate:tool:circle",
                "Circle",
                Some(AnnotationTool::Circle),
                true,
            ),
            (
                "annotate:tool:line",
                "Line",
                Some(AnnotationTool::Line),
                true,
            ),
            (
                "annotate:tool:highlighter",
                "Mark",
                Some(AnnotationTool::Highlighter),
                true,
            ),
            (
                "annotate:tool:text",
                "Text",
                Some(AnnotationTool::Text),
                true,
            ),
            (
                "annotate:tool:blur",
                "Blur",
                Some(AnnotationTool::Blur),
                true,
            ),
            (
                "annotate:tool:eraser",
                "Erase",
                Some(AnnotationTool::Eraser),
                true,
            ),
            ("annotate:undo", "Undo", None, can_undo),
            ("annotate:redo", "Redo", None, can_redo),
            ("annotate:pin", "Pin", None, true),
            ("annotate:copy", "Copy", None, true),
            ("annotate:save", "Save", None, true),
            ("annotate:close", "Close", None, true),
        ];

        let gap = 4.0_f32;
        let pad = 8.0_f32;
        let avail_w = (w as f32 - 32.0).max(580.0);
        let btn_w = ((avail_w - pad * 2.0 - (buttons.len() - 1) as f32 * gap)
            / buttons.len() as f32)
            .clamp(34.0, 50.0);
        let btn_h = 30.0_f32;
        let bot_bar_w = buttons.len() as f32 * btn_w + (buttons.len() - 1) as f32 * gap + pad * 2.0;
        let bot_bar_h = btn_h + 14.0;
        let bot_bar_x = ((w as f32 - bot_bar_w) * 0.5).max(8.0);
        let bot_bar_y = (h as f32 - bot_bar_h - 18.0).max(8.0);

        let swatch_s = 22.0_f32;
        let swatch_gap = 6.0_f32;
        let group_gap = 10.0_f32;
        let wbtn_w = 28.0_f32;
        let ctrl_h = 26.0_f32;
        let readout_w = 38.0_f32;
        let fill_w = 78.0_f32;
        let clear_w = 52.0_f32;
        let top_inner_w = Self::ANNOTATION_SWATCHES.len() as f32 * swatch_s
            + (Self::ANNOTATION_SWATCHES.len() - 1) as f32 * swatch_gap
            + group_gap
            + 3.0 * wbtn_w
            + 2.0 * gap
            + swatch_gap
            + readout_w
            + group_gap
            + fill_w
            + swatch_gap
            + clear_w;
        let top_bar_w = top_inner_w + pad * 2.0;
        let top_bar_h = ctrl_h + 12.0;
        let top_bar_x = ((w as f32 - top_bar_w) * 0.5).max(8.0);
        let top_bar_y = (bot_bar_y - 6.0 - top_bar_h).max(8.0);

        for (rx, ry, rw, rh) in [
            (top_bar_x, top_bar_y, top_bar_w, top_bar_h),
            (bot_bar_x, bot_bar_y, bot_bar_w, bot_bar_h),
        ] {
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(rx, ry, rw, rh),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(surface.r, surface.g, surface.b, 0.95)),
                    border_color: ColorF::rgba(border.r, border.g, border.b, border.a),
                    border_width: 1.0,
                    radii: Radii::uniform(13.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }

        let mut hits = Vec::with_capacity(buttons.len() + 11);
        let mut cx = top_bar_x + pad;
        let swatch_y = top_bar_y + (top_bar_h - swatch_s) * 0.5;
        let ctrl_y = top_bar_y + (top_bar_h - ctrl_h) * 0.5;

        for (idx, rgba) in Self::ANNOTATION_SWATCHES.iter().enumerate() {
            let id = format!("annotate:color:{idx}");
            let is_active = active_color.0[0] == rgba[0]
                && active_color.0[1] == rgba[1]
                && active_color.0[2] == rgba[2];
            let hovered = self.panel_hover.as_deref() == Some(id.as_str());
            let fill_c = ColorF::rgba(
                f32::from(rgba[0]) / 255.0,
                f32::from(rgba[1]) / 255.0,
                f32::from(rgba[2]) / 255.0,
                1.0,
            );
            let ring_c = if is_active {
                ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
            } else if hovered {
                ColorF::rgba(fg.r, fg.g, fg.b, 0.85)
            } else {
                ColorF::rgba(border.r, border.g, border.b, 0.9)
            };
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, swatch_y, swatch_s, swatch_s),
                style: RectStyle {
                    fill: FillStyle::Solid(fill_c),
                    border_color: ring_c,
                    border_width: if is_active { 2.5 } else { 1.0 },
                    radii: Radii::uniform(swatch_s * 0.5),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id,
                rect: Rect {
                    x: cx,
                    y: swatch_y,
                    width: swatch_s,
                    height: swatch_s,
                },
            });
            cx += swatch_s
                + if idx + 1 < Self::ANNOTATION_SWATCHES.len() {
                    swatch_gap
                } else {
                    group_gap
                };
        }

        let presets = Self::annotation_width_presets(active_tool);
        let width_buttons = [
            ("annotate:width:s", "S", presets[0]),
            ("annotate:width:m", "M", presets[1]),
            ("annotate:width:l", "L", presets[2]),
        ];
        for (idx, (id, label, target_w)) in width_buttons.iter().enumerate() {
            let selected = (active_width - *target_w).abs() < 0.6;
            let hovered = self.panel_hover.as_deref() == Some(*id);
            if selected || hovered {
                let fill = if selected {
                    ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                };
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(cx, ctrl_y, wbtn_w, ctrl_h),
                    style: RectStyle {
                        fill: FillStyle::Solid(fill),
                        radii: Radii::uniform(7.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(cx, ctrl_y, wbtn_w, ctrl_h),
                payload: TextPayload {
                    text: (*label).to_owned(),
                    font_family: String::new(),
                    font_size: 11.5,
                    font_weight: if selected { 700 } else { 500 },
                    italic: false,
                    color: if selected {
                        ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
                    } else {
                        ColorF::rgba(fg.r, fg.g, fg.b, 1.0)
                    },
                    align: TextAlign::Center,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: false,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id: (*id).to_owned(),
                rect: Rect {
                    x: cx,
                    y: ctrl_y,
                    width: wbtn_w,
                    height: ctrl_h,
                },
            });
            cx += wbtn_w
                + if idx + 1 < width_buttons.len() {
                    gap
                } else {
                    swatch_gap
                };
        }

        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, readout_w, ctrl_h),
            payload: TextPayload {
                text: format!("{active_width:.0}px"),
                font_family: String::new(),
                font_size: 11.0,
                font_weight: 500,
                italic: false,
                color: ColorF::rgba(fg.r, fg.g, fg.b, 0.78),
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        cx += readout_w + group_gap;

        let fill_label = match fill_mode {
            AnnotationFillMode::Off => "Fill: Off",
            AnnotationFillMode::Semi => "Fill: Semi",
            AnnotationFillMode::Opaque => "Fill: Solid",
        };
        let fill_active = fill_mode != AnnotationFillMode::Off;
        let fill_hovered = self.panel_hover.as_deref() == Some("annotate:fill");
        if fill_active || fill_hovered {
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, ctrl_y, fill_w, ctrl_h),
                style: RectStyle {
                    fill: FillStyle::Solid(if fill_active {
                        ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                    } else {
                        ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                    }),
                    radii: Radii::uniform(7.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, fill_w, ctrl_h),
            payload: TextPayload {
                text: fill_label.to_owned(),
                font_family: String::new(),
                font_size: 11.5,
                font_weight: if fill_active { 600 } else { 500 },
                italic: false,
                color: if fill_active {
                    ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 1.0)
                },
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        hits.push(HitRegion {
            id: "annotate:fill".to_owned(),
            rect: Rect {
                x: cx,
                y: ctrl_y,
                width: fill_w,
                height: ctrl_h,
            },
        });
        cx += fill_w + swatch_gap;

        let clear_hovered = self.panel_hover.as_deref() == Some("annotate:clear");
        if clear_hovered && has_items {
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, ctrl_y, clear_w, ctrl_h),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(fg.r, fg.g, fg.b, 0.12)),
                    radii: Radii::uniform(7.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, clear_w, ctrl_h),
            payload: TextPayload {
                text: "Clear".to_owned(),
                font_family: String::new(),
                font_size: 11.5,
                font_weight: 500,
                italic: false,
                color: ColorF::rgba(fg.r, fg.g, fg.b, if has_items { 1.0 } else { 0.42 }),
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        hits.push(HitRegion {
            id: "annotate:clear".to_owned(),
            rect: Rect {
                x: cx,
                y: ctrl_y,
                width: clear_w,
                height: ctrl_h,
            },
        });

        let bot_y = bot_bar_y + (bot_bar_h - btn_h) * 0.5;
        for (i, (id, label, tool, enabled)) in buttons.iter().enumerate() {
            let x = bot_bar_x + pad + i as f32 * (btn_w + gap);
            let selected = tool.is_some_and(|t| t == active_tool);
            let hovered = self.panel_hover.as_deref() == Some(*id);
            if selected || (hovered && *enabled) {
                let fill = if selected {
                    ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                };
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(x, bot_y, btn_w, btn_h),
                    style: RectStyle {
                        fill: FillStyle::Solid(fill),
                        radii: Radii::uniform(8.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            let color = if selected {
                ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
            } else {
                ColorF::rgba(fg.r, fg.g, fg.b, if *enabled { 1.0 } else { 0.42 })
            };
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(x, bot_y, btn_w, btn_h),
                payload: TextPayload {
                    text: (*label).to_owned(),
                    font_family: String::new(),
                    font_size: 11.5,
                    font_weight: if selected { 600 } else { 500 },
                    italic: false,
                    color,
                    align: TextAlign::Center,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: false,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id: (*id).to_owned(),
                rect: Rect {
                    x,
                    y: bot_y,
                    width: btn_w,
                    height: btn_h,
                },
            });
        }
        RenderedPanel {
            width: w,
            height: h,
            anchor: Anchor::TOP | Anchor::LEFT,
            margins: (0, 0, 0, 0),
            input_rect: None,
            scene: Scene::from_paint_scene(paint),
            hits,
        }
    }

    pub(super) fn close_tray_menu(&mut self) {
        if let Some(active) = self.active_tray_menu.take() {
            if !active.menu_path.is_empty() && !active.item_id.starts_with("__") {
                self.pending_tray_commands.push(LiveTrayCommand::CloseMenu {
                    item_id: active.item_id,
                    menu_path: active.menu_path,
                });
            }
        }
        self.dock_context_menu = None;
        self.tray_menu_hovered = None;
        self.tray_menu_scroll = 0.0;
        self.tray_submenu_path.clear();
        self.tray_submenu_hovered.clear();
        self.tray_submenu_scroll.clear();
        self.mark_tray_dirty();
    }

    fn tray_items_at_depth<'a>(
        root: &'a [kaze_shell_bar::tray_menu::TrayMenuItem],
        path: &[usize],
        depth: usize,
    ) -> Option<&'a [kaze_shell_bar::tray_menu::TrayMenuItem]> {
        let mut items = root;
        for &idx in path.iter().take(depth) {
            items = TrayMenu::children_at(items, idx)?;
        }
        Some(items)
    }

    pub(super) fn handle_tray_menu_input(
        &mut self,
        surface_id: &str,
        depth: usize,
        event: InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
        let Some(active_menu) = self.active_tray_menu.clone() else {
            return false;
        };
        let effective_depth = if matches!(event, InputEvent::KeyPress { .. }) {
            self.tray_submenu_path.len()
        } else {
            depth
        };
        let Some(items) = Self::tray_items_at_depth(
            &active_menu.view.items,
            &self.tray_submenu_path,
            effective_depth,
        ) else {
            return false;
        };
        let hovered = if effective_depth == 0 {
            self.tray_menu_hovered
        } else {
            self.tray_submenu_hovered
                .get(effective_depth - 1)
                .copied()
                .flatten()
        };
        let scroll = if effective_depth == 0 {
            self.tray_menu_scroll
        } else {
            self.tray_submenu_scroll
                .get(effective_depth - 1)
                .copied()
                .unwrap_or(0.0)
        };
        let menu = TrayMenu::level_with_interaction(items, 220, &self.style, hovered, scroll);
        let set_hovered = |state: &mut Self, next: Option<usize>| {
            if effective_depth == 0 {
                state.tray_menu_hovered = next;
            } else {
                if state.tray_submenu_hovered.len() < effective_depth {
                    state.tray_submenu_hovered.resize(effective_depth, None);
                }
                state.tray_submenu_hovered[effective_depth - 1] = next;
            }
        };
        let set_scroll = |state: &mut Self, next_scroll: f32| {
            if effective_depth == 0 {
                state.tray_menu_scroll = next_scroll;
            } else {
                if state.tray_submenu_scroll.len() < effective_depth {
                    state.tray_submenu_scroll.resize(effective_depth, 0.0);
                }
                state.tray_submenu_scroll[effective_depth - 1] = next_scroll;
            }
        };
        let open_child = |state: &mut Self, idx: usize, select_first_enabled: bool| {
            let changed = state.tray_submenu_path.get(effective_depth).copied() != Some(idx)
                || state.tray_submenu_path.len() != effective_depth + 1;
            let first_child = if select_first_enabled {
                TrayMenu::children_at(items, idx).and_then(|children| {
                    TrayMenu::level_with_interaction(children, 220, &state.style, None, 0.0)
                        .enabled_entries()
                        .first()
                        .map(|(child_idx, _)| *child_idx)
                })
            } else {
                None
            };
            if changed {
                if let Some(
                    TrayMenuItem::Entry {
                        id: menu_item_id, ..
                    }
                    | TrayMenuItem::ToggleEntry {
                        id: menu_item_id, ..
                    },
                ) = items
                    .iter()
                    .filter(|item| !matches!(item, TrayMenuItem::Separator))
                    .nth(idx)
                {
                    if !active_menu.menu_path.is_empty() && !active_menu.item_id.starts_with("__") {
                        state
                            .pending_tray_commands
                            .push(LiveTrayCommand::AboutToShow {
                                item_id: active_menu.item_id.clone(),
                                menu_path: active_menu.menu_path.clone(),
                                menu_item_id: *menu_item_id,
                                anchor_x: active_menu.anchor_x,
                                anchor_y: active_menu.anchor_y,
                            });
                    }
                }
                state.tray_submenu_path.truncate(effective_depth);
                state.tray_submenu_path.push(idx);
                state.tray_submenu_hovered.truncate(effective_depth);
                state.tray_submenu_hovered.push(first_child);
                state.tray_submenu_scroll.truncate(effective_depth);
                state.tray_submenu_scroll.push(0.0);
                state.mark_tray_dirty();
            } else if select_first_enabled {
                if let Some(slot) = state.tray_submenu_hovered.get_mut(effective_depth) {
                    if slot.is_none() {
                        *slot = first_child;
                        state.mark_tray_dirty();
                    }
                }
            }
        };
        match event {
            InputEvent::Move(position) => {
                let next = menu.hovered_index(position.x, position.y);
                let mut changed = next != hovered;
                if changed {
                    set_hovered(self, next);
                }
                if let Some(idx) = next {
                    if menu.entry_has_children(idx) {
                        open_child(self, idx, false);
                        changed = true;
                    } else if self.tray_submenu_path.len() > effective_depth {
                        self.tray_submenu_path.truncate(effective_depth);
                        self.tray_submenu_hovered.truncate(effective_depth);
                        self.tray_submenu_scroll.truncate(effective_depth);
                        changed = true;
                    }
                }
                if changed {
                    self.mark_tray_dirty();
                }
                changed
            }
            InputEvent::Leave => {
                if self.tray_submenu_path.len() <= effective_depth && hovered.is_some() {
                    set_hovered(self, None);
                    self.mark_tray_dirty();
                    return true;
                }
                false
            }
            InputEvent::Scroll { dy, .. } if dy != 0.0 => {
                let delta = Self::scroll_step_px(dy, scroll_meta, 30.0);
                let next = (scroll + delta).clamp(0.0, menu.max_scroll());
                if (next - scroll).abs() > 0.1 {
                    set_scroll(self, next);
                    self.mark_tray_dirty();
                    return true;
                }
                false
            }
            InputEvent::KeyPress { ref key, .. } => match key.as_str() {
                "Escape" => {
                    if !self.tray_submenu_path.is_empty() {
                        self.tray_submenu_path.pop();
                        self.tray_submenu_hovered
                            .truncate(self.tray_submenu_path.len());
                        self.tray_submenu_scroll
                            .truncate(self.tray_submenu_path.len());
                        self.mark_tray_dirty();
                    } else {
                        self.close_tray_menu();
                    }
                    true
                }
                "Left" | "ArrowLeft" => {
                    if !self.tray_submenu_path.is_empty() {
                        self.tray_submenu_path.pop();
                        self.tray_submenu_hovered
                            .truncate(self.tray_submenu_path.len());
                        self.tray_submenu_scroll
                            .truncate(self.tray_submenu_path.len());
                        self.mark_tray_dirty();
                        true
                    } else {
                        false
                    }
                }
                "Right" | "ArrowRight" => {
                    if let Some(idx) = hovered.filter(|&i| menu.entry_has_children(i)) {
                        open_child(self, idx, true);
                        self.mark_tray_dirty();
                        return true;
                    }
                    false
                }
                "Home" | "End" => {
                    let enabled = menu.enabled_entries();
                    if enabled.is_empty() {
                        return false;
                    }
                    let next_idx = if key == "Home" {
                        enabled[0].0
                    } else {
                        enabled[enabled.len() - 1].0
                    };
                    set_hovered(self, Some(next_idx));
                    let next_scroll = menu.scroll_to_entry(next_idx);
                    set_scroll(self, next_scroll);
                    self.mark_tray_dirty();
                    true
                }
                "Down" | "ArrowDown" | "Up" | "ArrowUp" => {
                    let enabled = menu.enabled_entries();
                    if enabled.is_empty() {
                        return false;
                    }
                    let cur = hovered.and_then(|h| enabled.iter().position(|(idx, _)| *idx == h));
                    let next_pos = if matches!(key.as_str(), "Down" | "ArrowDown") {
                        cur.map_or(0, |p| (p + 1) % enabled.len())
                    } else {
                        cur.map_or(enabled.len() - 1, |p| {
                            (p + enabled.len() - 1) % enabled.len()
                        })
                    };
                    let next_idx = enabled[next_pos].0;
                    set_hovered(self, Some(next_idx));
                    let next_scroll = menu.scroll_to_entry(next_idx);
                    set_scroll(self, next_scroll);
                    self.mark_tray_dirty();
                    true
                }
                "Return" | "Enter" | "KP_Enter" | "space" | " " => {
                    let enabled = menu.enabled_entries();
                    let chosen = hovered
                        .and_then(|h| {
                            enabled
                                .iter()
                                .find(|(idx, _)| *idx == h)
                                .map(|&(idx, id)| (idx, id))
                        })
                        .or_else(|| enabled.first().copied());
                    if let Some((idx, menu_item_id)) = chosen {
                        if menu.entry_has_children(idx) {
                            open_child(self, idx, true);
                            self.mark_tray_dirty();
                            return true;
                        }
                        self.close_tray_menu();
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                        return true;
                    }
                    false
                }
                _ => false,
            },
            InputEvent::Press {
                position,
                button: 0x110 | 1,
            } => {
                if let Some((idx, menu_item_id, enabled)) = menu.hit_entry(position.x, position.y) {
                    if !enabled {
                        return true;
                    }
                    if menu.entry_has_children(idx) {
                        open_child(self, idx, false);
                        return true;
                    }
                    if self.click_on_release {
                        self.pressed_target = Some(PressedTarget {
                            surface_id: surface_id.to_owned(),
                            button: 0x110,
                            hit_id: format!("{menu_item_id}"),
                            rect: Rect {
                                x: 0.0,
                                y: 0.0,
                                width: 220.0,
                                height: 10_000.0,
                            },
                        });
                        return true;
                    }
                    self.close_tray_menu();
                    self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                    return true;
                }
                false
            }
            InputEvent::Release {
                position,
                button: 0x110 | 1,
            } if self.click_on_release => {
                let pressed = self.pressed_target.take();
                let Some(target) = pressed.filter(|t| t.surface_id == surface_id) else {
                    return false;
                };
                if let Some((idx, menu_item_id, enabled)) = menu.hit_entry(position.x, position.y) {
                    if !enabled {
                        return true;
                    }
                    if target.hit_id == format!("{menu_item_id}") && !menu.entry_has_children(idx) {
                        self.close_tray_menu();
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}
