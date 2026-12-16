use super::*;

fn wrap_confirmation_body(scene: Scene, bounds: Rect) -> Scene {
    use kaze_render::scene::graph::TextWrap;
    use kaze_render::{text::exact::TextSpec, PaintOp};
    let Some(mut paint) = kaze_render::scene_commands_to_paint_scene(&scene, 1.0) else {
        return scene;
    };
    let Some(index) = paint.ops.iter().position(
        |op| matches!(op, PaintOp::Text{rect,..} if rect.x == bounds.x && rect.y == bounds.y),
    ) else {
        return scene;
    };
    let PaintOp::Text { rect, payload, .. } = &mut paint.ops[index] else {
        return scene;
    };
    let (fits, line_height) = kaze_render::with_exact_text(|engine| {
        let mut spec = TextSpec {
            text: payload.text.clone(),
            font_family: payload.font_family.clone(),
            font_size: payload.font_size,
            font_weight: payload.font_weight,
            italic: payload.italic,
            ..TextSpec::default()
        };
        let natural = engine.measure_text(&spec);
        let fits = natural.width.max(natural.ink_left + natural.ink_width) <= bounds.width
            && natural.height <= bounds.height;
        spec.text = "Ag".into();
        (fits, engine.measure_text(&spec).height.max(1.0))
    });
    if fits {
        return scene;
    }
    let area = kaze_render::Rect::new(bounds.x, bounds.y, bounds.width, bounds.height);
    *rect = area;
    payload.wrap = TextWrap::Word;
    payload.max_lines = (bounds.height / line_height).floor().max(1.0) as u32;
    payload.ellipsis = true;
    paint.ops.insert(
        index,
        PaintOp::PushClip {
            rect: area,
            radius: 0.0,
        },
    );
    paint.ops.insert(index + 2, PaintOp::PopClip);
    Scene::from_paint_scene(paint)
}

impl ShellGuiState {
    pub(super) fn launcher_categories(&self) -> Vec<String> {
        let mut categories: Vec<_> = self
            .desktop_entries
            .iter()
            .flat_map(|entry| &entry.categories)
            .cloned()
            .collect();
        categories.sort_unstable();
        categories.dedup();
        categories
    }

    pub(super) fn clipboard_indices(&self) -> Vec<usize> {
        self.clipboard
            .search(&self.clipboard_query)
            .into_iter()
            .filter(|&idx| match self.clipboard_filter {
                extras::ClipboardFilter::All => true,
                extras::ClipboardFilter::Pinned => {
                    self.clipboard.entries.get(idx).is_some_and(|e| e.pinned)
                }
                extras::ClipboardFilter::Images => self
                    .clipboard_meta
                    .get(idx)
                    .is_some_and(|m| m.mime.starts_with("image/")),
                extras::ClipboardFilter::Links => {
                    let is_img = self
                        .clipboard_meta
                        .get(idx)
                        .is_some_and(|m| m.mime.starts_with("image/"));
                    !is_img
                        && self.clipboard.entries.get(idx).is_some_and(|e| {
                            let trimmed = e.text.trim();
                            (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
                                && !trimmed.chars().any(char::is_whitespace)
                        })
                }
            })
            .collect()
    }

    fn control_center_unavailable_tabs(&self) -> Vec<ControlCenterTab> {
        let mut unavailable_tabs = Vec::new();
        if !self.bluetooth_available {
            unavailable_tabs.push(ControlCenterTab::Bluetooth);
        }
        if !self.settings.config.weather.enabled {
            unavailable_tabs.push(ControlCenterTab::Weather);
        }
        if self.battery_percent.is_none() && self.power_profiles.is_empty() {
            unavailable_tabs.push(ControlCenterTab::Power);
        }
        unavailable_tabs
    }

    pub(super) fn control_center_visible_tabs(&self) -> Vec<ControlCenterTab> {
        const ORDER: [ControlCenterTab; 13] = [
            ControlCenterTab::Home,
            ControlCenterTab::System,
            ControlCenterTab::Media,
            ControlCenterTab::Audio,
            ControlCenterTab::Power,
            ControlCenterTab::Network,
            ControlCenterTab::Bluetooth,
            ControlCenterTab::Notifications,
            ControlCenterTab::Capture,
            ControlCenterTab::Monitor,
            ControlCenterTab::Weather,
            ControlCenterTab::Calendar,
            ControlCenterTab::ScreenTime,
        ];
        let cc = &self.settings.config.control_center;
        let hidden: Vec<ControlCenterTab> = cc
            .hidden_tabs
            .iter()
            .filter_map(|name| ControlCenterTab::parse(name))
            .collect();
        let unavailable = self.control_center_unavailable_tabs();
        let mut tabs = vec![ControlCenterTab::Home];
        if !cc.sidebar_order.is_empty() {
            for name in &cc.sidebar_order {
                if let Some(tab) = ControlCenterTab::parse(name.trim()) {
                    if !tabs.contains(&tab) && !hidden.contains(&tab) && !unavailable.contains(&tab)
                    {
                        tabs.push(tab);
                    }
                }
            }
        }
        for tab in ORDER {
            if !tabs.contains(&tab) && !hidden.contains(&tab) && !unavailable.contains(&tab) {
                tabs.push(tab);
            }
        }
        tabs
    }

    fn control_center_tab_index(&self, active: ControlCenterTab) -> Option<usize> {
        self.control_center_visible_tabs()
            .iter()
            .position(|tab| *tab == active)
    }

    fn popup_origin_bar(
        &self,
        origin: Option<&(String, usize)>,
        width: u32,
        height: u32,
    ) -> Option<(usize, kaze_config::config_types::BarConfig)> {
        let output = self.primary_bar_output.as_deref();
        let bars = self.matching_bars_for_output(output, width, height);
        bars.iter()
            .find(|(idx, cfg)| {
                origin.map_or_else(
                    || {
                        !self.settings.config.shell.panel_anchor_bar.is_empty()
                            && cfg.name == self.settings.config.shell.panel_anchor_bar
                    },
                    |(out, i)| out == output.unwrap_or("__primary__") && i == idx,
                )
            })
            .or_else(|| bars.first())
            .cloned()
    }

    fn popup_bar_geometry(&self, width: u32, height: u32) -> (String, BarGeometry) {
        let (position, bar_height, bar_margin_edge) =
            match self.popup_origin_bar(self.panel_bar.as_ref(), width, height) {
                Some((_, cfg)) => {
                    let thickness = kaze_config::schema::ranges::bar_thickness(cfg.thickness);
                    let attached = self
                        .panel_manager
                        .active()
                        .is_some_and(|id| self.panel_attaches_to_bar(id));
                    let offset = if attached {
                        cfg.panel_overlap + self.settings.config.shell.panel.floating_offset
                    } else {
                        0
                    };
                    let margin =
                        kaze_shell_bar::auto_hide::edge_distance(&cfg) - thickness - offset;
                    (cfg.position, thickness as u32, margin)
                }
                None => (
                    String::new(),
                    0,
                    -self.settings.config.shell.panel.floating_offset,
                ),
            };
        (
            position,
            BarGeometry {
                bar_height,
                bar_margin_edge,
            },
        )
    }

    pub(super) fn panel_max_body_size(&self, monitor_w: u32, monitor_h: u32) -> (f32, f32) {
        let (position, bar) = self.popup_bar_geometry(monitor_w, monitor_h);
        let bar_pos = position.as_str();
        let direction = match self.settings.config.shell.shadow.direction {
            kaze_config::config_types::ShadowDirection::Center => {
                kaze_render::core::styles::ShadowDirection::Center
            }
            kaze_config::config_types::ShadowDirection::Down => {
                kaze_render::core::styles::ShadowDirection::Down
            }
            kaze_config::config_types::ShadowDirection::Up => {
                kaze_render::core::styles::ShadowDirection::Up
            }
            kaze_config::config_types::ShadowDirection::Left => {
                kaze_render::core::styles::ShadowDirection::Left
            }
            kaze_config::config_types::ShadowDirection::Right => {
                kaze_render::core::styles::ShadowDirection::Right
            }
            kaze_config::config_types::ShadowDirection::DownLeft => {
                kaze_render::core::styles::ShadowDirection::DownLeft
            }
            kaze_config::config_types::ShadowDirection::DownRight => {
                kaze_render::core::styles::ShadowDirection::DownRight
            }
            kaze_config::config_types::ShadowDirection::UpLeft => {
                kaze_render::core::styles::ShadowDirection::UpLeft
            }
            kaze_config::config_types::ShadowDirection::UpRight => {
                kaze_render::core::styles::ShadowDirection::UpRight
            }
        };
        let bleed = kaze_render::core::styles::SurfaceShadowBleed::compute(
            kaze_render::core::styles::ShadowStyle {
                direction,
                alpha: self.settings.config.shell.shadow.alpha,
            },
            true,
            kaze_ui::kit_layout::Style::POPUP_SHADOW_SAFETY_PAD,
        );
        let bleed_v = bleed.top + bleed.bottom;
        let bleed_h = bleed.left + bleed.right;
        let strip = bar.body_top_y(&self.settings.config).max(0);
        let reserved_v = if matches!(bar_pos, "top" | "bottom") {
            (strip - bleed.top).max(0) + bleed_v + 12
        } else {
            24 + bleed_v
        };
        let reserved_h = if matches!(bar_pos, "left" | "right") {
            strip + 16 + bleed_h
        } else {
            16 + bleed_h
        };
        let max_w = (monitor_w as i32 - reserved_h).max(280) as f32;
        let max_h = (monitor_h as i32 - reserved_v).max(240) as f32;
        (max_w, max_h)
    }

    pub(super) fn single_output_containing_rect(
        &self,
        rect: kaze_capture::screenshot_geometry::LogicalRect,
    ) -> Option<String> {
        let x1 = rect.x;
        let y1 = rect.y;
        let x2 = rect.x + rect.width.max(1);
        let y2 = rect.y + rect.height.max(1);
        let mut containing: Vec<&str> = self
            .all_output_rects
            .iter()
            .filter_map(|(name, out)| {
                let ox2 = out.x + out.width as i32;
                let oy2 = out.y + out.height as i32;
                (x1 >= out.x && y1 >= out.y && x2 <= ox2 && y2 <= oy2).then_some(name.as_str())
            })
            .collect();
        if containing.len() == 1 {
            return Some(containing.remove(0).to_owned());
        }
        if self.all_output_rects.len() == 1 {
            return Some(self.all_output_rects[0].0.clone());
        }
        None
    }

    fn render_control_center_parity(
        &mut self,
        bar: BarGeometry,
        notifications_only: bool,
        interaction: panels::PanelInteraction<'_>,
        max_body_size: Option<(f32, f32)>,
    ) -> (RenderedPanel, ControlCenterMetrics) {
        self.refresh_uptime_cache(false);
        let mut model = self.control_center.clone();
        if notifications_only {
            model.active_tab = ControlCenterTab::Notifications;
        }
        let tab_idx = self.control_center_tab_index(model.active_tab);
        let (sidebar_indicator, tab_offset_y, tab_fade, smooth_vol, smooth_mic, smooth_bright) =
            self.motion.sync_control_center(
                model.active_tab,
                tab_idx,
                model.volume,
                model.mic_volume,
                model.brightness,
                self.panel_slider.is_some(),
            );
        model.volume = smooth_vol;
        model.mic_volume = smooth_mic;
        model.brightness = smooth_bright;
        let config = &self.settings.config;
        model.audio_muted = self.audio_muted;
        model.dnd = self.notifications.dnd;
        model.network_status = self.network_status.clone();
        model.bluetooth_connected_count = self.bluetooth_connected_count;
        model.battery_percent = self.battery_percent;
        model.battery_charging = self.battery_charging;
        model.power_profile_name = self.power_profile.clone();
        model.nightlight_forced = self.nightlight_forced;
        model.media_playing = self.media_playing;
        model.media_title = self.media_title.clone();
        model.media_artist = self.media_artist.clone();
        model.notification_count = self.notification_history.len() as u32;
        model.cpu_percent = self.cpu_percent;
        model.ram_percent = self.ram_percent;
        model.date_text = self.date_text.clone();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let ui_now_ms = self.motion_elapsed_ms();
        let ids: Vec<_> = self
            .notification_history
            .iter()
            .rev()
            .map(|item| item.id.to_string())
            .collect();
        let notif_timestamps: Vec<String> = self
            .notification_history
            .iter()
            .rev()
            .map(|item| {
                if item.received_wall_ms > 0 {
                    format_local_unix_time(item.received_wall_ms / 1000, "%H:%M")
                } else {
                    String::new()
                }
            })
            .collect();
        let notif_textures: Vec<Option<kaze_render::core::Texture>> = self
            .notification_history
            .iter()
            .rev()
            .map(|item| {
                item.data
                    .image_data
                    .as_ref()
                    .and_then(|img| img.pack_rgba())
                    .and_then(|rgba| {
                        let w = rgba.width();
                        let h = rgba.height();
                        kaze_render::core::Texture::new(w, h, rgba.into_raw())
                    })
                    .or_else(|| {
                        let p = item.data.icon.as_deref()?;
                        let resolved = if Path::new(p).is_file() {
                            p
                        } else {
                            self.icon_paths.get(p).map(String::as_str)?
                        };
                        if self.live_mode {
                            kaze_render::load_icon_texture_async(resolved, 48, 48)
                        } else {
                            kaze_render::load_icon_texture(resolved, 48, 48)
                        }
                    })
            })
            .collect();
        let notif_action_owned: Vec<Vec<(String, String)>> = self
            .notification_history
            .iter()
            .rev()
            .map(|item| {
                let mut pairs = Vec::new();
                if let Some(code) =
                    kaze_notification::extract_otp_code(&item.data.summary, &item.data.body)
                {
                    pairs.push((format!("kaze-copy-otp:{code}"), format!("Copy {code}")));
                }
                for pair in item.data.actions.as_chunks::<2>().0 {
                    pairs.push((pair[0].clone(), pair[1].clone()));
                }
                pairs
            })
            .collect();
        let notif_action_vecs: Vec<Vec<(&str, &str)>> = notif_action_owned
            .iter()
            .map(|pairs| {
                pairs
                    .iter()
                    .map(|(k, l)| (k.as_str(), l.as_str()))
                    .collect()
            })
            .collect();
        let notification_meta: Vec<NotificationMeta<'_>> = self
            .notification_history
            .iter()
            .rev()
            .enumerate()
            .map(|(idx, item)| NotificationMeta {
                id: &ids[idx],
                app_name: &item.data.app_name,
                timestamp_text: &notif_timestamps[idx],
                icon: notif_textures.get(idx).and_then(Option::as_ref),
                actions: &notif_action_vecs[idx],
                expanded: self.cc_expanded_notifications.contains(&item.id),
            })
            .collect();
        let collapsed_notification_apps: Vec<&str> = self
            .cc_collapsed_notification_apps
            .iter()
            .map(String::as_str)
            .collect();
        let muted_notification_apps_owned = self.muted_notification_apps_list();
        let muted_notification_apps: Vec<&str> = muted_notification_apps_owned
            .iter()
            .map(String::as_str)
            .collect();
        let notifications: Vec<_> = self
            .notification_history
            .iter()
            .rev()
            .zip(&ids)
            .map(|(item, id)| panels::NotificationEntry {
                id,
                title: &item.data.summary,
                body: &item.data.body,
                glyph: "bell",
                period: Self::notification_history_period(item, now_ms),
            })
            .collect();
        let uptime_raw = self.uptime_cached.clone();
        let uptime = if uptime_raw.is_empty() {
            String::new()
        } else {
            let localized =
                kaze_core::i18n::tr_with("control-center.home.uptime", &[("uptime", &uptime_raw)]);
            if localized.starts_with("!!") {
                format!("Uptime - {uptime_raw}")
            } else {
                localized
            }
        };
        let version = format!("Kaze Shell v{}", env!("CARGO_PKG_VERSION"));
        let compositor = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let stream_ids: Vec<String> = self
            .audio_streams
            .iter()
            .map(|s| s.id.to_string())
            .collect();
        let audio_streams: Vec<panels::AudioStream<'_>> = self
            .audio_streams
            .iter()
            .zip(&stream_ids)
            .map(|(s, id)| panels::AudioStream {
                id,
                title: &s.title,
                volume: s.volume,
                muted: s.muted,
            })
            .collect();
        let access_points: Vec<panels::NetworkAccessPoint<'_>> = self
            .access_points
            .iter()
            .map(|ap| panels::NetworkAccessPoint {
                id: &ap.id,
                ssid: &ap.ssid,
                signal: ap.signal,
                secure: ap.secure,
                saved: ap.saved,
                connected: ap.connected,
            })
            .collect();
        let bluetooth_devices: Vec<panels::BluetoothDevice<'_>> = self
            .bluetooth_devices
            .iter()
            .map(|dev| panels::BluetoothDevice {
                id: &dev.path,
                title: &dev.name,
                glyph: &dev.glyph,
                state: if dev.connected {
                    panels::BluetoothDeviceState::Connected
                } else if dev.paired {
                    panels::BluetoothDeviceState::Paired
                } else {
                    panels::BluetoothDeviceState::Available
                },
                battery: dev.battery,
            })
            .collect();
        let power_profiles: Vec<&str> = self.power_profiles.iter().map(String::as_str).collect();
        let audio_effects_profiles: Vec<&str> = self
            .easyeffects
            .effects_profiles(AudioEffectsProfileKind::Output)
            .iter()
            .map(String::as_str)
            .collect();
        let active_audio_effects = self
            .easyeffects
            .active_effects_profile(AudioEffectsProfileKind::Output);
        let audio_effects_input_profiles: Vec<&str> = self
            .easyeffects
            .effects_profiles(AudioEffectsProfileKind::Input)
            .iter()
            .map(String::as_str)
            .collect();
        let active_audio_effects_input = self
            .easyeffects
            .active_effects_profile(AudioEffectsProfileKind::Input);
        let output_dev_ids: Vec<String> =
            self.audio_sinks.iter().map(|d| d.id.to_string()).collect();
        let output_devices: Vec<AudioDevice<'_>> = self
            .audio_sinks
            .iter()
            .zip(&output_dev_ids)
            .map(|(dev, id)| AudioDevice {
                id: id.as_str(),
                name: &dev.label,
                is_default: self.audio_output_device.as_deref() == Some(dev.label.as_str()),
            })
            .collect();
        let input_dev_ids: Vec<String> = self
            .audio_sources
            .iter()
            .map(|d| d.id.to_string())
            .collect();
        let input_devices: Vec<AudioDevice<'_>> = self
            .audio_sources
            .iter()
            .zip(&input_dev_ids)
            .map(|(dev, id)| AudioDevice {
                id: id.as_str(),
                name: &dev.label,
                is_default: self.audio_input_device.as_deref() == Some(dev.label.as_str()),
            })
            .collect();
        let audio_menu_stream_id = match self.cc_audio_menu {
            Some(CcAudioMenu::Stream(sid)) => Some(sid.to_string()),
            _ => None,
        };
        let audio_device_menu = match (&self.cc_audio_menu, audio_menu_stream_id.as_deref()) {
            (Some(CcAudioMenu::Output), _) => Some(AudioMenuTarget::Output),
            (Some(CcAudioMenu::Input), _) => Some(AudioMenuTarget::Input),
            (Some(CcAudioMenu::Stream(_)), Some(sid)) => Some(AudioMenuTarget::Stream(sid)),
            _ => None,
        };
        let monitor_subtitles: Vec<String> = self
            .monitor_displays
            .iter()
            .map(|display| {
                if display.logical_size.0 > 0 && display.logical_size.1 > 0 {
                    format!(
                        "{}x{} ({}x)",
                        display.logical_size.0,
                        display.logical_size.1,
                        display.scale.max(1)
                    )
                } else {
                    display.id.clone()
                }
            })
            .collect();
        let monitor_subtitle_refs: Vec<&str> =
            monitor_subtitles.iter().map(String::as_str).collect();
        let monitor_disabled_reasons: Vec<&str> = self
            .monitor_displays
            .iter()
            .map(|display| {
                if display.controllable {
                    ""
                } else if !self.settings.config.brightness.enable_ddcutil {
                    "DDC/CI disabled in brightness settings"
                } else {
                    "Hardware brightness control unavailable"
                }
            })
            .collect();
        let monitors: Vec<panels::MonitorDisplay<'_>> = self
            .monitor_displays
            .iter()
            .map(|display| panels::MonitorDisplay {
                id: &display.id,
                label: &display.label,
                brightness: display.brightness,
                controllable: display.controllable,
            })
            .collect();
        let media_players: Vec<&str> = self.media_players.iter().map(String::as_str).collect();
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let today_ymd = cc_local_ymd_of(now_unix);
        let selected_ymd = self
            .cc_cal_selected_day
            .map(|day| (self.cc_cal_year, self.cc_cal_month, day));
        let hide_past = config.control_center.calendar_tab.hide_past_events;
        let past_grace = i64::from(
            config
                .control_center
                .calendar_tab
                .past_events_threshold_minutes,
        )
        .saturating_mul(60);
        let apply_past_filter = hide_past && (selected_ymd.is_none() || selected_ymd == today_ymd);
        let is_hidden_past = |ev: &kaze_calendar::CalendarEvent| -> bool {
            apply_past_filter && !ev.all_day && ev.end.saturating_add(past_grace) < now_unix
        };
        let event_time_fmt = if config.calendar.event_time_format.trim().is_empty() {
            "%H:%M"
        } else {
            config.calendar.event_time_format.as_str()
        };
        let event_date_fmt = if config.calendar.event_date_format.trim().is_empty() {
            "%A %e %B"
        } else {
            config.calendar.event_date_format.as_str()
        };
        let mut calendar_hidden_past_count = 0_usize;
        let mut calendar_event_lines: Vec<String> = Vec::new();
        for ev in self.calendar.events.iter().filter(|ev| !ev.declined) {
            let Some((start_ymd, end_ymd)) = cc_event_day_range(ev.start, ev.end, ev.all_day)
            else {
                continue;
            };
            if let Some(sel) = selected_ymd {
                if sel < start_ymd || sel > end_ymd {
                    continue;
                }
            }
            if is_hidden_past(ev) {
                calendar_hidden_past_count += 1;
                if !self.cc_cal_show_hidden_past {
                    continue;
                }
            }
            let time = if ev.all_day {
                "All day".to_owned()
            } else {
                format_local_unix_time(ev.start, event_time_fmt)
            };
            let prefix = if selected_ymd.is_none() && today_ymd != Some(start_ymd) {
                format!(
                    "{} {time}",
                    format_local_unix_time(ev.start, event_date_fmt)
                )
            } else {
                time
            };
            let line = if config.control_center.calendar_tab.show_events_location
                && !ev.location.trim().is_empty()
            {
                format!("{prefix}  {} ({})", ev.title, ev.location.trim())
            } else {
                format!("{prefix}  {}", ev.title)
            };
            calendar_event_lines.push(line);
        }
        let calendar_events: Vec<&str> = calendar_event_lines.iter().map(String::as_str).collect();
        let days_in_cal_month: u8 = match self.cc_cal_month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                let y = self.cc_cal_year;
                if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                    29
                } else {
                    28
                }
            }
            _ => 31,
        };
        let mut calendar_event_days: Vec<u8> = Vec::new();
        for ev in self.calendar.events.iter().filter(|ev| !ev.declined) {
            let Some((start_ymd, end_ymd)) = cc_event_day_range(ev.start, ev.end, ev.all_day)
            else {
                continue;
            };
            let month_start = (self.cc_cal_year, self.cc_cal_month, 1_u8);
            let month_end = (self.cc_cal_year, self.cc_cal_month, days_in_cal_month);
            if end_ymd < month_start || start_ymd > month_end {
                continue;
            }
            let first_day = if start_ymd <= month_start {
                1
            } else {
                start_ymd.2
            };
            let last_day = if end_ymd >= month_end {
                days_in_cal_month
            } else {
                end_ymd.2
            };
            for day in first_day..=last_day {
                calendar_event_days.push(day);
            }
        }
        calendar_event_days.sort_unstable();
        calendar_event_days.dedup();
        let unavailable_tabs = self.control_center_unavailable_tabs();
        let vpns: Vec<panels::VpnConnection<'_>> = self
            .vpns
            .iter()
            .map(|vpn| panels::VpnConnection {
                id: &vpn.path,
                name: &vpn.name,
                active: vpn.active,
                kind: "",
            })
            .collect();
        let modems: Vec<panels::ModemInfo<'_>> = self
            .modems
            .iter()
            .map(|m| panels::ModemInfo {
                id: &m.id,
                name: &m.name,
                operator: &m.operator,
                signal: m.signal,
                enabled: m.enabled,
                connected: m.connected,
            })
            .collect();
        let network_password_prompt =
            self.cc_network_prompt
                .as_ref()
                .map(|p| NetworkPasswordPrompt {
                    id: &p.id,
                    title: &p.title,
                    subtitle: &p.subtitle,
                    identity_input: Some(&p.username),
                    input: Some(&p.password),
                    password: p.password.value(),
                    revealed: p.revealed,
                    error: &p.error,
                    is_enterprise: p.is_enterprise,
                    username: p.username.value(),
                });
        let bluetooth_scan_remaining_secs = if self.bluetooth_scanning {
            self.bluetooth_scan_started_at.map(|started| {
                let elapsed = started.elapsed().as_secs();
                10_u64.saturating_sub(elapsed).min(10) as u8
            })
        } else {
            None
        };
        let scan_elapsed_ms = if self.network_scanning {
            self.network_scan_started_at
                .map_or(0.0, |s| s.elapsed().as_millis() as f32)
        } else if self.bluetooth_scanning {
            self.bluetooth_scan_started_at
                .map_or(0.0, |s| s.elapsed().as_millis() as f32)
        } else {
            0.0
        };
        let bluetooth_pairing =
            self.cc_bluetooth_pairing
                .as_ref()
                .map(|p| BluetoothPairingPrompt {
                    id: &p.id,
                    device_name: &p.device_name,
                    kind: match p.kind {
                        1 => BluetoothPairingKind::DisplayPin,
                        2 => BluetoothPairingKind::RequestPin,
                        3 => BluetoothPairingKind::RequestPasskey,
                        4 => BluetoothPairingKind::Authorize,
                        _ => BluetoothPairingKind::ConfirmPin,
                    },
                    pin: &p.pin,
                    input: Some(&p.input),
                    response: p.input.value(),
                });
        let peripheral_batteries: Vec<PeripheralBattery<'_>> = self
            .peripheral_batteries
            .iter()
            .map(|b| PeripheralBattery {
                id: &b.id,
                name: &b.name,
                percent: b.percent,
                charging: b.charging,
                glyph: &b.glyph,
            })
            .collect();
        let cpu_history: Vec<f32> = self.cpu_history.iter().copied().collect();
        let ram_history: Vec<f32> = self.ram_history.iter().copied().collect();
        let gpu_history: Vec<f32> = self.gpu_history.iter().copied().collect();
        let disks: Vec<SystemDisk<'_>> = self
            .sys_disks
            .iter()
            .map(|(mount, used_percent, detail)| SystemDisk {
                mount,
                used_percent: *used_percent,
                detail,
            })
            .collect();
        let weather_daily: Vec<WeatherForecastRow<'_>> = self
            .cc_weather_daily
            .iter()
            .map(|(label, glyph, temp, detail)| WeatherForecastRow {
                label,
                glyph,
                temp,
                detail,
            })
            .collect();
        let weather_hourly: Vec<WeatherForecastRow<'_>> = self
            .cc_weather_hourly
            .iter()
            .map(|(label, glyph, temp, detail)| WeatherForecastRow {
                label,
                glyph,
                temp,
                detail,
            })
            .collect();
        let screen_time_apps: Vec<ScreenTimeApp<'_>> = self
            .cc_screen_time_apps
            .iter()
            .map(|(app_id, name, duration_text, fraction)| ScreenTimeApp {
                app_id,
                name,
                duration_text,
                fraction: *fraction,
            })
            .collect();
        let screen_time_bars: Vec<(&str, f32)> = self
            .cc_screen_time_bars
            .iter()
            .map(|(label, frac)| (label.as_str(), *frac))
            .collect();
        let screen_time_text = if !self.cc_screen_time_total.is_empty() {
            match self.cc_screen_time_range {
                1 => format!("Week total: {}", self.cc_screen_time_total),
                2 => format!("Month total: {}", self.cc_screen_time_total),
                _ => format!("Today total: {}", self.cc_screen_time_total),
            }
        } else {
            String::new()
        };
        let media_position_us = if let Some(preview) = self
            .media_seek_preview_us
            .filter(|_| self.media_seek_drag_active())
        {
            preview
        } else if self.media_playing && self.media_length_us > 0 {
            let drift = self
                .media_position_synced_at
                .map_or(0, |t| t.elapsed().as_micros() as i64);
            (self.media_position_us + drift).clamp(0, self.media_length_us)
        } else {
            self.media_position_us
        };
        let top_processes: Vec<DashboardProcess<'_>> = self
            .top_processes
            .iter()
            .map(|(pid, name, cpu_percent, ram_mb)| DashboardProcess {
                pid: *pid,
                name: name.as_str(),
                cpu_percent: *cpu_percent,
                ram_mb: *ram_mb,
            })
            .collect();
        let service_health = [
            (
                "PipeWire",
                self.audio_output_device.is_some() || !self.audio_sinks.is_empty(),
            ),
            ("Network", self.network_connected),
            ("Bluetooth", self.bluetooth_available),
            ("Hyprland", is_hyprland_compositor()),
        ];
        let min_brightness = f32::from(min_brightness_percent(&config.brightness)) / 100.0;
        let smooth_scroll = self.motion.sync_cc_scroll(self.cc_scroll);
        let smooth_sidebar_scroll = self.motion.sync_cc_sidebar_scroll(self.cc_sidebar_scroll);
        let popup_open = model.active_tab == ControlCenterTab::Audio && audio_device_menu.is_some()
            || (model.active_tab == ControlCenterTab::Network && network_password_prompt.is_some())
            || (model.active_tab == ControlCenterTab::Bluetooth && bluetooth_pairing.is_some());
        let popup_progress = self.motion.sync_cc_popup(popup_open);
        let timer_snap = self.timer_status_snapshot(Instant::now());
        let timer_active = timer_snap.state != "idle";
        let timer_paused = timer_snap.state == "paused";
        let state = ControlCenterRenderState {
            model,
            unavailable_tabs: &unavailable_tabs,
            interaction,
            scroll_offset: smooth_scroll,
            sidebar_scroll_offset: smooth_sidebar_scroll,
            time_text: &self.clock_text,
            media_art: self.media_art_path.as_deref().map(Path::new),
            media_players: &media_players,
            active_media_player: &self.media_player,
            media_shuffle: self.media_shuffle,
            media_loop: &self.media_loop,
            media_position_us,
            media_length_us: self.media_length_us,
            media_spectrum: &self.media_spectrum,
            output_device: self.audio_output_device.as_deref(),
            input_device: self.audio_input_device.as_deref(),
            output_devices: &output_devices,
            input_devices: &input_devices,
            audio_device_menu,
            volume_overdrive: config.audio.enable_overdrive,
            audio_streams: &audio_streams,
            audio_effects_profiles: &audio_effects_profiles,
            active_audio_effects,
            audio_effects_input_profiles: &audio_effects_input_profiles,
            active_audio_effects_input,
            monitors: &monitors,
            monitor_subtitles: &monitor_subtitle_refs,
            monitor_disabled_reasons: &monitor_disabled_reasons,
            minimum_brightness: min_brightness,
            calendar_events: &calendar_events,
            calendar_year: self.cc_cal_year,
            calendar_month: self.cc_cal_month,
            calendar_today: self.cc_cal_today,
            calendar_selected_day: self.cc_cal_selected_day,
            calendar_event_days: &calendar_event_days,
            calendar_hidden_past_count,
            calendar_show_hidden_past: self.cc_cal_show_hidden_past,
            network_available: self.wifi_enabled || self.network_connected,
            network_details: &self.network_status,
            network_scanning: self.network_scanning,
            access_points: &access_points,
            vpns: &vpns,
            modems: &modems,
            network_password_prompt,
            bluetooth_adapter_present: Some(self.bluetooth_available),
            bluetooth_discoverable: self.bluetooth_discoverable,
            bluetooth_scanning: self.bluetooth_scanning,
            bluetooth_scan_remaining_secs,
            bluetooth_devices: &bluetooth_devices,
            bluetooth_pairing,
            power_profiles: &power_profiles,
            battery_details: &self.battery_details,
            battery_health_percent: self.battery_health_percent,
            battery_cycles: self.battery_cycles,
            charge_threshold_supported: self.charge_threshold_supported,
            charge_threshold_enabled: self.charge_threshold_enabled,
            charge_threshold_percent: self.charge_threshold_percent,
            peripheral_batteries: &peripheral_batteries,
            performance_inhibited: &self.performance_inhibited,
            notification_period: self.cc_notification_period,
            notifications: &notifications,
            notification_meta: &notification_meta,
            notifications_grouped: config.notification.group_by_app,
            collapsed_notification_apps: &collapsed_notification_apps,
            muted_notification_apps: &muted_notification_apps,
            replying_notification_id: self.cc_reply_state.as_ref().map(|(id, _, _)| *id),
            reply_input: self.cc_reply_state.as_ref().map(|(_, input, _)| input),
            cpu_history: &cpu_history,
            cpu_cores: &self.cpu_cores,
            ram_history: &ram_history,
            gpu_percent: self.gpu_percent,
            gpu_history: &gpu_history,
            gpu_temp_c: self.gpu_temp_c,
            gpu_vram_detail: &self.gpu_vram_detail,
            cpu_temp_c: self.cpu_temp_c,
            cpu_freq_ghz: self.cpu_freq_ghz,
            ram_detail: &self.ram_detail,
            swap_percent: self.swap_percent,
            load_avg: &self.load_avg,
            net_rx_rate: &self.net_rx_rate,
            net_tx_rate: &self.net_tx_rate,
            disks: &disks,
            top_processes: &top_processes,
            process_sort_ram: self.process_sort_ram,
            service_health: &service_health,
            recording_active: self.capture_recording_active,
            recording_label: &self.capture_recording_label,
            sharing_active: self.capture_sharing_active,
            sharing_label: &self.capture_sharing_label,
            weather_location: &self.cc_weather_location,
            weather_glyph: &self.cc_weather_glyph,
            weather_feels_like: &self.cc_weather_feels_like,
            weather_humidity: &self.cc_weather_humidity,
            weather_wind: &self.cc_weather_wind,
            weather_forecast_mode: self.cc_weather_forecast_mode,
            weather_daily: &weather_daily,
            weather_hourly: &weather_hourly,
            screen_time_range: self.cc_screen_time_range,
            screen_time_text: &screen_time_text,
            screen_time_total: &self.cc_screen_time_total,
            screen_time_apps: &screen_time_apps,
            screen_time_bars: &screen_time_bars,
            timer_active,
            timer_paused,
            timer_remaining_secs: timer_snap.remaining_secs,
            timer_total_secs: timer_snap.total_secs,
            timer_label: &timer_snap.label,
            timer_dnd: if timer_active {
                timer_snap.dnd_managed
            } else {
                self.cc_timer_dnd
            },
            scan_elapsed_ms,
            tab_offset_y,
            tab_fade,
            sidebar_indicator,
            popup_progress,
            now_ms: ui_now_ms,
        };
        let metadata = ControlCenterMetadata {
            wallpaper_path: self.wallpaper_path.as_deref().map(Path::new),
            hostname: self.hostname.as_str(),
            uptime: &uptime,
            version: &version,
            compositor_label: &compositor,
        };
        let sidebar_to_panel =
            |mode: kaze_config::config_types::ControlCenterSidebarMode| match mode {
                kaze_config::config_types::ControlCenterSidebarMode::Compact => {
                    SidebarMode::Compact
                }
                kaze_config::config_types::ControlCenterSidebarMode::Full => SidebarMode::Full,
                kaze_config::config_types::ControlCenterSidebarMode::None => SidebarMode::None,
            };
        let is_default_shortcuts = config.control_center.shortcuts
            == kaze_config::config_types::default_control_center_shortcuts();
        let custom_shortcuts: Vec<HomeShortcutConfig> = if is_default_shortcuts {
            Vec::new()
        } else {
            config
                .control_center
                .shortcuts
                .iter()
                .map(|sc| match sc.r#type.as_str() {
                    "wifi" => HomeShortcutConfig {
                        id: "toggle:0".to_owned(),
                        label: "Wi-Fi".to_owned(),
                        glyph: "wifi".to_owned(),
                        active: self.wifi_enabled,
                        forced: false,
                        subtitle: self.network_ssid.clone(),
                    },
                    "bluetooth" => HomeShortcutConfig {
                        id: "toggle:1".to_owned(),
                        label: "Bluetooth".to_owned(),
                        glyph: "bluetooth".to_owned(),
                        active: self.bluetooth_powered,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "notification" | "dnd" => HomeShortcutConfig {
                        id: "toggle:2".to_owned(),
                        label: "DND".to_owned(),
                        glyph: "bell-off".to_owned(),
                        active: self.notifications.dnd,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "caffeine" => HomeShortcutConfig {
                        id: "toggle:3".to_owned(),
                        label: "Caffeine".to_owned(),
                        glyph: "coffee".to_owned(),
                        active: self.caffeine_active,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "nightlight" => HomeShortcutConfig {
                        id: "toggle:4".to_owned(),
                        label: "Night Light".to_owned(),
                        glyph: "moon".to_owned(),
                        active: self.nightlight_active,
                        forced: self.nightlight_forced,
                        subtitle: String::new(),
                    },
                    "power_profile" => HomeShortcutConfig {
                        id: "toggle:5".to_owned(),
                        label: self.power_profile.clone(),
                        glyph: "gauge".to_owned(),
                        active: self.power_profile != "balanced",
                        forced: false,
                        subtitle: String::new(),
                    },
                    "dark_mode" => {
                        let (label, glyph, active) = match config.theme.mode {
                            kaze_config::config_types::ThemeMode::Dark => ("Dark", "moon", true),
                            kaze_config::config_types::ThemeMode::Light => ("Light", "sun", false),
                            kaze_config::config_types::ThemeMode::Auto => {
                                ("Auto", "contrast", true)
                            }
                        };
                        HomeShortcutConfig {
                            id: "shortcut:dark_mode".to_owned(),
                            label: label.to_owned(),
                            glyph: glyph.to_owned(),
                            active,
                            forced: false,
                            subtitle: String::new(),
                        }
                    }
                    "audio" => HomeShortcutConfig {
                        id: "shortcut:audio".to_owned(),
                        label: "Audio".to_owned(),
                        glyph: if self.control_center.audio_muted {
                            "volume-off".to_owned()
                        } else {
                            "volume-2".to_owned()
                        },
                        active: self.control_center.audio_muted,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "mic_mute" => HomeShortcutConfig {
                        id: "shortcut:mic_mute".to_owned(),
                        label: "Mic".to_owned(),
                        glyph: if self.control_center.mic_muted {
                            "microphone-off".to_owned()
                        } else {
                            "microphone".to_owned()
                        },
                        active: self.control_center.mic_muted,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "weather" => HomeShortcutConfig {
                        id: "shortcut:weather".to_owned(),
                        label: "Weather".to_owned(),
                        glyph: "cloud".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: self.control_center.weather_temp.clone(),
                    },
                    "calendar" => HomeShortcutConfig {
                        id: "shortcut:calendar".to_owned(),
                        label: "Calendar".to_owned(),
                        glyph: "calendar".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "wallpaper" => HomeShortcutConfig {
                        id: "shortcut:wallpaper".to_owned(),
                        label: "Wallpaper".to_owned(),
                        glyph: "photo".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "color_picker" => HomeShortcutConfig {
                        id: "shortcut:color_picker".to_owned(),
                        label: "Color Picker".to_owned(),
                        glyph: "palette".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "settings" => HomeShortcutConfig {
                        id: "shortcut:settings".to_owned(),
                        label: "Settings".to_owned(),
                        glyph: "settings".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "screenshot" => HomeShortcutConfig {
                        id: "shortcut:screenshot".to_owned(),
                        label: "Screenshot".to_owned(),
                        glyph: "camera".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "clipboard" => HomeShortcutConfig {
                        id: "shortcut:clipboard".to_owned(),
                        label: "Clipboard".to_owned(),
                        glyph: "clipboard".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "session" | "power" => HomeShortcutConfig {
                        id: "shortcut:session".to_owned(),
                        label: "Session".to_owned(),
                        glyph: "power".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    "lock" => HomeShortcutConfig {
                        id: "shortcut:lock".to_owned(),
                        label: "Lock".to_owned(),
                        glyph: "lock".to_owned(),
                        active: false,
                        forced: false,
                        subtitle: String::new(),
                    },
                    other => {
                        let id = if other.starts_with("plugin:") {
                            other.to_owned()
                        } else {
                            format!("shortcut:{other}")
                        };
                        HomeShortcutConfig {
                            id,
                            label: other.to_owned(),
                            glyph: "bolt".to_owned(),
                            active: false,
                            forced: false,
                            subtitle: String::new(),
                        }
                    }
                })
                .collect()
        };
        let needs_direct = notifications_only
            || !is_default_shortcuts
            || config.control_center.sidebar_section_mode != config.control_center.sidebar_mode
            || !config.control_center.sidebar_order.is_empty()
            || !config.control_center.show_shortcut_labels
            || !config.control_center.show_session_button
            || !config.control_center.show_avatar_border
            || config.control_center.calendar_tab.show_week_numbers
            || !config.control_center.calendar_tab.show_events_card
            || !config.control_center.media_tab.show_visualizer;
        if !needs_direct {
            return parity_bridge::render_control_center_panel_measured(
                config,
                &self.style,
                bar,
                &state,
                metadata,
                max_body_size,
            );
        }
        let cc_cfg = &config.control_center;
        let effective_mode = if notifications_only {
            kaze_config::config_types::ControlCenterSidebarMode::None
        } else {
            cc_cfg.sidebar_mode
        };
        let (sidebar, width_factor) = match effective_mode {
            kaze_config::config_types::ControlCenterSidebarMode::Compact => {
                (SidebarMode::Compact, 0.85)
            }
            kaze_config::config_types::ControlCenterSidebarMode::Full => (SidebarMode::Full, 1.0),
            kaze_config::config_types::ControlCenterSidebarMode::None => (SidebarMode::None, 0.75),
        };
        let width = (f64::from(cc_cfg.width).clamp(400.0, 1200.0) as f32) * width_factor;
        let shell = &config.shell;
        let mut runtime = kaze_ui::kit_layout::RuntimeStyle::default();
        runtime.set_corner_radius_scale(shell.corner_radius_scale);
        runtime.button_borders = shell.button_borders;
        runtime.input_borders = shell.input_borders;
        runtime.card_borders = shell.card_borders;
        runtime.popup_borders = shell.popup_borders && shell.panel.borders;
        runtime.popup_shadows = shell.panel.shadow;
        runtime.close_buttons = shell.show_close_buttons;
        let direction = match shell.shadow.direction {
            kaze_config::config_types::ShadowDirection::Center => {
                kaze_render::core::styles::ShadowDirection::Center
            }
            kaze_config::config_types::ShadowDirection::Down => {
                kaze_render::core::styles::ShadowDirection::Down
            }
            kaze_config::config_types::ShadowDirection::Up => {
                kaze_render::core::styles::ShadowDirection::Up
            }
            kaze_config::config_types::ShadowDirection::Left => {
                kaze_render::core::styles::ShadowDirection::Left
            }
            kaze_config::config_types::ShadowDirection::Right => {
                kaze_render::core::styles::ShadowDirection::Right
            }
            kaze_config::config_types::ShadowDirection::DownLeft => {
                kaze_render::core::styles::ShadowDirection::DownLeft
            }
            kaze_config::config_types::ShadowDirection::DownRight => {
                kaze_render::core::styles::ShadowDirection::DownRight
            }
            kaze_config::config_types::ShadowDirection::UpLeft => {
                kaze_render::core::styles::ShadowDirection::UpLeft
            }
            kaze_config::config_types::ShadowDirection::UpRight => {
                kaze_render::core::styles::ShadowDirection::UpRight
            }
        };
        let tmode = shell.panel.transparency_mode;
        let bg_opacity =
            kaze_config::config_types::detached_panel_background_opacity_for_transparency_mode(
                tmode,
            );
        let card_opacity =
            kaze_config::config_types::panel_card_opacity_for_transparency_mode(tmode, bg_opacity);
        let shadow_style = kaze_render::core::styles::ShadowStyle {
            direction,
            alpha: shell.shadow.alpha,
        };
        let panel_style = PanelRenderStyle {
            runtime,
            font_family: shell.font_family.clone(),
            content_scale: config.accessibility.ui_scale,
            font_scale: config.accessibility.font_scale,
            background_opacity: bg_opacity,
            card_opacity,
            shadow: shadow_style,
            ..PanelRenderStyle::default()
        };
        let avatar_pb =
            (!shell.avatar_path.trim().is_empty()).then(|| PathBuf::from(shell.avatar_path.trim()));
        let mut cc_width = width;
        let mut cc_height = 520.0_f32;
        if let Some((max_w, max_h)) = max_body_size {
            let scale = panel_style.content_scale.max(0.25);
            cc_width = cc_width.min((max_w / scale).max(320.0));
            cc_height = cc_height.min((max_h / scale).max(240.0));
        }
        let render_config = ControlCenterRenderConfig {
            width: cc_width,
            height: cc_height,
            sidebar,
            sidebar_section_mode: Some(sidebar_to_panel(cc_cfg.sidebar_section_mode)),
            hidden_tabs: cc_cfg
                .hidden_tabs
                .iter()
                .filter_map(|t| ControlCenterTab::parse(t.trim()))
                .collect(),
            sidebar_order: cc_cfg
                .sidebar_order
                .iter()
                .filter_map(|t| ControlCenterTab::parse(t.trim()))
                .collect(),
            shadow_enabled: shell.panel.shadow,
            border_width: shell.panel.border_width,
            show_shortcut_labels: cc_cfg.show_shortcut_labels,
            show_session_button: cc_cfg.show_session_button,
            show_avatar_border: cc_cfg.show_avatar_border,
            shortcuts: custom_shortcuts,
            calendar_show_week_numbers: cc_cfg.calendar_tab.show_week_numbers,
            calendar_show_events_card: cc_cfg.calendar_tab.show_events_card,
            calendar_first_weekday: 0,
            media_show_visualizer: cc_cfg.media_tab.show_visualizer,
            wallpaper_path: metadata.wallpaper_path.map(Path::to_path_buf),
            avatar_path: avatar_pb,
            username: std::env::var("USER").unwrap_or_default(),
            host: metadata.hostname.to_owned(),
            uptime: metadata.uptime.to_owned(),
            version: metadata.version.to_owned(),
            compositor_label: metadata.compositor_label.to_owned(),
            date_text: self.date_text.clone(),
            style: panel_style,
        };
        let (mut scene, mut hits, metrics) = render_control_center_with_metrics(
            &render_config,
            &state,
            &Palette::from_theme_style(&self.style),
        );
        let bleed = kaze_render::core::styles::SurfaceShadowBleed::compute(
            shadow_style,
            true,
            kaze_ui::kit_layout::Style::POPUP_SHADOW_SAFETY_PAD,
        );
        if !shell.panel.shadow {
            let ox = bleed.left as f32;
            let oy = bleed.top as f32;
            let offset = kaze_render::core::styles::Mat3::translate(ox, oy);
            scene.width += (bleed.left + bleed.right) as u32;
            scene.height += (bleed.top + bleed.bottom) as u32;
            if let Some(paint) = &mut scene.paint_scene {
                paint.width = scene.width;
                paint.height = scene.height;
                for op in &mut paint.ops {
                    match op {
                        kaze_render::PaintOp::PushClip { rect, .. }
                        | kaze_render::PaintOp::BlurRegion { rect, .. } => {
                            rect.x += ox;
                            rect.y += oy;
                        }
                        kaze_render::PaintOp::Rect { transform, .. }
                        | kaze_render::PaintOp::Text { transform, .. }
                        | kaze_render::PaintOp::Glyph { transform, .. }
                        | kaze_render::PaintOp::Image { transform, .. }
                        | kaze_render::PaintOp::Ring { transform, .. }
                        | kaze_render::PaintOp::Spinner { transform, .. } => {
                            *transform = offset.mul(*transform);
                        }
                        _ => {}
                    }
                }
            }
            for hit in &mut hits {
                hit.rect.x += ox;
                hit.rect.y += oy;
            }
        }
        let body_w = scene.width - (bleed.left + bleed.right) as u32;
        let body_h = scene.height - (bleed.top + bleed.bottom) as u32;
        let top_y =
            bar.bar_margin_edge + bar.bar_height as i32 + shell.panel.floating_offset - bleed.top;
        let panel = RenderedPanel {
            width: scene.width,
            height: scene.height,
            anchor: Anchor::TOP,
            margins: (top_y, 0, 0, 0),
            input_rect: Some((bleed.left, bleed.top, body_w as i32, body_h as i32)),
            scene,
            hits,
        };
        (panel, metrics)
    }

    fn with_vm_hub_state<T>(
        &self,
        pressed_panel_hit: Option<&str>,
        (tab_offset_x, tab_fade, scroll_offset): (f32, f32, f32),
        render: impl FnOnce(&extras::VmHubState<'_>) -> T,
    ) -> T {
        let now_ms = self.motion_elapsed_ms();
        let mut name_input = self.vm_hub_name_input.clone();
        if self.vm_hub_tab == extras::VmHubTab::Create && !self.settings_owns_vm_keyboard() {
            name_input.focus(true, now_ms);
        }
        let cursor_chars = {
            let val = name_input.value();
            let byte_at = name_input.cursor().min(val.len());
            val[..byte_at].chars().count()
        };
        let port_fwd_refs: Vec<Vec<&str>> = self
            .vm_hub_items
            .iter()
            .map(|v| v.port_forwards.iter().map(String::as_str).collect())
            .collect();
        let items: Vec<extras::VmHubItem<'_>> = self
            .vm_hub_items
            .iter()
            .zip(port_fwd_refs.iter())
            .map(|(v, fwds)| extras::VmHubItem {
                name: v.name.as_str(),
                distro: v.distro.as_str(),
                state: v.state.as_str(),
                ssh_port: v.ssh_port,
                cpus: v.cpus,
                mem_mb: v.mem_mb,
                disk: v.disk_size.as_str(),
                firmware: v.firmware.as_str(),
                port_forwards: fwds.as_slice(),
                share_dir: v.share_dir.as_deref(),
            })
            .collect();
        let snap_items: Vec<extras::VmHubSnapshotItem<'_>> = self
            .vm_hub_snaps
            .iter()
            .map(|s| extras::VmHubSnapshotItem {
                tag: s.tag.as_str(),
                date: s.date.as_str(),
                vm_size: s.vm_size.as_str(),
            })
            .collect();
        let vm_interaction = extras::Interaction {
            hovered: self.panel_hover.as_deref(),
            pressed: pressed_panel_hit,
            focused: self
                .settings_focus
                .as_deref()
                .filter(|_| self.vm_settings_visible()),
        };
        render(&extras::VmHubState {
            tab: self.vm_hub_tab,
            kvm_ready: self.vm_hub_kvm_ready,
            cli_available: self.vm_hub_cli_available,
            status_message: &self.vm_hub_status,
            items: &items,
            distros: extras::DEFAULT_VM_DISTROS,
            armed_delete: self.vm_hub_armed_delete.as_deref(),
            expanded_snapshots_vm: self.vm_hub_snaps_vm.as_deref(),
            snapshots_loading: self.vm_hub_snaps_loading,
            snapshots: &snap_items,
            armed_snapshot_delete: self.vm_hub_armed_snap_delete.as_deref(),
            selected_preset: self.vm_hub_preset,
            name_query: name_input.value(),
            name_input: Some(&name_input),
            name_cursor: Some(cursor_chars),
            now_ms,
            scroll_offset,
            tab_offset_x,
            tab_fade,
            interaction: vm_interaction,
        })
    }

    fn vm_motion(&mut self) -> (f32, f32, f32) {
        self.vm_hub_scroll = self.vm_hub_scroll.min(self.vm_hub_max_scroll());
        self.motion.sync_vm_hub(
            u8::from(self.vm_hub_tab == extras::VmHubTab::Create),
            self.vm_hub_scroll,
        )
    }

    pub(super) fn render_parity_panel(
        &mut self,
        active: &PanelId,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Option<RenderedPanel> {
        self.last_panel_monitor = (monitor_w, monitor_h);
        let max_body_size = Some(self.panel_max_body_size(monitor_w, monitor_h));
        let pressed_panel_hit = self
            .pressed_target
            .as_ref()
            .filter(|t| t.surface_id == "kaze-panel")
            .map(|t| t.hit_id.clone());
        let (_, bar) = self.popup_bar_geometry(monitor_w, monitor_h);
        let panel = match active {
            PanelId::Launcher => {
                if self.launcher.take_selection_reveal() {
                    self.reveal_launcher_selection();
                }
                let categories = self.launcher_categories();
                let selected =
                    (!self.launcher.results().is_empty()).then_some(self.launcher.selected());
                let (selection_glide, scroll_offset) = self
                    .motion
                    .sync_launcher(selected, self.launcher.pixel_scroll);
                let panel_input = panels::PanelInteraction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..panels::PanelInteraction::default()
                };
                let now_ms = self.ui_started_at.elapsed().as_millis() as u64;
                let display_query = self.launcher.display_query();
                let mut search_input = self.launcher.text_input.clone();
                search_input.focus(true, now_ms);
                let mut overview_providers =
                    crate::live_features::builtin_launcher_provider_overview(
                        &self.settings.config.shell.launcher,
                    );
                overview_providers.extend(self.launcher_dmenu_overview.iter().cloned());
                let common_prefix = crate::live_features::launcher_common_prefix(
                    &self.settings.config.shell.launcher,
                );
                let show_providers =
                    self.launcher_section == 2 || display_query.trim() == common_prefix;
                let providers_overview: Vec<LauncherProviderOverviewItem<'_>> = if show_providers {
                    overview_providers
                        .iter()
                        .map(|(id, title, prefix, description, glyph)| {
                            LauncherProviderOverviewItem {
                                id: id.as_str(),
                                title: title.as_str(),
                                prefix: prefix.as_str(),
                                description: description.as_str(),
                                glyph: glyph.as_str(),
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let ctx_data = self.launcher_context_menu_index.and_then(|idx| {
                    let result = self.launcher.results().get(idx)?;
                    let entry = self
                        .desktop_entries
                        .iter()
                        .find(|e| e.path == Path::new(&result.id));
                    let pin_key = entry.map_or(result.id.as_str(), |e| e.id.as_str());
                    let pin_pos = self
                        .settings
                        .config
                        .shell
                        .launcher
                        .pinned
                        .iter()
                        .position(|p| p == pin_key || p == &result.id);
                    let actions: Vec<(&str, &str)> = entry
                        .map(|e| {
                            e.actions
                                .iter()
                                .map(|a| (a.id.as_str(), a.name.as_str()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let anchor_rect = self
                        .last_panel_hits
                        .iter()
                        .find(|h| h.id == format!("result:{idx}"))
                        .map(|h| h.rect);
                    Some((
                        idx,
                        result.title.as_str(),
                        pin_pos.is_some(),
                        actions,
                        pin_pos.is_some_and(|p| p > 0),
                        pin_pos.is_some_and(|p| {
                            p + 1 < self.settings.config.shell.launcher.pinned.len()
                        }),
                        anchor_rect,
                    ))
                });
                let ctx_actions_slice: Vec<(&str, &str)> =
                    ctx_data.as_ref().map_or_else(Vec::new, |d| d.3.clone());
                let context_menu = ctx_data.as_ref().map(|d| LauncherContextMenu {
                    index: d.0,
                    title: d.1,
                    pinned: d.2,
                    actions: &ctx_actions_slice,
                    can_move_up: d.4,
                    can_move_down: d.5,
                    anchor_rect: d.6,
                });
                let popup_progress = self.motion.sync_launcher_ctx(context_menu.is_some());
                let state = panels::LauncherRenderState {
                    query: &display_query,
                    input: Some(&search_input),
                    search_focused: true,
                    ignore_mouse: self.settings.config.shell.launcher.ignore_mouse,
                    now_ms,
                    placeholder: self
                        .launcher
                        .prompt_title
                        .as_deref()
                        .unwrap_or("Search applications..."),
                    results: self.launcher.results(),
                    selected,
                    selection_glide,
                    scroll_offset,
                    section: self.launcher_section,
                    sort_by_usage: self.launcher_sort_by_usage,
                    category: categories
                        .iter()
                        .position(|name| Some(name.as_str()) == self.launcher.category())
                        .unwrap_or(0),
                    context_menu,
                    context_menu_scroll: self.launcher_context_scroll.offset(),
                    popup_progress,
                    providers_overview: &providers_overview,
                    drag_source_index: self.launcher_drag_source,
                    reorder_target: self.launcher_reorder_target,
                    interaction: panel_input,
                    ..panels::LauncherRenderState::default()
                };
                let panel = parity_bridge::render_launcher_panel_parity_sized(
                    &self.settings.config,
                    &self.style,
                    bar,
                    &state,
                    &categories,
                    max_body_size,
                );
                if let Some(menu) = context_menu {
                    let style = parity_bridge::detached_panel_style(&self.settings.config);
                    let extent = menu.content_extent(&style);
                    let viewport = panel
                        .hits
                        .iter()
                        .find(|h| {
                            h.id.strip_suffix(":track") == Some(LauncherContextMenu::SCROLLBAR)
                        })
                        .map_or(extent, |track| track.rect.height);
                    self.launcher_context_scroll.set_extents(viewport, extent);
                }
                panel
            }
            PanelId::ControlCenter | PanelId::Notifications => {
                let hovered = self.panel_hover.clone();
                let focused = self.cc_keyboard_focused_hit.clone();
                let panel_input = panels::PanelInteraction {
                    hovered: hovered.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    focused: focused.as_deref(),
                };
                let (panel, mut metrics) = self.render_control_center_parity(
                    bar,
                    *active == PanelId::Notifications,
                    panel_input,
                    max_body_size,
                );
                if !self.settings.config.shell.panel.shadow {
                    if let Some((x, y, _, _)) = panel.input_rect {
                        if let Some(bounds) = &mut metrics.sidebar {
                            bounds.x += x as f32;
                            bounds.y += y as f32;
                        }
                        if let Some(scroll) = &mut metrics.network_scroll {
                            scroll.viewport.x += x as f32;
                            scroll.viewport.y += y as f32;
                        }
                        if let Some(scroll) = &mut metrics.weather_scroll {
                            scroll.viewport.x += x as f32;
                            scroll.viewport.y += y as f32;
                        }
                    }
                }
                self.cc_sidebar_rect = metrics.sidebar;
                self.cc_notification_scroll_max = metrics.notification_scroll_max;
                self.cc_network_scroll = metrics.network_scroll;
                self.cc_weather_scroll = metrics.weather_scroll;
                if let Some(scroll) = metrics.network_scroll {
                    let clamped = self.cc_scroll.min(scroll.max_offset());
                    if self.cc_scroll != clamped {
                        self.cc_scroll = clamped;
                        self.motion.snap_cc_scroll(clamped);
                    }
                } else if let Some(scroll) = metrics.weather_scroll {
                    let clamped = self.cc_scroll.min(scroll.max_offset());
                    if self.cc_scroll != clamped {
                        self.cc_scroll = clamped;
                        self.motion.snap_cc_scroll(clamped);
                    }
                } else if let Some(max) = metrics.notification_scroll_max {
                    let clamped = self.cc_scroll.min(max);
                    if self.cc_scroll != clamped {
                        self.cc_scroll = clamped;
                        self.motion.snap_cc_scroll(clamped);
                    }
                }
                panel
            }
            PanelId::Clipboard => {
                let list_offset = self.motion.sync_clipboard_scroll(self.clipboard_scroll);
                let indices = self.clipboard_indices();
                let decoded_images: Vec<Option<kaze_render::core::Texture>> = indices
                    .iter()
                    .map(|&index| {
                        let arc_bytes = self
                            .clipboard_meta
                            .get(index)
                            .and_then(|meta| meta.image_bytes.as_ref())?;
                        let bytes = arc_bytes.as_ref();
                        let mut key: u64 = 0xcbf2_9ce4_8422_2325;
                        for &b in bytes {
                            key ^= u64::from(b);
                            key = key.wrapping_mul(0x0100_0000_01b3);
                        }
                        if let Some(tex) = self.clipboard_tex_cache.get(&key) {
                            return Some(tex.clone());
                        }
                        let tex = if self.live_mode {
                            let cache_key = kaze_render::core::async_cache::TextureKey {
                                source: format!("clip:{key}"),
                                revision: key,
                                target_w: 128,
                                target_h: 128,
                            };
                            let owned_bytes = Arc::clone(arc_bytes);
                            let wakeup = self.wallpaper_scan_wakeup.clone();
                            match self.async_tex_cache.acquire_or_request(cache_key, move || {
                                let res =
                                    kaze_wayland::shell_wl::clipboard_thumbnailer::make_thumbnail(
                                        &owned_bytes,
                                        128,
                                    )
                                    .and_then(|thumb| {
                                        kaze_render::core::Texture::new(
                                            thumb.width,
                                            thumb.height,
                                            thumb.rgba,
                                        )
                                    })
                                    .ok_or_else(|| "clipboard thumbnail decode failed".to_owned());
                                if let Some(cb) = wakeup {
                                    cb();
                                }
                                res
                            }) {
                                kaze_render::core::async_cache::TextureState::Ready(t) => t,
                                _ => return None,
                            }
                        } else {
                            let thumb =
                                kaze_wayland::shell_wl::clipboard_thumbnailer::make_thumbnail(
                                    bytes, 128,
                                )?;
                            kaze_render::core::Texture::new(thumb.width, thumb.height, thumb.rgba)?
                        };
                        if self.clipboard_tex_cache.len() >= 32 {
                            if let Some(old) = self.clipboard_tex_order.pop_front() {
                                self.clipboard_tex_cache.remove(&old);
                            }
                        }
                        self.clipboard_tex_cache.insert(key, tex.clone());
                        self.clipboard_tex_order.push_back(key);
                        Some(tex)
                    })
                    .collect();
                let entries: Vec<_> = indices
                    .iter()
                    .enumerate()
                    .map(|(pos, &index)| {
                        let entry = &self.clipboard.entries[index];
                        let meta = self.clipboard_meta.get(index);
                        extras::ClipboardEntry {
                            mime: meta.map_or("text/plain", |m| m.mime.as_str()),
                            text: &entry.text,
                            metadata: meta.map_or("", |m| m.metadata.as_str()),
                            pinned: entry.pinned,
                            image: decoded_images.get(pos).and_then(Option::as_ref),
                            ..extras::ClipboardEntry::default()
                        }
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                let display_clip_query = if self.clipboard_preedit.is_empty() {
                    self.clipboard_query.clone()
                } else {
                    let mut at = self.clipboard_cursor.min(self.clipboard_query.len());
                    while at > 0 && !self.clipboard_query.is_char_boundary(at) {
                        at -= 1;
                    }
                    format!(
                        "{}{}{}",
                        &self.clipboard_query[..at],
                        self.clipboard_preedit,
                        &self.clipboard_query[at..]
                    )
                };
                let now_ms = self.motion_elapsed_ms();
                let mut clip_input = self.clipboard_editor.search_input.clone();
                clip_input.focus(true, now_ms);
                let cursor_chars = {
                    let val = clip_input.value();
                    let byte_at = clip_input.cursor().min(val.len());
                    val[..byte_at].chars().count() + self.clipboard_preedit.chars().count()
                };
                let sel_filtered = indices
                    .iter()
                    .position(|&index| index == self.clipboard.selected)
                    .or_else(|| (!indices.is_empty()).then_some(0));
                let preview_index = sel_filtered.and_then(|pos| indices.get(pos).copied());
                let preview_identity =
                    preview_index.and_then(|index| self.clipboard_preview_identity(index));
                if self.rendered_clipboard_preview.is_some()
                    && self.rendered_clipboard_preview != preview_identity
                {
                    self.clipboard_preview_scroll = 0.0;
                }
                self.rendered_clipboard_preview = preview_identity;
                let (selected_color_rgba, selected_url, selected_path, selected_multiline) =
                    if let Some(actual_idx) = preview_index {
                        let is_img = self
                            .clipboard_meta
                            .get(actual_idx)
                            .is_some_and(|m| m.mime.starts_with("image/"));
                        if !is_img {
                            if let Some(entry) = self.clipboard.entries.get(actual_idx) {
                                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                                for &b in entry.text.as_bytes().iter().take(4096) {
                                    h ^= u64::from(b);
                                    h = h.wrapping_mul(0x0100_0000_01b3);
                                }
                                let cached = self
                                    .clipboard_selected_classify
                                    .filter(|(i, hash, ..)| *i == actual_idx && *hash == h);
                                if let Some((_, _, color, url, path, multi)) = cached {
                                    (color, url, path, multi)
                                } else {
                                    let trimmed = entry.text.trim();
                                    let color = crate::live_features::parse_css_color(trimmed);
                                    let url = (trimmed.starts_with("http://")
                                        || trimmed.starts_with("https://"))
                                        && !trimmed.chars().any(char::is_whitespace);
                                    let path =
                                        !url && expand_safe_local_clipboard_path(trimmed).is_some();
                                    let multi =
                                        entry.text.lines().filter(|l| !l.trim().is_empty()).count()
                                            >= 2;
                                    self.clipboard_selected_classify =
                                        Some((actual_idx, h, color, url, path, multi));
                                    (color, url, path, multi)
                                }
                            } else {
                                (None, false, false, false)
                            }
                        } else {
                            (None, false, false, false)
                        }
                    } else {
                        (None, false, false, false)
                    };
                let (panel, metrics) = parity_bridge::render_clipboard_panel_parity(
                    &self.settings.config,
                    &self.style,
                    monitor_h,
                    &extras::ClipboardState {
                        entries: &entries,
                        query: &display_clip_query,
                        active_filter: self.clipboard_filter,
                        input: Some(&clip_input),
                        cursor: Some(cursor_chars),
                        now_ms,
                        selected: sel_filtered,
                        list_offset,
                        history_pointer: self.panel_scroll_hover.map(|pointer| pointer.in_view),
                        preview_offset: self.clipboard_preview_scroll,
                        confirming_delete: indices
                            .iter()
                            .position(|&i| self.pending_delete_matches(i)),
                        confirming_clear: self.clipboard_confirm_clear
                            == Some(self.clipboard_generation),
                        paused: self.clipboard_paused,
                        selected_color_rgba,
                        selected_url,
                        selected_path,
                        selected_multiline,
                        has_image_action: !self
                            .settings
                            .config
                            .shell
                            .clipboard_image_action_command
                            .trim()
                            .is_empty(),
                        interaction: extra_input,
                        ..extras::ClipboardState::default()
                    },
                );
                self.clipboard_metrics = metrics;
                self.clipboard_scroll = self
                    .clipboard_scroll
                    .clamp(0.0, metrics.history.max_offset());
                self.clipboard_preview_scroll = metrics.preview.offset;
                panel
            }
            PanelId::Calendar => {
                let year = self.calendar.year;
                let month = self.calendar.month;
                let current_month = format_local_time("%Y-%m") == format!("{year:04}-{month:02}");
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |time| time.as_secs() as i64);
                let month_events = self.calendar_month_event_indices();
                let events: Vec<_> = month_events
                    .iter()
                    .filter_map(|&(idx, day_start, day_end)| {
                        let event = self.calendar.events.get(idx)?;
                        let has_link =
                            !event.url.trim().is_empty() || !event.web_url.trim().is_empty();
                        Some(extras::CalendarEvent {
                            title: &event.title,
                            detail: &event.location,
                            days: (day_start, day_end),
                            color: None,
                            passed: CalendarPanel::event_passed(event, now),
                            link: has_link,
                        })
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                let (month_offset_x, month_fade, agenda_offset) =
                    self.motion
                        .sync_calendar(year, month, self.calendar_agenda_scroll);
                let (panel, agenda_max) = parity_bridge::render_calendar_panel_measured(
                    &self.settings.config,
                    &self.style,
                    bar,
                    &extras::CalendarState {
                        year,
                        month,
                        today: current_month
                            .then(|| format_local_time("%d").parse().ok())
                            .flatten(),
                        selected: Some(self.calendar.selected_day),
                        events: &events,
                        agenda_offset,
                        month_offset_x,
                        month_fade,
                        hide_passed: self
                            .settings
                            .config
                            .control_center
                            .calendar_tab
                            .hide_past_events,
                        show_week_numbers: self
                            .settings
                            .config
                            .control_center
                            .calendar_tab
                            .show_week_numbers,
                        interaction: extra_input,
                        ..extras::CalendarState::default()
                    },
                );
                self.rendered_calendar_links.retain(|index, _| {
                    panel
                        .hits
                        .iter()
                        .any(|h| hit_index(&h.id, "event-link:") == Some(*index))
                });
                let date = (year, month, self.calendar.selected_day);
                for index in panel
                    .hits
                    .iter()
                    .filter_map(|h| hit_index(&h.id, "event-link:"))
                {
                    let Some(event) = month_events
                        .get(index)
                        .and_then(|&(i, _, _)| self.calendar.events.get(i))
                    else {
                        continue;
                    };
                    if self
                        .rendered_calendar_links
                        .get(&index)
                        .is_none_or(|key| !key.matches(date, event))
                    {
                        self.rendered_calendar_links
                            .insert(index, Arc::new(CalendarLinkTarget::new(date, event)));
                    }
                }
                self.calendar_agenda_max = agenda_max;
                self.calendar_agenda_scroll = self.calendar_agenda_scroll.min(agenda_max);
                panel
            }
            PanelId::Switcher => {
                let sw_cfg = &self.settings.config.shell.window_switcher;
                let icon_textures: Vec<Option<kaze_render::core::Texture>> = self
                    .switcher
                    .windows
                    .iter()
                    .map(|(id, _)| {
                        if !sw_cfg.show_app_icon {
                            return None;
                        }
                        let app_id = self
                            .running_windows
                            .iter()
                            .find(|w| &w.id == id)
                            .map(|w| w.app_id.as_str())?;
                        let entry = self.desktop_entries.iter().find(|e| {
                            e.id.eq_ignore_ascii_case(app_id)
                                || e.name.eq_ignore_ascii_case(app_id)
                                || e.startup_wm_class.eq_ignore_ascii_case(app_id)
                        })?;
                        let path = self
                            .icon_paths
                            .get(&entry.path.to_string_lossy().into_owned())?;
                        if self.live_mode {
                            kaze_render::load_scaled_image_texture(path, 64, 64)
                        } else {
                            kaze_render::load_scaled_image_texture_sync(path, 64, 64)
                        }
                    })
                    .collect();
                let items: Vec<_> = self
                    .switcher
                    .windows
                    .iter()
                    .enumerate()
                    .map(|(idx, (id, title))| extras::SwitcherItem {
                        title,
                        subtitle: self
                            .running_windows
                            .iter()
                            .find(|window| &window.id == id)
                            .map_or("", |window| window.app_id.as_str()),
                        icon: icon_textures.get(idx).and_then(Option::as_ref),
                        thumbnail: self.switcher_thumbnails.get(id),
                        minimized: self.minimized_windows.contains(id),
                        ..extras::SwitcherItem::default()
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                let mode = match sw_cfg.style {
                    kaze_config::config_types::WindowSwitcherStyle::Carousel => {
                        extras::SwitcherMode::Carousel
                    }
                    kaze_config::config_types::WindowSwitcherStyle::Compact => {
                        extras::SwitcherMode::Compact
                    }
                    kaze_config::config_types::WindowSwitcherStyle::Grid => {
                        extras::SwitcherMode::Grid
                    }
                    kaze_config::config_types::WindowSwitcherStyle::Icons => {
                        extras::SwitcherMode::Icons
                    }
                };
                let selected = self.switcher.selected % items.len().max(1);
                let selection_glide = match mode {
                    extras::SwitcherMode::Compact | extras::SwitcherMode::Carousel => self
                        .motion
                        .sync_switcher_selection(selected, Some(items.len())),
                    extras::SwitcherMode::Grid | extras::SwitcherMode::Icons => (!items.is_empty())
                        .then(|| self.motion.sync_switcher(selected))
                        .flatten(),
                };
                parity_bridge::render_switcher_panel_parity(
                    &self.settings.config,
                    &self.style,
                    &extras::SwitcherState {
                        output_width: monitor_w,
                        output_height: monitor_h,
                        mode,
                        items: &items,
                        selected: self.switcher.selected,
                        selection_glide,
                        grid_first_row: self.switcher_grid_row,
                        scroll_pointer: self.panel_scroll_hover.map(|pointer| pointer.position),
                        show_count: sw_cfg.show_count,
                        show_caption: sw_cfg.show_caption,
                        scope_label: Some(self.switcher_scope_label()),
                        interaction: extra_input,
                    },
                )
            }
            PanelId::Custom(name) if name == "wallpaper" => {
                let stride = extras::WallpaperState::row_stride(
                    self.settings.config.accessibility.ui_scale,
                    self.settings.config.shell.panel.wallpaper_show_names,
                );
                let target_scroll = self.wallpaper_panel.scroll_offset as f32 * stride;
                let scroll_offset = self.motion.sync_wallpaper_scroll(target_scroll);
                let config = &self.settings.config;
                let style = &self.style;
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                let active_wallpaper = self.wallpaper_target_path();
                let tiles: Vec<_> = self
                    .wallpaper_panel
                    .items
                    .iter()
                    .map(|item| extras::WallpaperTile {
                        path: &item.path,
                        name: &item.name,
                        active: active_wallpaper == Some(item.path.as_str()),
                        favorite: self.wallpaper_favorites.contains(&item.path),
                        directory: self.wallpaper_dirs.contains(&item.path),
                        ..extras::WallpaperTile::default()
                    })
                    .collect();
                let filtered = self.wallpaper_filtered_indices();
                let selected_tile = self
                    .wallpaper_keyboard_selected
                    .then(|| filtered.get(self.wallpaper_panel.selected).copied())
                    .flatten();
                let sort_glyph = kaze_shell_panels::wallpaper_panel::WallpaperSortMode::from_index(
                    self.wallpaper_sort_mode,
                )
                .glyph();
                let theme_mode_idx = match config.theme.mode {
                    kaze_config::config_types::ThemeMode::Light => 1,
                    kaze_config::config_types::ThemeMode::Auto => 2,
                    kaze_config::config_types::ThemeMode::Dark => 0,
                };
                let palette_src_idx = match config.theme.source {
                    kaze_config::config_types::PaletteSource::Wallpaper => 1,
                    kaze_config::config_types::PaletteSource::Custom => 2,
                    kaze_config::config_types::PaletteSource::Builtin
                    | kaze_config::config_types::PaletteSource::Community => 0,
                };
                let current_fav =
                    active_wallpaper.is_some_and(|p| self.wallpaper_favorites.contains(p));
                let wp_display_query = self.wallpaper_panel.display_query();
                let mut wp_input = TextInput::new(&self.wallpaper_panel.query);
                let (begin, end) = self.wallpaper_panel.preedit_range.unwrap_or((-1, -1));
                wp_input.set_preedit_with_range(&self.wallpaper_panel.preedit, begin, end);
                let connectors = self.wallpaper_connectors();
                let mut monitor_opts: Vec<&str> = vec!["ALL"];
                monitor_opts.extend(connectors.iter().map(String::as_str));
                let palette_opts: Vec<&str> = kaze_theme::builtin_palettes::builtin_palettes()
                    .iter()
                    .map(|p| p.name)
                    .collect();
                let cur_subdir = self
                    .wallpaper_subdir
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let popup_progress = self.motion.sync_wp_menu(
                    self.wallpaper_monitor_menu_open
                        || self.wallpaper_palette_menu_open
                        || self.wallpaper_color_picker_open,
                );
                parity_bridge::render_wallpaper_panel_parity(
                    config,
                    style,
                    bar,
                    &extras::WallpaperState {
                        tiles: &tiles,
                        filter: &wp_display_query,
                        input: Some(&wp_input),
                        cursor: Some(wp_input.cursor()),
                        now_ms: self.motion_elapsed_ms(),
                        flatten: self.wallpaper_flatten,
                        can_navigate_up: self.wallpaper_subdir.is_some(),
                        current_subdir: &cur_subdir,
                        monitor: &self.wallpaper_target_monitor,
                        palette_name: &config.theme.builtin_palette,
                        source: palette_src_idx,
                        crop: &self.wallpaper_panel.fill_mode,
                        mode: theme_mode_idx,
                        sort_glyph,
                        selected: selected_tile,
                        current_favorite: current_fav,
                        favorites_only: self.wallpaper_favorites_only,
                        scroll_offset,
                        grid_pointer: self.panel_scroll_hover.map(|pointer| pointer.in_view),
                        monitor_menu_open: self.wallpaper_monitor_menu_open,
                        monitor_options: &monitor_opts,
                        palette_menu_open: self.wallpaper_palette_menu_open,
                        palette_options: &palette_opts,
                        color_picker_open: self.wallpaper_color_picker_open,
                        popup_progress,
                        interaction: extra_input,
                        ..extras::WallpaperState::default()
                    },
                )
            }
            PanelId::Custom(name) if name == "session" => {
                let config = &self.settings.config;
                let style = &self.style;
                let hovered = self.panel_hover.as_deref();
                let session = SessionParity::from_config(config);
                let selected = if self.session_keyboard_selected && !session.entries.is_empty() {
                    Some(self.session_selected_idx.min(session.entries.len() - 1))
                } else {
                    None
                };
                let now = Instant::now();
                let confirming = self
                    .session_countdown
                    .filter(|_| self.session_countdown_matches(&session))
                    .map(|(entry, deadline, duration_seconds)| Countdown {
                        entry,
                        remaining_seconds: deadline.saturating_duration_since(now).as_secs_f64(),
                        duration_seconds,
                    });
                parity_bridge::render_session_panel_parity(
                    config,
                    style,
                    bar,
                    &SessionPanelState {
                        hovered: hovered.and_then(|hit| hit_index(hit, "action:")),
                        selected,
                        confirming,
                    },
                )
            }
            PanelId::Custom(name) if name == "settings" => {
                let active_tab = self.settings.active_tab();
                let page = self.settings_page.filter(|(tab, _)| *tab == active_tab);
                let tab_idx = page.map_or_else(|| settings_page(active_tab), |(_, index)| index);
                let subtab_idx = if page.is_some() {
                    self.settings_subtab
                } else {
                    0
                };
                let (w, h) = self
                    .settings_window_size
                    .unwrap_or_else(|| parity_session::settings_window_size(monitor_w, monitor_h));
                let rail_height = h.max(480);
                let rail_anchor = (tab_idx, rail_height);
                if self.settings_rail_anchor != Some(rail_anchor)
                    && self.settings.query().trim().is_empty()
                    && !self.settings_menu_open
                    && self.settings_sidebar_drag.active_id.is_none()
                {
                    let target = if self
                        .settings_rail_anchor
                        .is_some_and(|(tab, _)| tab == tab_idx)
                    {
                        self.settings_focus
                            .as_deref()
                            .and_then(|id| hit_index(id, "tab:"))
                            .unwrap_or(tab_idx)
                    } else {
                        tab_idx
                    };
                    self.settings_sidebar_scroll = SettingsParity::reveal_sidebar_tab(
                        target,
                        rail_height,
                        self.settings_sidebar_scroll,
                    );
                    self.settings_rail_anchor = Some(rail_anchor);
                }
                let (
                    sidebar_indicator_y,
                    content_offset_x,
                    content_offset_y,
                    content_fade,
                    menu_progress,
                    content_scroll,
                    sidebar_scroll,
                ) = self.motion.sync_settings_motion(
                    tab_idx,
                    parity_session::settings_tab_rail_y(tab_idx),
                    subtab_idx,
                    self.settings_subview,
                    self.settings_menu_open,
                    self.settings_scroll,
                    self.settings_sidebar_scroll,
                );
                let vm_motion = if tab_idx == parity_session::SETTINGS_VM_TAB
                    && self.settings.query().trim().is_empty()
                {
                    self.vm_motion()
                } else {
                    (0.0, 0.0, 0.0)
                };
                let overridden_refs: Vec<&str> = self
                    .settings_overridden_paths
                    .iter()
                    .map(String::as_str)
                    .collect();
                let state = SettingsParity {
                    pending_reset: self.pending_settings_reset,
                    tab: tab_idx,
                    active_subtab: subtab_idx,
                    active_bar: self.settings_target_bar.as_deref(),
                    expanded_groups: self.settings_expanded_groups.as_deref(),
                    query: self.settings.query(),
                    advanced: self.settings_advanced,
                    overridden_only: self.settings_overridden_only,
                    overridden_paths: &overridden_refs,
                    search_focused: self.settings_focus.as_deref() == Some("search"),
                    focused_hit: self.settings_focus.as_deref(),
                    hovered_hit: self.panel_hover.as_deref(),
                    content_scroll,
                    sidebar_scroll,
                };
                let subview = match self.settings_subview {
                    1 => parity_session::SettingsSubview::PaletteInspector,
                    2 => parity_session::SettingsSubview::Hooks,
                    3 => parity_session::SettingsSubview::Plugins,
                    4 => self
                        .settings_target_widget
                        .as_deref()
                        .map_or(parity_session::SettingsSubview::None, |w| {
                            parity_session::SettingsSubview::WidgetInspector(w)
                        }),
                    _ => parity_session::SettingsSubview::None,
                };
                let search_caret = (self.settings_focus.as_deref() == Some("search"))
                    .then(|| self.settings_search_input.cursor());
                let focused_text_caret =
                    self.settings_text_input.as_ref().map(|(_, ti)| ti.cursor());
                let installed_plugin_refs: Vec<&str> =
                    self.installed_plugins.iter().map(String::as_str).collect();
                let extras = parity_session::SettingsParityExtras {
                    clipboard_storage: &self.clipboard_storage,
                    notification_storage: &self.notification_storage,
                    confirm_storage: self.storage_confirm,
                    installed_plugins: &installed_plugin_refs,
                    validation_error: self.settings_error.as_deref(),
                    search_caret,
                    focused_text_caret,
                    focused_input: if state.search_focused {
                        Some(&self.settings_search_input)
                    } else {
                        self.settings_text_input.as_ref().map(|(_, ti)| ti)
                    },
                    now_ms: self.motion_elapsed_ms(),
                    menu_open: self.settings_menu_open,
                    menu_progress,
                    subview,
                    optimizer: Some(&self.optimizer.view),
                    scrollbar_hovered: matches!(
                        self.panel_hover.as_deref(),
                        Some("settings-scrollbar" | "content-scroll")
                    ),
                    sidebar_scrollbar_hovered: matches!(
                        self.panel_hover.as_deref(),
                        Some("sidebar-scrollbar" | "sidebar-scroll")
                    ),
                    sidebar_indicator_y,
                    content_offset_x,
                    content_offset_y,
                    content_fade,
                    can_rename_bar: {
                        let active_bar_name = self
                            .settings_target_bar
                            .as_deref()
                            .or_else(|| self.settings.config.bars.first().map(|b| b.name.as_str()))
                            .filter(|s| !s.is_empty())
                            .unwrap_or("default");
                        self.settings_renameable_bars.contains(active_bar_name)
                    },
                };
                let surface = parity_session::render_settings_parity_with_vm(
                    &self.settings.config,
                    &state,
                    &extras,
                    &kaze_ui::Palette::from_theme_style(&self.style),
                    w,
                    h,
                    |canvas, bounds| {
                        let mut style = parity_bridge::extra_style(
                            parity_bridge::detached_panel_style(&self.settings.config),
                        );
                        style.ui_scale = canvas.theme.content_scale;
                        self.with_vm_hub_state(pressed_panel_hit.as_deref(), vm_motion, |vm| {
                            vm.draw(canvas, &style, bounds, true);
                        });
                    },
                );
                let top_y = ((monitor_h.saturating_sub(surface.0.height)) / 2 + 23) as i32;
                parity_bridge::RenderedPanel {
                    width: surface.0.width,
                    height: surface.0.height,
                    anchor: Anchor::TOP,
                    margins: (top_y, 0, 0, 0),
                    input_rect: None,
                    scene: surface.0,
                    hits: surface.1,
                }
            }
            PanelId::Custom(name) if name == "polkit" => {
                let polkit_icon = (!self.polkit_icon_name.is_empty())
                    .then(|| {
                        let resolved = if Path::new(&self.polkit_icon_name).is_file() {
                            Some(self.polkit_icon_name.clone())
                        } else {
                            self.icon_paths.get(&self.polkit_icon_name).cloned()
                        };
                        resolved.and_then(|path| {
                            if self.live_mode {
                                kaze_render::load_scaled_image_texture(&path, 48, 48)
                            } else {
                                kaze_render::load_scaled_image_texture_sync(&path, 48, 48)
                            }
                        })
                    })
                    .flatten();
                let theme = parity_session::control_theme_from_config(&self.settings.config);
                let now_ms = self.motion.sync_polkit_spinner(
                    self.polkit_authenticating && parity_session::is_m3_expressive(theme),
                );
                parity_bridge::render_polkit_panel_parity(
                    &self.style,
                    &PolkitParity {
                        message: &self.polkit.action_message,
                        prompt: &self.polkit_prompt,
                        supplementary: (!self.polkit.error_message.is_empty())
                            .then_some(self.polkit.error_message.as_str()),
                        error: !self.polkit.error_message.is_empty(),
                        icon: polkit_icon.as_ref(),
                        authenticating: self.polkit_authenticating,
                        identity: self.polkit.selected_identity(),
                        identity_switchable: self.polkit.identities.len() > 1,
                        password_chars: self.polkit.password_mask().chars().count(),
                        now_ms,
                        theme,
                        ..PolkitParity::default()
                    },
                )
            }
            PanelId::Custom(name) if name == "theme-hub" => {
                let dark_mode = self.effective_theme_mode_dark();
                let active_palette = if self.settings.config.theme.source
                    == kaze_config::config_types::PaletteSource::Wallpaper
                {
                    "wallpaper"
                } else if self.settings.config.theme.source
                    == kaze_config::config_types::PaletteSource::Custom
                    && !self.settings.config.theme.custom_palette.is_empty()
                {
                    self.settings.config.theme.custom_palette.as_str()
                } else {
                    self.settings.config.theme.builtin_palette.as_str()
                };
                let now_ms = self.motion_elapsed_ms();
                let hub_tab_idx =
                    usize::from(self.theme_hub_tab == extras::ThemeHubTab::Palettes) as u8;
                let (tab_offset_x, tab_fade, scroll_offset) = self
                    .motion
                    .sync_theme_hub(hub_tab_idx, self.theme_hub_scroll);
                let mut hub_text_input = self.theme_hub_input.clone();
                hub_text_input.focus(true, now_ms);
                let cursor_chars = {
                    let s = hub_text_input.value();
                    let cur = hub_text_input.cursor().min(s.len());
                    s.get(..cur).map_or(0, |p| p.chars().count())
                };
                let presets = self.theme_hub_presets();
                let palettes = self.theme_hub_palettes_view(active_palette);
                let hub_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                parity_bridge::render_theme_hub_panel_parity(
                    &self.settings.config,
                    &self.style,
                    monitor_h,
                    &extras::ThemeHubState {
                        tab: self.theme_hub_tab,
                        active_style: &self.theme_hub_active_style,
                        active_palette,
                        dark_mode,
                        presets: &presets,
                        palettes: &palettes,
                        query: hub_text_input.value(),
                        input: Some(&hub_text_input),
                        cursor: Some(cursor_chars),
                        now_ms,
                        selected: self.theme_hub_selected,
                        scroll_offset,
                        tab_offset_x,
                        tab_fade,
                        interaction: hub_input,
                    },
                )
            }
            PanelId::Custom(name) if name == "keybinds" => {
                let now_ms = self.motion_elapsed_ms();
                let mut kb_input = self.keybinds_input.clone();
                kb_input.focus(true, now_ms);
                let cursor_chars = {
                    let val = kb_input.value();
                    let byte_at = kb_input.cursor().min(val.len());
                    val[..byte_at].chars().count()
                };
                let items: Vec<extras::KeybindItem<'_>> = self
                    .keybinds_items
                    .iter()
                    .map(|(group, chord, desc)| extras::KeybindItem {
                        group: group.as_str(),
                        chord: chord.as_str(),
                        desc: desc.as_str(),
                    })
                    .collect();
                let kb_interaction = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    pressed: pressed_panel_hit.as_deref(),
                    ..extras::Interaction::default()
                };
                let scroll_offset = self.motion.sync_keybinds_scroll(self.keybinds_scroll);
                parity_bridge::render_keybinds_panel_parity(
                    &self.settings.config,
                    &self.style,
                    monitor_h,
                    &extras::KeybindsState {
                        items: &items,
                        query: kb_input.value(),
                        active_group: self.keybinds_group.as_deref(),
                        selected_index: self.keybinds_selected,
                        status_message: &self.keybinds_status,
                        input: Some(&kb_input),
                        cursor: Some(cursor_chars),
                        now_ms,
                        scroll_offset,
                        interaction: kb_interaction,
                    },
                )
            }
            PanelId::Custom(name) if name == "vm" => {
                let motion = self.vm_motion();
                self.with_vm_hub_state(pressed_panel_hit.as_deref(), motion, |vm| {
                    parity_bridge::render_vm_hub_panel_parity(
                        &self.settings.config,
                        &self.style,
                        monitor_h,
                        vm,
                    )
                })
            }
            PanelId::Custom(name) if name == "avatar-picker" => {
                let (dir, entries_owned): (&str, Vec<(String, bool)>) =
                    if let Some(ref dlg) = self.avatar_file_dialog {
                        (
                            dlg.directory.as_str(),
                            dlg.entries
                                .iter()
                                .map(|e| (e.trim_end_matches('/').to_owned(), e.ends_with('/')))
                                .collect(),
                        )
                    } else {
                        ("", Vec::new())
                    };
                let thumbs: Vec<Option<kaze_render::core::Texture>> = entries_owned
                    .iter()
                    .enumerate()
                    .map(|(idx, (name, is_dir))| {
                        if *is_dir || idx >= 48 {
                            return None;
                        }
                        let full = Path::new(dir).join(name);
                        let p = full.to_string_lossy();
                        if self.live_mode {
                            kaze_render::load_scaled_image_texture(&p, 96, 96)
                        } else {
                            kaze_render::load_scaled_image_texture_sync(&p, 96, 96)
                        }
                    })
                    .collect();
                let entries: Vec<FileEntry<'_>> = entries_owned
                    .iter()
                    .zip(thumbs.iter())
                    .map(|((name, is_dir), thumb)| FileEntry {
                        name: name.as_str(),
                        directory: *is_dir,
                        thumbnail: thumb.as_ref(),
                    })
                    .collect();
                parity_bridge::render_dialog_panel_parity(
                    &self.settings.config,
                    &self.style,
                    &DialogParity::File {
                        directory: dir,
                        entries: &entries,
                        mode: FilePickerMode::Open,
                        query: parity_session::FilePickerQuery::Editing {
                            input: &self.avatar_dialog_filter,
                            now_ms: self.motion_elapsed_ms(),
                        },
                        selected: self.avatar_dialog_selected,
                        grid: self.avatar_dialog_grid,
                        show_hidden: false,
                        name: "",
                        scroll: self.avatar_dialog_scroll,
                    },
                )
            }
            PanelId::Custom(name) if name == "setup-wizard" => {
                let theme_str = match self.settings.config.theme.mode {
                    kaze_config::config_types::ThemeMode::Light => "light",
                    kaze_config::config_types::ThemeMode::Auto => "auto",
                    kaze_config::config_types::ThemeMode::Dark => "dark",
                };
                let setup_thumbs: Vec<Option<kaze_render::core::Texture>> =
                    if self.setup_file_dialog_open {
                        self.setup_file_dialog_entries
                            .iter()
                            .enumerate()
                            .map(|(idx, e)| {
                                if e.ends_with('/') || idx >= 48 {
                                    return None;
                                }
                                let full = Path::new(&self.setup_file_dialog_dir).join(e);
                                let p = full.to_string_lossy();
                                if self.live_mode {
                                    kaze_render::load_scaled_image_texture(&p, 96, 96)
                                } else {
                                    kaze_render::load_scaled_image_texture_sync(&p, 96, 96)
                                }
                            })
                            .collect()
                    } else {
                        vec![None; self.setup_file_dialog_entries.len()]
                    };
                let entries: Vec<FileEntry<'_>> = self
                    .setup_file_dialog_entries
                    .iter()
                    .zip(setup_thumbs.iter())
                    .map(|(e, thumb)| FileEntry {
                        name: e.trim_end_matches('/'),
                        directory: e.ends_with('/'),
                        thumbnail: thumb.as_ref(),
                    })
                    .collect();
                let theme = parity_session::control_theme_from_config(&self.settings.config);
                let (surface, body) = parity_session::render_setup_wizard_measured(
                    &parity_session::SetupWizardParity {
                        wallpaper: self.wallpaper_path.as_deref().unwrap_or(""),
                        theme: theme_str,
                        use_wallpaper_colors: self.wizard_wallpaper_colors,
                        wallpaper_scheme: &self.settings.config.theme.wallpaper_scheme,
                        selected_palette: &self.setup_palette,
                        file_dialog_open: self.setup_file_dialog_open,
                        file_grid: self.setup_file_dialog_grid,
                        directory: &self.setup_file_dialog_dir,
                        entries: &entries,
                        selected_file: self.setup_file_dialog_selected,
                        file_scroll: self.setup_file_dialog_scroll,
                        body_scroll: self.setup_wizard_body.offset,
                        ..parity_session::SetupWizardParity::default()
                    },
                    &kaze_ui::Palette::from_theme_style(&self.style),
                    theme,
                );
                self.setup_wizard_body = body;
                if self.setup_file_dialog_open || body.max_offset() == 0.0 {
                    self.setup_wizard_touch = None;
                }
                parity_bridge::RenderedPanel {
                    width: surface.0.width,
                    height: surface.0.height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene: surface.0,
                    hits: surface.1,
                }
            }
            PanelId::Custom(name) if name == "color-picker" => {
                let palette = kaze_ui::Palette::from_theme_style(&self.style);
                let theme = parity_session::control_theme_from_config(&self.settings.config);
                self.color_picker_state.theme = theme;
                let surface = parity_session::render_color_picker_state_with_theme(
                    &self.color_picker_state,
                    &palette,
                    theme,
                );
                parity_bridge::RenderedPanel {
                    width: surface.0.width,
                    height: surface.0.height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene: surface.0,
                    hits: surface.1,
                }
            }
            PanelId::Custom(name) if name == "eyedropper" => {
                let focused = self.focused_output.clone();
                let scene = self.render_eyedropper_scene(focused.as_deref(), monitor_w, monitor_h);
                parity_bridge::RenderedPanel {
                    width: monitor_w,
                    height: monitor_h,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene,
                    hits: Vec::new(),
                }
            }
            PanelId::Custom(name) if name == "region-capture" => {
                let focused = self.focused_output.clone();
                let scene =
                    self.render_region_capture_scene(focused.as_deref(), monitor_w, monitor_h);
                parity_bridge::RenderedPanel {
                    width: monitor_w,
                    height: monitor_h,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene,
                    hits: Vec::new(),
                }
            }
            PanelId::Custom(name) if name == "annotate" => {
                self.render_annotation_panel(monitor_w, monitor_h)
            }
            PanelId::Custom(name) if name == "plugin-layer" => {
                let width = 420u32;
                let height = 320u32;
                let bounds = Rect {
                    x: 16.0,
                    y: 16.0,
                    width: width as f32 - 32.0,
                    height: height as f32 - 32.0,
                };
                let tree = self
                    .plugin_layer_tree
                    .clone()
                    .unwrap_or_else(|| UiTreeNode {
                        kind: "label".to_owned(),
                        key: "empty".to_owned(),
                        props: std::collections::BTreeMap::new(),
                        children: Vec::new(),
                    });
                let mut layer = PluginLayer::from_tree(&tree, bounds);
                let draw = layer.paint(&self.style);
                let mut scene = Scene::new(width, height);
                let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                scene.push(kaze_render::RenderCommand::RoundedRect {
                    rect: kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32),
                    radius: kaze_render::core::CornerRadius::uniform(12.0),
                    color: Color::rgba(
                        to_u8(self.style.surface.r),
                        to_u8(self.style.surface.g),
                        to_u8(self.style.surface.b),
                        245,
                    ),
                });
                let fg = ui_draw_list_to_scene(&draw, width, height);
                for cmd in fg.commands {
                    scene.push(cmd);
                }
                RenderedPanel {
                    width,
                    height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene,
                    hits: Vec::new(),
                }
            }
            PanelId::Custom(name) if name == "confirm" => {
                let width = 460u32;
                let height = 240u32;
                let draw = self
                    .confirm_dialog
                    .as_ref()
                    .map(|(dialog, _)| dialog.paint_styled(&self.style, width, height))
                    .unwrap_or_default();
                RenderedPanel {
                    width,
                    height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    input_rect: None,
                    scene: wrap_confirmation_body(
                        ui_draw_list_to_scene(&draw, width, height),
                        ConfirmDialog::message_bounds(width, height),
                    ),
                    hits: draw.hit_regions,
                }
            }
            PanelId::Overview => {
                let ws_owned = self.build_overview_workspaces();
                let mut win_cards_by_ws: Vec<Vec<extras::OverviewWindowCard<'_>>> =
                    Vec::with_capacity(ws_owned.len());
                for ws in &ws_owned {
                    let cards = ws
                        .windows
                        .iter()
                        .map(|w| {
                            let rw = self.running_windows.iter().find(|r| r.id == w.id);
                            extras::OverviewWindowCard {
                                id: &w.id,
                                title: &w.title,
                                app_id: rw.map_or("", |r| r.app_id.as_str()),
                                focused: rw.is_some_and(|r| r.focused),
                            }
                        })
                        .collect();
                    win_cards_by_ws.push(cards);
                }
                let ws_cards: Vec<extras::OverviewWorkspaceCard<'_>> = ws_owned
                    .iter()
                    .enumerate()
                    .map(|(i, ws)| extras::OverviewWorkspaceCard {
                        id: ws.id,
                        name: &ws.name,
                        active: ws.active,
                        urgent: ws.urgent,
                        windows: &win_cards_by_ws[i],
                    })
                    .collect();
                let shell = &self.settings.config.shell;
                let mut runtime = kaze_ui::kit_layout::RuntimeStyle::default();
                runtime.set_corner_radius_scale(shell.corner_radius_scale);
                runtime.button_borders = shell.button_borders;
                runtime.input_borders = shell.input_borders;
                runtime.card_borders = shell.card_borders;
                runtime.popup_borders = shell.popup_borders && shell.panel.borders;
                runtime.popup_shadows = shell.panel.shadow;
                runtime.close_buttons = shell.show_close_buttons;
                let bg_opacity =
                    kaze_config::config_types::detached_panel_background_opacity_for_transparency_mode(
                        shell.panel.transparency_mode,
                    );
                let extra_style = extras::ExtraStyle {
                    runtime,
                    font_family: shell.font_family.clone(),
                    ui_scale: self.settings.config.accessibility.ui_scale,
                    panel_opacity: bg_opacity,
                    card_opacity:
                        kaze_config::config_types::panel_card_opacity_for_transparency_mode(
                            shell.panel.transparency_mode,
                            bg_opacity,
                        ),
                    ..extras::ExtraStyle::default()
                };
                let (scene, hits) = extras::render_overview_parity(
                    &Palette::from_theme_style(&self.style),
                    &extra_style,
                    &extras::OverviewState {
                        output_width: monitor_w,
                        output_height: monitor_h,
                        workspaces: &ws_cards,
                        selected_workspace: self.overview.selected,
                        focused_window: self.overview_capture.focused_window,
                        columns: self.overview.columns.max(3),
                        search: self.overview_capture.query(),
                        search_input: Some(&self.overview_capture.search_input),
                        now_ms: self.motion_elapsed_ms(),
                        interaction: extras::Interaction {
                            hovered: self.panel_hover.as_deref(),
                            pressed: pressed_panel_hit.as_deref(),
                            ..extras::Interaction::default()
                        },
                    },
                );
                self.overview_selection_lost = false;
                let top_y = (monitor_h.saturating_sub(scene.height) / 2) as i32;
                RenderedPanel {
                    width: scene.width,
                    height: scene.height,
                    anchor: Anchor::TOP,
                    margins: (top_y, 0, 0, 0),
                    input_rect: None,
                    scene,
                    hits,
                }
            }
            _ => return None,
        };
        Some(panel)
    }

    fn render_fallback_panel(&self, active: &PanelId, monitor_w: u32) -> RenderedPanel {
        let (width, height, top) = if *active == PanelId::Overview {
            (760, 480, 80)
        } else {
            (480, 420, 60)
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let draw = if *active == PanelId::Overview {
            self.overview
                .render_workspaces(&self.style, bounds, &self.build_overview_workspaces(), "")
                .1
        } else {
            self.launcher.render(&self.style, bounds).1
        };
        let anchor_x = self.panel_manager.context().anchor_x;
        let (anchor, margins) = if anchor_x.is_some() {
            (
                Anchor::TOP | Anchor::LEFT,
                PanelManager::compute_anchored_margins(
                    anchor_x,
                    width,
                    monitor_w,
                    self.bar_height as i32 + self.bar_margin_edge + 6,
                ),
            )
        } else {
            (Anchor::TOP, (top, 0, 0, 0))
        };
        RenderedPanel {
            width,
            height,
            anchor,
            margins,
            input_rect: None,
            scene: ui_draw_list_to_scene(&draw, width, height),
            hits: draw.hit_regions,
        }
    }

    fn osd_parity_state(&self, level: f32) -> extras::OsdState<'_> {
        if let Some(content) = &self.osd_content {
            return extras::OsdState {
                kind: extras::OsdKind::Custom {
                    icon: &content.icon,
                    text: &content.text,
                    progress: content.progress,
                    inactive: content.inactive,
                },
                vertical: self.settings.config.osd.orientation == "vertical"
                    && content.text.is_empty(),
                opacity: self.settings.config.osd.background_opacity,
            };
        }
        let kind = match self.osd.kind {
            OsdKind::Volume | OsdKind::Microphone | OsdKind::MicVolume => extras::OsdKind::Audio {
                level,
                muted: self.osd.muted,
                input: !matches!(self.osd.kind, OsdKind::Volume),
                device: None,
            },
            OsdKind::Brightness => extras::OsdKind::Brightness(level),
            OsdKind::KeyboardBacklight => extras::OsdKind::KeyboardBacklight(level),
            OsdKind::CapsLock => extras::OsdKind::LockKeys {
                key: extras::LockKey::Caps,
                enabled: level > 0.0,
            },
            OsdKind::LockKeys => extras::OsdKind::LockKeys {
                key: self.osd_lock_key,
                enabled: level > 0.0,
            },
            OsdKind::KeyboardLayout => extras::OsdKind::KeyboardLayout(&self.osd_layout_label),
            OsdKind::MediaVolume => extras::OsdKind::Media {
                label: &self.osd_media_player,
                level: Some(self.osd.value),
            },
            OsdKind::Media => extras::OsdKind::Media {
                label: if self.media_title.is_empty() {
                    "Media"
                } else {
                    &self.media_title
                },
                level: None,
            },
            OsdKind::Privacy => extras::OsdKind::Privacy {
                device: self.osd_privacy_device,
                active: level > 0.0,
            },
            OsdKind::PowerProfile => {
                let (label, glyph) = match self.power_profile.as_str() {
                    "power-saver" => ("Power Saver", "leaf"),
                    "performance" => ("Performance", "flame"),
                    "balanced" => ("Balanced", "scale"),
                    other if !other.is_empty() => (other, "scale"),
                    _ => ("Balanced", "scale"),
                };
                extras::OsdKind::PowerProfile { label, glyph }
            }
            OsdKind::Wifi => {
                let enabled = level > 0.0;
                extras::OsdKind::Toggle {
                    glyph: if enabled { "wifi" } else { "wifi-off" },
                    label: if enabled { "Wi-Fi On" } else { "Wi-Fi Off" },
                    enabled,
                }
            }
            OsdKind::Bluetooth => {
                let enabled = level > 0.0;
                extras::OsdKind::Toggle {
                    glyph: if enabled {
                        "bluetooth"
                    } else {
                        "bluetooth-off"
                    },
                    label: if enabled {
                        "Bluetooth On"
                    } else {
                        "Bluetooth Off"
                    },
                    enabled,
                }
            }
            OsdKind::Caffeine => {
                let enabled = level > 0.0;
                extras::OsdKind::Toggle {
                    glyph: if enabled { "coffee" } else { "coffee-off" },
                    label: if enabled {
                        "Caffeine On"
                    } else {
                        "Caffeine Off"
                    },
                    enabled,
                }
            }
            OsdKind::NightLight => {
                let enabled = level > 0.0;
                extras::OsdKind::Toggle {
                    glyph: if enabled { "moon" } else { "sun" },
                    label: if enabled {
                        "Night Light On"
                    } else {
                        "Night Light Off"
                    },
                    enabled,
                }
            }
            OsdKind::Dnd => {
                let enabled = level > 0.0;
                extras::OsdKind::Toggle {
                    glyph: if enabled { "bell-off" } else { "bell" },
                    label: if enabled {
                        "Do Not Disturb On"
                    } else {
                        "Do Not Disturb Off"
                    },
                    enabled,
                }
            }
        };
        extras::OsdState {
            kind,
            vertical: self.settings.config.osd.orientation == "vertical",
            opacity: self.settings.config.osd.background_opacity,
        }
    }

    fn output_matches_monitor_list(&self, monitors: &[String], output_name: Option<&str>) -> bool {
        if monitors.is_empty() {
            return true;
        }
        let Some(name) = output_name.filter(|n| !n.is_empty()) else {
            return true;
        };
        let output = self
            .brightness_outputs
            .iter()
            .find(|out| out.connector == name);
        monitors
            .iter()
            .any(|sel| sel.eq_ignore_ascii_case(name) || output.is_some_and(|out| out.matches(sel)))
    }

    fn matches_connected_monitors(&self, monitors: &[String], output_name: Option<&str>) -> bool {
        self.output_matches_monitor_list(monitors, output_name)
            || !self
                .output_sizes
                .keys()
                .any(|name| self.output_matches_monitor_list(monitors, Some(name)))
    }

    pub(super) fn osd_enabled_for_output(
        &self,
        output_name: Option<&str>,
        is_primary: bool,
    ) -> bool {
        let cfg = &self.settings.config.osd;
        if cfg.follow_focused_output {
            return self
                .osd_output
                .as_deref()
                .filter(|name| self.output_sizes.contains_key(*name))
                .or_else(|| self.connected_focus())
                .map_or(is_primary, |name| output_name == Some(name));
        }
        self.matches_connected_monitors(&cfg.monitors, output_name)
    }

    fn toasts_enabled_for_output(&self, output_name: Option<&str>) -> bool {
        let cfg = &self.settings.config.notification;
        if cfg.follow_focused_output {
            return self.output_sizes.len() <= 1
                || self
                    .toast_outputs
                    .values()
                    .any(|name| output_name == Some(name));
        }
        self.matches_connected_monitors(&cfg.monitors, output_name)
    }

    fn render_toasts(
        &mut self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let toast_out = (self.output_sizes.len() > 1)
            .then_some(output_name)
            .flatten()
            .filter(|n| !n.is_empty());
        let bar_cfg = self.primary_bar_config_for_output(toast_out, monitor_w, monitor_h);
        let bar_pos = bar_cfg.position;
        let bar_h = if toast_out.is_none() {
            self.bar_height
        } else {
            kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32
        };
        let bar_margin = if toast_out.is_none() {
            self.bar_margin_edge
        } else {
            bar_cfg.margin_edge.max(0)
        };
        self.render_toasts_for(toast_out, &bar_pos, bar_h, bar_margin, surfaces);
    }

    pub(super) fn render_toasts_for(
        &mut self,
        output_name: Option<&str>,
        bar_pos: &str,
        bar_h: u32,
        bar_margin_edge: i32,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        use kaze_notification::notification::Urgency;

        let now = Instant::now();
        let now_ms = self.ui_started_at.elapsed().as_millis() as u64;
        let notif_cfg = self.settings.config.notification.clone();
        let max_visible = if notif_cfg.max_visible <= 0 {
            5
        } else {
            (notif_cfg.max_visible as usize).min(20)
        };
        let pos = notif_cfg.position.as_str();
        let bottom_edge = pos.starts_with("bottom");
        let anchor = match pos {
            "top_left" => Anchor::TOP | Anchor::LEFT,
            "top_center" => Anchor::TOP,
            "bottom_left" => Anchor::BOTTOM | Anchor::LEFT,
            "bottom_center" => Anchor::BOTTOM,
            "bottom_right" => Anchor::BOTTOM | Anchor::RIGHT,
            "center" => Anchor::empty(),
            _ => Anchor::TOP | Anchor::RIGHT,
        };
        let layer_role = if notif_cfg.layer == "overlay" {
            LayerRole::Overlay
        } else {
            LayerRole::Top
        };
        let bar_top_clear = if matches!(bar_pos, "top") {
            bar_h as i32 + bar_margin_edge
        } else {
            0
        };
        let bar_bottom_clear = if matches!(bar_pos, "bottom") {
            bar_h as i32 + bar_margin_edge
        } else {
            0
        };
        let mut edge_offset = if bottom_edge {
            bar_bottom_clear + notif_cfg.offset_y.max(8)
        } else {
            bar_top_clear + notif_cfg.offset_y.max(8)
        };
        let side_margin = notif_cfg.offset_x.max(8);
        let border_color =
            parity_bridge::resolve_color_spec_f(&notif_cfg.border_color, &self.style);
        let dnd = self.notifications.dnd;
        let targets_output = |id: u32| {
            !notif_cfg.follow_focused_output
                || self.output_sizes.len() <= 1
                || self.toast_outputs.get(&id).map(String::as_str) == output_name
        };
        let mut has_active_countdown = false;
        let filtered: Vec<_> = self
            .notifications
            .items
            .iter()
            .filter(|item| {
                targets_output(item.id)
                    && (self.is_toast_interaction_paused(item.id)
                        || self.toast_paused_remaining.contains_key(&item.id)
                        || item.expiry_time.is_none_or(|deadline| deadline > now))
                    && Self::toast_visible(item, dnd)
            })
            .cloned()
            .collect();
        let grouped: Vec<(Notification, u32, bool)> = if notif_cfg.group_by_app {
            let mut order: Vec<Notification> = Vec::new();
            let mut counts: Vec<u32> = Vec::new();
            let mut expanded_flags: Vec<bool> = Vec::new();
            let ordered_src: Vec<_> = if notif_cfg.newest_on_edge {
                filtered.into_iter().rev().collect()
            } else {
                filtered
            };
            let mut app_totals: HashMap<String, u32> = HashMap::new();
            for item in &ordered_src {
                let app_key = item.data.app_name.trim().to_ascii_lowercase();
                if !app_key.is_empty() {
                    *app_totals.entry(app_key).or_insert(0) += 1;
                }
            }
            let mut expanded_emitted: HashSet<String> = HashSet::new();
            for item in ordered_src {
                let app_key = item.data.app_name.trim();
                let app_lower = app_key.to_ascii_lowercase();
                if !app_lower.is_empty() && self.toast_expanded_groups.contains(&app_lower) {
                    let total = app_totals.get(&app_lower).copied().unwrap_or(1);
                    let is_head = expanded_emitted.insert(app_lower);
                    order.push(item);
                    counts.push(if is_head && total > 1 { total } else { 1 });
                    expanded_flags.push(is_head && total > 1);
                    continue;
                }
                if !app_key.is_empty() {
                    if let Some(pos) = order
                        .iter()
                        .position(|existing| existing.data.app_name.eq_ignore_ascii_case(app_key))
                    {
                        counts[pos] = counts[pos].saturating_add(1);
                        continue;
                    }
                }
                order.push(item);
                counts.push(1);
                expanded_flags.push(false);
            }
            order
                .into_iter()
                .zip(counts)
                .zip(expanded_flags)
                .map(|((item, count), exp)| (item, count, exp))
                .collect()
        } else if notif_cfg.newest_on_edge {
            filtered
                .into_iter()
                .rev()
                .map(|item| (item, 1, false))
                .collect()
        } else {
            filtered.into_iter().map(|item| (item, 1, false)).collect()
        };
        let active_items: Vec<_> = grouped.iter().take(max_visible).cloned().collect();
        let active_id_set: HashSet<u32> = active_items.iter().map(|(item, _, _)| item.id).collect();
        let paused_ids: HashSet<u32> = active_id_set
            .iter()
            .copied()
            .filter(|&id| self.is_toast_interaction_paused(id))
            .collect();
        for item in &mut self.notifications.items {
            if !targets_output(item.id) {
                continue;
            }
            if active_id_set.contains(&item.id) {
                if !paused_ids.contains(&item.id) {
                    if let Some(rem) = self.toast_paused_remaining.remove(&item.id) {
                        if let Some(old_deadline) = item.expiry_time {
                            let new_deadline = now + rem;
                            if let Some(old_received) = item.received_time {
                                let total = old_deadline.saturating_duration_since(old_received);
                                item.received_time = new_deadline.checked_sub(total).or(Some(now));
                            }
                            item.expiry_time = Some(new_deadline);
                        }
                    }
                }
            } else if item.expiry_time.is_some() && Self::toast_visible(item, dnd) {
                if let Some(deadline) = item.expiry_time {
                    let rem = *self
                        .toast_paused_remaining
                        .entry(item.id)
                        .or_insert_with(|| deadline.saturating_duration_since(now));
                    item.expiry_time = Some(now + rem);
                }
            }
        }
        for (index, (item, group_count, group_expanded)) in active_items.iter().enumerate() {
            let otp_action =
                kaze_notification::extract_otp_code(&item.data.summary, &item.data.body)
                    .map(|code| (format!("kaze-copy-otp:{code}"), format!("Copy {code}")));
            let mut actions: Vec<extras::ToastAction<'_>> = Vec::new();
            if let Some((ref key, ref label)) = otp_action {
                actions.push(extras::ToastAction { key, label });
            }
            if notif_cfg.show_actions {
                for [key, label] in item.data.actions.as_chunks::<2>().0 {
                    actions.push(extras::ToastAction { key, label });
                }
            }
            let timeout_fraction = if notif_cfg.show_progress_bar {
                if let Some(rem) = self.toast_paused_remaining.get(&item.id) {
                    item.expiry_time
                        .zip(item.received_time)
                        .and_then(|(deadline, received)| {
                            let total = deadline.saturating_duration_since(received).as_secs_f32();
                            (total > 0.0).then(|| (rem.as_secs_f32() / total).clamp(0.0, 1.0))
                        })
                } else {
                    item.expiry_time
                        .zip(item.received_time)
                        .and_then(|(deadline, received)| {
                            let total = deadline.saturating_duration_since(received).as_secs_f32();
                            if total > 0.0 {
                                has_active_countdown = true;
                                Some(
                                    (deadline.saturating_duration_since(now).as_secs_f32() / total)
                                        .clamp(0.0, 1.0),
                                )
                            } else {
                                None
                            }
                        })
                }
            } else {
                None
            };
            let app_icon_tex = item
                .data
                .image_data
                .as_ref()
                .and_then(|img| img.pack_rgba())
                .and_then(|rgba| {
                    kaze_render::core::Texture::new(rgba.width(), rgba.height(), rgba.into_raw())
                })
                .or_else(|| {
                    let p = item.data.icon.as_deref()?;
                    let resolved = if Path::new(p).is_file() {
                        p
                    } else {
                        self.icon_paths.get(p).map(String::as_str)?
                    };
                    if self.live_mode {
                        kaze_render::load_icon_texture_async(resolved, 48, 48)
                    } else {
                        kaze_render::load_icon_texture(resolved, 48, 48)
                    }
                });
            let is_hovered = self.hovered_toast_id == Some(item.id);
            let hovered_hit = self
                .toast_hover_hit
                .as_ref()
                .filter(|(nid, _)| *nid == item.id)
                .map(|(_, hit)| hit.as_str())
                .or_else(|| is_hovered.then_some("toast"));
            let pressed_hit = self
                .toast_drag
                .as_ref()
                .filter(|drag| drag.notif_id == item.id && !drag.dragging)
                .and_then(|drag| drag.initial_hit.as_deref());
            let app_trimmed = item.data.app_name.trim();
            let can_mute_app = !app_trimmed.is_empty()
                && !app_trimmed.eq_ignore_ascii_case("kaze-shell")
                && !app_trimmed.eq_ignore_ascii_case("kaze shell config");
            let reply_for_item = self
                .toast_reply_state
                .as_ref()
                .filter(|(nid, _, _)| *nid == item.id);
            let reply_active = reply_for_item.is_some();
            let reply_input = reply_for_item.map(|(_, ti, _)| ti);
            let reply_text = reply_input.map_or("", TextInput::value);
            let (width, height, mut scene, hits) =
                parity_bridge::render_toast_scene_parity_with_hits(
                    &self.settings.config,
                    &self.style,
                    &extras::ToastState {
                        app: if notif_cfg.show_app_name {
                            &item.data.app_name
                        } else {
                            ""
                        },
                        app_icon: app_icon_tex.as_ref(),
                        summary: &item.data.summary,
                        body: &item.data.body,
                        actions: &actions,
                        urgency: match item.data.urgency {
                            Urgency::Low => extras::ToastUrgency::Low,
                            Urgency::Normal => extras::ToastUrgency::Normal,
                            Urgency::Critical => extras::ToastUrgency::Critical,
                        },
                        timeout_fraction,
                        opacity: notif_cfg.background_opacity,
                        width: notif_cfg.width.max(200) as f32,
                        scale: notif_cfg.scale,
                        border: notif_cfg.border,
                        border_color: Some(border_color),
                        border_width: Some(notif_cfg.border_width),
                        reply_active,
                        reply_input,
                        reply_text,
                        reply_placeholder: "Reply...",
                        now_ms,
                        group_count: (*group_count > 1).then_some(*group_count),
                        expanded: self.toast_expanded_ids.contains(&item.id),
                        can_mute_app,
                        group_expanded: *group_expanded,
                        interaction: extras::Interaction {
                            hovered: hovered_hit,
                            pressed: pressed_hit,
                            ..extras::Interaction::default()
                        },
                    },
                );
            let base_id = if index == 0 {
                "kaze-toast".to_owned()
            } else {
                format!("kaze-toast-{index}")
            };
            let id = match output_name {
                Some(out) if !out.is_empty() => format!("{base_id}:{out}"),
                _ => base_id,
            };
            self.toast_hits.insert(id.clone(), (item.id, hits));
            if let Some(rect) = scene
                .paint_scene
                .iter()
                .flat_map(|paint| &paint.ops)
                .find_map(|op| match op {
                    kaze_render::PaintOp::Glyph { rect, payload, .. }
                        if payload.name == "close" =>
                    {
                        Some(rect)
                    }
                    _ => None,
                })
            {
                let pad = 4.0 * self.settings.config.accessibility.ui_scale;
                self.toast_dismiss.insert(
                    id.clone(),
                    (
                        item.id,
                        Rect {
                            x: rect.x - pad,
                            y: rect.y - pad,
                            width: rect.width + 2.0 * pad,
                            height: rect.height + 2.0 * pad,
                        },
                    ),
                );
            }
            let margins = if bottom_edge {
                (0, side_margin, edge_offset, side_margin)
            } else {
                (edge_offset, side_margin, 0, side_margin)
            };
            let spec = SurfaceSpec {
                id,
                namespace: "kaze-toast".to_owned(),
                role: layer_role,
                anchor,
                width,
                height,
                exclusive_zone: -1,
                margins,
                keyboard_mode: if reply_active {
                    KeyboardMode::OnDemand
                } else {
                    KeyboardMode::None
                },
                input_rect: None,
            };
            self.motion.animate_toast_for_output(
                item.id,
                output_name,
                edge_offset,
                &spec,
                &mut scene,
            );
            surfaces.push((spec, scene));
            edge_offset += height as i32 + 6;
        }
        if has_active_countdown {
            self.motion.sync_toast_countdown(true);
        }
    }

    pub(super) fn collect_exiting_toasts(&mut self) -> Vec<(SurfaceSpec, Scene)> {
        let active: HashSet<_> = self.toast_hits.values().map(|(id, _)| *id).collect();
        if let Some(drag) = self.toast_drag.as_ref().filter(|drag| {
            self.toast_hits
                .get(&drag.surface_id)
                .is_none_or(|(id, _)| *id != drag.notif_id)
        }) {
            let id = drag.notif_id;
            self.toast_drag = None;
            if self.hovered_toast_id == Some(id) {
                self.hovered_toast_id = None;
                self.toast_hover_hit = None;
            }
            if active.contains(&id) {
                self.resume_toast_expiry(id, Instant::now(), Duration::from_millis(800));
            }
        }
        let mut exiting = Vec::new();
        self.motion.collect_exiting_toasts(&active, &mut exiting);
        exiting
    }

    pub fn render_surface_specs(&mut self, width: u32, height: u32) -> Vec<(SurfaceSpec, Scene)> {
        self.render_surfaces(width, height, true, None)
    }

    pub(super) fn output_smart_auto_hide_keep(&self, output_name: Option<&str>) -> bool {
        let snapshot = self.build_bar_snapshot_for_output(output_name);
        let overview_open = self.native_overview
            || matches!(
                self.panel_manager.active(),
                Some(PanelId::Overview | PanelId::Switcher)
            );
        kaze_shell_bar::auto_hide::wants_pinned_visible(&snapshot, overview_open, output_name)
    }

    pub(super) fn wallpaper_span_for(
        &self,
        output_name: Option<&str>,
        fill_mode: WallpaperFillMode,
    ) -> Option<WallpaperSpanParams> {
        if fill_mode != WallpaperFillMode::Span || self.all_output_rects.len() <= 1 {
            return None;
        }
        let rects: Vec<OutputRect> = self.all_output_rects.iter().map(|(_, r)| *r).collect();
        let idx = output_name
            .and_then(|name| self.all_output_rects.iter().position(|(n, _)| n == name))
            .unwrap_or(0);
        compute_wallpaper_span_params(&rects, idx)
    }

    fn append_wallpaper_and_backdrop(
        &mut self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        include_wallpaper: bool,
        is_primary: bool,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let wp_cfg = self.settings.config.wallpaper.clone();
        let backdrop_cfg = self.settings.config.backdrop.clone();
        let fill_mode = match self.wallpaper_panel.fill_mode.as_str() {
            "fit" => WallpaperFillMode::Fit,
            "stretch" => WallpaperFillMode::Stretch,
            "center" => WallpaperFillMode::Center,
            "tile" | "repeat" => WallpaperFillMode::Tile,
            "span" => WallpaperFillMode::Span,
            _ => WallpaperFillMode::Fill,
        };
        let bg_color = resolve_fill_color(wp_cfg.fill_color.as_ref(), &self.style);
        let span = self.wallpaper_span_for(output_name, fill_mode);
        let wp_id = match output_name {
            Some(out) if !is_primary => format!("kaze-wallpaper:{out}"),
            _ => "kaze-wallpaper".to_owned(),
        };
        let output = output_name.unwrap_or_default();
        let resolved_wp = self
            .wallpaper_for_output(output_name)
            .filter(|_| wp_cfg.enabled)
            .map(str::to_owned);
        if include_wallpaper {
            let load = |path: Option<&str>| {
                wallpaper_scene_status(monitor_w, monitor_h, path, fill_mode, bg_color, span)
            };
            let mut pending = self.motion.wallpaper_resize_pending(
                output,
                resolved_wp.as_deref(),
                (monitor_w, monitor_h),
                |path| {
                    let (scene, loading) = load(Some(path));
                    (!loading).then_some(scene)
                },
            );
            let animated = self.motion.wallpaper_transition_scene(
                output,
                resolved_wp.as_deref(),
                monitor_w,
                monitor_h,
            );
            let wallpaper = if let Some(scene) = animated {
                scene
            } else if wp_cfg.enabled && !pending {
                let (scene, wp_pending) = load(resolved_wp.as_deref());
                pending = wp_pending;
                scene
            } else {
                Scene::new(monitor_w, monitor_h)
            };
            let has_existing = self.drawn_wallpaper_outputs.contains(output);
            if pending {
                self.wallpaper_pending = true;
            } else {
                self.drawn_wallpaper_outputs.insert(output.to_owned());
            }
            if !(pending && has_existing) {
                let final_wallpaper = if pending || wallpaper.transition.is_some() {
                    wallpaper
                } else {
                    self.motion.begin_wallpaper_transition(
                        output,
                        resolved_wp.as_deref(),
                        self.last_wallpaper_scenes.get(output),
                        &wallpaper,
                        &wp_cfg,
                    );
                    self.last_wallpaper_scenes
                        .insert(output.to_owned(), wallpaper.clone());
                    self.motion
                        .wallpaper_transition_scene(
                            output,
                            resolved_wp.as_deref(),
                            monitor_w,
                            monitor_h,
                        )
                        .unwrap_or(wallpaper)
                };
                surfaces.push((
                    SurfaceSpec {
                        id: wp_id,
                        namespace: "kaze-wallpaper".to_owned(),
                        role: LayerRole::Background,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: monitor_w,
                        height: monitor_h,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: None,
                    },
                    final_wallpaper,
                ));
            }
        }

        if BackdropSurfaceModel::is_active(&backdrop_cfg, true) {
            let tint = Color::rgba(
                (self.style.surface.r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.style.surface.g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.style.surface.b.clamp(0.0, 1.0) * 255.0).round() as u8,
                255,
            );
            let out_label = if is_primary {
                ""
            } else {
                output_name.unwrap_or("")
            };
            let model = BackdropSurfaceModel::from_config(
                out_label,
                (monitor_w, monitor_h),
                &backdrop_cfg,
                &wp_cfg,
                self.wallpaper_for_output(output_name).map(str::to_owned),
                tint,
                bg_color,
                span,
            );
            surfaces.push((
                SurfaceSpec {
                    id: model.surface_id(),
                    namespace: BACKDROP_NAMESPACE.to_owned(),
                    role: LayerRole::Background,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::None,
                    input_rect: Some((0, 0, 0, 0)),
                },
                model.scene(),
            ));
        }
    }

    pub(super) fn append_bars_for_output(
        &mut self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        is_primary: bool,
        only_bar: Option<usize>,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) -> LayerRole {
        let bars = self.matching_bars_for_output(output_name, monitor_w, monitor_h);
        let host_layer = if bars
            .iter()
            .any(|(_, bar_cfg)| resolve_bar_layer(&bar_cfg.layer, false) == "overlay")
        {
            LayerRole::Overlay
        } else {
            LayerRole::Top
        };
        if self.locked {
            self.bar_caches.clear();
            self.motion.retain_bar_groups(|_| false);
            return host_layer;
        }
        let out_key = output_name
            .filter(|n| !n.is_empty())
            .unwrap_or("__primary__")
            .to_owned();
        let smart_keep = self.output_smart_auto_hide_keep(output_name);
        for (bar_idx, bar_cfg) in bars {
            if only_bar.is_some_and(|index| index != bar_idx) {
                continue;
            }
            let cache_key = bar_cache_key(&out_key, bar_idx);
            let attached_panel_open = self.bar_held(&cache_key);
            let bar_position = bar_cfg.position.clone();

            let bar_layer = if resolve_bar_layer(&bar_cfg.layer, attached_panel_open) == "overlay" {
                LayerRole::Overlay
            } else {
                LayerRole::Top
            };
            let auto_hide = bar_cfg.auto_hide || bar_cfg.smart_auto_hide;
            let bar_smart_keep = bar_cfg.smart_auto_hide && smart_keep;
            let bar_panel_open = attached_panel_open;
            let now_ms = self.motion_elapsed_ms();
            if auto_hide {
                self.bar_auto_hide_by_output
                    .entry(cache_key.clone())
                    .or_insert_with(|| AutoHideController::new(bar_smart_keep || bar_panel_open));
            }
            let ctrl = self.bar_auto_hide_by_output.get(&cache_key);
            let target_visible = ctrl.map_or(!auto_hide || bar_smart_keep || bar_panel_open, |c| {
                c.is_visible_at(now_ms, auto_hide, bar_smart_keep, bar_panel_open)
            });
            let slide_progress = if !auto_hide {
                1.0
            } else {
                ctrl.map_or(if target_visible { 1.0 } else { 0.0 }, |c| c.slide_progress)
            };
            let slide_animating =
                auto_hide && ctrl.is_some_and(|c| c.is_slide_animating(target_visible));
            let bar_hidden =
                auto_hide && !target_visible && slide_progress <= 0.001 && !slide_animating;
            let vertical = matches!(bar_position.as_str(), "left" | "right");
            let thickness = kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32;
            let margin_edge = bar_cfg.margin_edge.max(0);
            let extent = if vertical { monitor_h } else { monitor_w };
            let margin_ends = bar_cfg
                .margin_ends
                .resolve(extent as i32)
                .clamp(0, (extent.saturating_sub(1) / 2) as i32);
            let full_w = monitor_w.saturating_sub(2 * margin_ends as u32).max(1);
            let full_h = monitor_h.saturating_sub(2 * margin_ends as u32).max(1);
            let slide_offset = if auto_hide && !bar_hidden {
                ((1.0 - slide_progress) * (thickness as f32 + margin_edge as f32)).round() as i32
            } else {
                0
            };
            let shadow_direction = match self.settings.config.shell.shadow.direction {
                kaze_config::config_types::ShadowDirection::Center => {
                    kaze_render::core::styles::ShadowDirection::Center
                }
                kaze_config::config_types::ShadowDirection::Down => {
                    kaze_render::core::styles::ShadowDirection::Down
                }
                kaze_config::config_types::ShadowDirection::Up => {
                    kaze_render::core::styles::ShadowDirection::Up
                }
                kaze_config::config_types::ShadowDirection::Left => {
                    kaze_render::core::styles::ShadowDirection::Left
                }
                kaze_config::config_types::ShadowDirection::Right => {
                    kaze_render::core::styles::ShadowDirection::Right
                }
                kaze_config::config_types::ShadowDirection::DownLeft => {
                    kaze_render::core::styles::ShadowDirection::DownLeft
                }
                kaze_config::config_types::ShadowDirection::DownRight => {
                    kaze_render::core::styles::ShadowDirection::DownRight
                }
                kaze_config::config_types::ShadowDirection::UpLeft => {
                    kaze_render::core::styles::ShadowDirection::UpLeft
                }
                kaze_config::config_types::ShadowDirection::UpRight => {
                    kaze_render::core::styles::ShadowDirection::UpRight
                }
            };
            let bar_shadow = kaze_render::core::styles::ShadowStyle {
                direction: shadow_direction,
                alpha: self.settings.config.shell.shadow.alpha,
            };
            let anchor = match bar_position.as_str() {
                "bottom" => Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                "left" => Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
                "right" => Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                _ => Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            };
            let (bar_w, bar_h, margins, exclusive_zone, input_rect, scene) = if bar_hidden {
                let (hw, hh) = if vertical { (3, full_h) } else { (full_w, 3) };
                self.bar_caches.remove(&cache_key);
                self.motion.retain_bar_groups(|key| key != cache_key);
                let ez = kaze_shell_bar::auto_hide::exclusive_zone(&bar_cfg, false, 0);
                (hw, hh, (0, 0, 0, 0), ez, None, Scene::new(hw, hh))
            } else {
                let chrome = kaze_shell_bar::parity_bar::compute_bar_surface_chrome(
                    &bar_cfg,
                    bar_shadow,
                    monitor_w,
                    monitor_h,
                    slide_offset,
                );
                let ez = kaze_shell_bar::auto_hide::exclusive_zone(
                    &bar_cfg,
                    true,
                    chrome.layer_edge_margin,
                );
                let hover_pos = self.bar_hover_by_output.get(&cache_key).copied();
                let scene = self.bar_cache_hit_and_render(
                    &cache_key,
                    output_name,
                    &bar_cfg,
                    chrome.surface_width,
                    chrome.surface_height,
                    hover_pos,
                    Some(chrome.outer_rect),
                    Some(bar_shadow),
                );
                if is_primary {
                    self.sync_rendered_bar_tooltip(&cache_key, hover_pos);
                }
                (
                    chrome.surface_width,
                    chrome.surface_height,
                    chrome.margins,
                    ez,
                    chrome.input_rect,
                    scene,
                )
            };
            let surface_id = match (is_primary, output_name, bar_idx) {
                (true, _, 0) => "kaze-bar".to_owned(),
                (true, Some(out), idx) if !out.is_empty() => format!("kaze-bar:{out}:{idx}"),
                (true, _, idx) => format!("kaze-bar::{idx}"),
                (false, Some(out), 0) => format!("kaze-bar:{out}"),
                (false, Some(out), idx) => format!("kaze-bar:{out}:{idx}"),
                (false, None, idx) => format!("kaze-bar::{idx}"),
            };
            surfaces.push((
                SurfaceSpec {
                    id: surface_id,
                    namespace: "kaze-bar".to_owned(),
                    role: bar_layer,
                    anchor,
                    width: bar_w,
                    height: bar_h,
                    exclusive_zone,
                    margins,
                    keyboard_mode: KeyboardMode::None,
                    input_rect,
                },
                scene,
            ));
        }
        host_layer
    }

    fn docked_bar_edge_insets_for_output(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        _is_primary: bool,
    ) -> ((u32, u32, u32, u32), Option<f32>) {
        let mut bar_top = 0_u32;
        let mut bar_right = 0_u32;
        let mut bar_bottom = 0_u32;
        let mut bar_left = 0_u32;
        let mut bar_opacity = None;
        let sc = &self.settings.config.shell.screen_corners;
        if sc.follow_bar_edge {
            let bar_cfg = self.primary_bar_config_for_output(output_name, monitor_w, monitor_h);
            let extent = if matches!(bar_cfg.position.as_str(), "left" | "right") {
                monitor_h as i32
            } else {
                monitor_w as i32
            };
            let (thickness, margin_edge, margin_ends) = (
                kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32,
                bar_cfg.margin_edge.max(0),
                bar_cfg.margin_ends.resolve(extent).max(0),
            );
            if bar_cfg.enabled
                && !bar_cfg.auto_hide
                && !bar_cfg.smart_auto_hide
                && margin_edge <= 0
                && margin_ends <= 0
            {
                match bar_cfg.position.as_str() {
                    "left" => bar_left = thickness,
                    "right" => bar_right = thickness,
                    "bottom" => bar_bottom = thickness,
                    _ => bar_top = thickness,
                }
                bar_opacity = Some(bar_cfg.background_opacity.clamp(0.0, 1.0));
            }
        }
        ((bar_top, bar_right, bar_bottom, bar_left), bar_opacity)
    }

    fn screen_frame_insets_for_output(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        is_primary: bool,
    ) -> (i32, i32, i32, i32) {
        let sc = &self.settings.config.shell.screen_corners;
        if self.locked || !sc.enabled || sc.frame_thickness <= 0 {
            return (0, 0, 0, 0);
        }
        let frame_t = sc.frame_thickness.clamp(0, 64) as u32;
        let ((bar_top, bar_right, bar_bottom, bar_left), _) =
            self.docked_bar_edge_insets_for_output(output_name, monitor_w, monitor_h, is_primary);
        (
            bar_top.max(frame_t) as i32,
            bar_right.max(frame_t) as i32,
            bar_bottom.max(frame_t) as i32,
            bar_left.max(frame_t) as i32,
        )
    }

    fn append_screen_corners_and_frame_for_output(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
        is_primary: bool,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let sc = &self.settings.config.shell.screen_corners;
        if self.locked || !sc.enabled || (sc.size <= 0 && sc.frame_thickness <= 0) {
            return;
        }
        let corner_size = if sc.size > 0 {
            sc.size.clamp(
                kaze_config::schema::ranges::SCREEN_CORNERS_SIZE
                    .min
                    .unwrap_or(1.0) as i32,
                kaze_config::schema::ranges::SCREEN_CORNERS_SIZE
                    .max
                    .unwrap_or(100.0) as i32,
            ) as u32
        } else {
            0
        };
        let frame_t = sc.frame_thickness.clamp(0, 64) as u32;
        let ((bar_top, bar_right, bar_bottom, bar_left), bar_opacity) =
            self.docked_bar_edge_insets_for_output(output_name, monitor_w, monitor_h, is_primary);
        let color = if sc.surface_color {
            let alpha = bar_opacity.map_or(255_u8, |op| (op.clamp(0.0, 1.0) * 255.0).round() as u8);
            Color::rgba(
                (self.style.surface.r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.style.surface.g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.style.surface.b.clamp(0.0, 1.0) * 255.0).round() as u8,
                alpha,
            )
        } else {
            Color::rgba(0, 0, 0, 255)
        };
        let top_inset = bar_top.max(frame_t);
        let right_inset = bar_right.max(frame_t);
        let bottom_inset = bar_bottom.max(frame_t);
        let left_inset = bar_left.max(frame_t);
        let mk_id = |base: &str| {
            if is_primary {
                base.to_owned()
            } else {
                format!("{base}:{}", output_name.unwrap_or_default())
            }
        };
        if frame_t > 0 {
            let horiz_w = monitor_w
                .saturating_sub(bar_left.saturating_add(bar_right))
                .max(1);
            let vert_h = monitor_h
                .saturating_sub(bar_top.saturating_add(bar_bottom))
                .max(1);
            if bar_top == 0 {
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-top"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Top,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: horiz_w,
                        height: frame_t,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, bar_left as i32),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    solid_frame_strip_scene(horiz_w, frame_t, color),
                ));
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-zone-top"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Bottom,
                        anchor: Anchor::TOP,
                        width: 1,
                        height: 1,
                        exclusive_zone: frame_t as i32,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    Scene::new(1, 1),
                ));
            }
            if bar_bottom == 0 {
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-bottom"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Top,
                        anchor: Anchor::BOTTOM | Anchor::LEFT,
                        width: horiz_w,
                        height: frame_t,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, bar_left as i32),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    solid_frame_strip_scene(horiz_w, frame_t, color),
                ));
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-zone-bottom"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Bottom,
                        anchor: Anchor::BOTTOM,
                        width: 1,
                        height: 1,
                        exclusive_zone: frame_t as i32,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    Scene::new(1, 1),
                ));
            }
            if bar_left == 0 {
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-left"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Top,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: frame_t,
                        height: vert_h,
                        exclusive_zone: -1,
                        margins: (bar_top as i32, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    solid_frame_strip_scene(frame_t, vert_h, color),
                ));
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-zone-left"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Bottom,
                        anchor: Anchor::LEFT,
                        width: 1,
                        height: 1,
                        exclusive_zone: frame_t as i32,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    Scene::new(1, 1),
                ));
            }
            if bar_right == 0 {
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-right"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Top,
                        anchor: Anchor::TOP | Anchor::RIGHT,
                        width: frame_t,
                        height: vert_h,
                        exclusive_zone: -1,
                        margins: (bar_top as i32, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    solid_frame_strip_scene(frame_t, vert_h, color),
                ));
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id("kaze-screen-frame-zone-right"),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Bottom,
                        anchor: Anchor::RIGHT,
                        width: 1,
                        height: 1,
                        exclusive_zone: frame_t as i32,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    Scene::new(1, 1),
                ));
            }
        }
        if corner_size > 0 {
            for (id, edge, anchor, margins) in [
                (
                    "kaze-screen-corner-tl",
                    HotCornerEdge::TopLeft,
                    Anchor::TOP | Anchor::LEFT,
                    (top_inset as i32, 0, 0, left_inset as i32),
                ),
                (
                    "kaze-screen-corner-tr",
                    HotCornerEdge::TopRight,
                    Anchor::TOP | Anchor::RIGHT,
                    (top_inset as i32, right_inset as i32, 0, 0),
                ),
                (
                    "kaze-screen-corner-bl",
                    HotCornerEdge::BottomLeft,
                    Anchor::BOTTOM | Anchor::LEFT,
                    (0, 0, bottom_inset as i32, left_inset as i32),
                ),
                (
                    "kaze-screen-corner-br",
                    HotCornerEdge::BottomRight,
                    Anchor::BOTTOM | Anchor::RIGHT,
                    (0, right_inset as i32, bottom_inset as i32, 0),
                ),
            ] {
                surfaces.push((
                    SurfaceSpec {
                        id: mk_id(id),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::Top,
                        anchor,
                        width: corner_size,
                        height: corner_size,
                        exclusive_zone: -1,
                        margins,
                        keyboard_mode: KeyboardMode::None,
                        input_rect: Some((0, 0, 0, 0)),
                    },
                    concave_corner_scene(edge, corner_size, color),
                ));
            }
        }
    }

    fn append_hot_corners_for_output(
        &self,
        output_name: Option<&str>,
        host_layer: LayerRole,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        if self.locked || !self.settings.config.hot_corners.enabled {
            return;
        }
        for (base_id, edge, anchor) in [
            (
                "kaze-hot-corner-tl",
                HotCornerEdge::TopLeft,
                Anchor::TOP | Anchor::LEFT,
            ),
            (
                "kaze-hot-corner-tr",
                HotCornerEdge::TopRight,
                Anchor::TOP | Anchor::RIGHT,
            ),
            (
                "kaze-hot-corner-bl",
                HotCornerEdge::BottomLeft,
                Anchor::BOTTOM | Anchor::LEFT,
            ),
            (
                "kaze-hot-corner-br",
                HotCornerEdge::BottomRight,
                Anchor::BOTTOM | Anchor::RIGHT,
            ),
        ] {
            let action = self.hot_corner_config(edge).action.trim();
            if !action.is_empty() && !action.eq_ignore_ascii_case("none") {
                let id = match output_name {
                    Some(out) if !out.is_empty() => format!("{base_id}:{out}"),
                    _ => base_id.to_owned(),
                };
                surfaces.push((
                    SurfaceSpec {
                        id,
                        namespace: "kaze-hot-corner".to_owned(),
                        role: host_layer,
                        anchor,
                        width: 2,
                        height: 2,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                        input_rect: None,
                    },
                    Scene::new(2, 2),
                ));
            }
        }
    }

    fn resolve_dock_output_state(
        &self,
        output_name: Option<&str>,
    ) -> Option<(
        kaze_config::config_types::DockConfig,
        String,
        bool,
        bool,
        f32,
    )> {
        if self.locked {
            return None;
        }
        let mut base_dock = self.settings.config.dock.clone();
        if !self.live_mode && base_dock.monitor_overrides.is_empty() {
            base_dock.enabled = self.dock_visible;
        }
        let dock_cfg = match output_name.filter(|n| !n.is_empty()) {
            Some(out) => {
                ConfigService::resolve_dock_for_output(&base_dock, &Self::output_identity(out))
            }
            None => base_dock,
        };
        if !dock_cfg.enabled
            || (dock_cfg.active_monitor_only
                && output_name.is_some_and(|out| {
                    self.focused_output
                        .as_deref()
                        .is_some_and(|focused| focused != out)
                }))
        {
            return None;
        }
        let out_key = output_name
            .filter(|n| !n.is_empty())
            .unwrap_or("__primary__")
            .to_owned();
        let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
        let dock_smart_keep =
            dock_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(output_name);
        let popup_open = self.dock_has_open_popup(&out_key);
        let now_ms = self.motion_elapsed_ms();
        let dock_ctrl = self.dock_auto_hide_by_output.get(&out_key);
        let dock_target_visible = dock_ctrl
            .map_or(!dock_auto || dock_smart_keep || popup_open, |c| {
                c.is_visible_at(now_ms, dock_auto, dock_smart_keep, popup_open)
            });
        let dock_progress = if !dock_auto {
            1.0
        } else {
            dock_ctrl.map_or(if dock_target_visible { 1.0 } else { 0.0 }, |c| {
                c.slide_progress
            })
        };
        let dock_animating =
            dock_auto && dock_ctrl.is_some_and(|c| c.is_slide_animating(dock_target_visible));
        let dock_hidden =
            dock_auto && !dock_target_visible && dock_progress <= 0.001 && !dock_animating;
        Some((dock_cfg, out_key, dock_auto, dock_hidden, dock_progress))
    }

    fn sync_secondary_bar_tooltip(&mut self, primary_out: Option<&str>) {
        if self.tooltip_from_dock
            || self.locked
            || self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
        {
            return;
        }
        let Some((key, index)) = self.tooltip_hover_bar.clone() else {
            return;
        };
        let Some(out) = self
            .tooltip_output
            .clone()
            .filter(|out| Some(out.as_str()) != primary_out)
        else {
            return;
        };
        let Some(&(width, height)) = self.output_sizes.get(&out) else {
            return;
        };
        self.append_bars_for_output(
            Some(&out),
            width.max(640),
            height.max(480),
            false,
            Some(index),
            &mut Vec::new(),
        );
        self.sync_rendered_bar_tooltip(&key, self.bar_hover_by_output.get(&key).copied());
    }

    fn sync_secondary_dock_tooltip(&mut self, primary_out: Option<&str>) {
        if !self.tooltip_from_dock
            || self.locked
            || (self.tooltip_candidate.is_none() && self.tooltip_shown.is_none())
            || self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
        {
            return;
        }
        let tip_out = Self::dock_motion_output(self.tooltip_output.as_deref(), &self.output_sizes)
            .map(str::to_owned);
        if tip_out.as_deref() == primary_out {
            return;
        }
        let Some(out_name) = tip_out.as_deref().filter(|n| !n.is_empty()) else {
            return;
        };
        if let Some((_, out_key, _, false, _)) = self.resolve_dock_output_state(Some(out_name)) {
            let dock = self.build_dock_for_output(Some(&out_key));
            self.sync_rendered_dock_tooltip(Some(out_name), &dock);
        }
    }

    fn append_dock_for_output(
        &mut self,
        output_name: Option<&str>,
        is_primary: bool,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let Some((dock_cfg, out_key, dock_auto, dock_hidden, dock_progress)) =
            self.resolve_dock_output_state(output_name)
        else {
            if is_primary {
                self.dock_blur_rect = None;
            }
            return;
        };
        let dock_layer = if dock_cfg.layer == "overlay" {
            LayerRole::Overlay
        } else {
            LayerRole::Top
        };
        let margin = dock_cfg.margin_edge.max(6);
        let mut dock = self.build_dock_for_output(Some(&out_key));
        if is_primary && !dock_hidden {
            self.sync_rendered_dock_tooltip(output_name, &dock);
        }
        let full_w = dock.size.0.max(36);
        let full_h = dock.size.1.max(36);
        let dock_cross = match dock_cfg.position {
            kaze_config::config_types::DockEdge::Left
            | kaze_config::config_types::DockEdge::Right => full_w,
            _ => full_h,
        };
        let dock_slide_offset = if dock_auto && !dock_hidden {
            ((1.0 - dock_progress) * (dock_cross as f32 + margin as f32)).round() as i32
        } else {
            0
        };
        let dock_edge_margin = margin - dock_slide_offset;
        let (anchor, w, h, margins, zone) = match dock_cfg.position {
            kaze_config::config_types::DockEdge::Top => (
                Anchor::TOP,
                full_w,
                if dock_hidden { 2 } else { full_h },
                if dock_hidden {
                    (0, 0, 0, 0)
                } else {
                    (dock_edge_margin, 0, 0, 0)
                },
                if dock_cfg.reserve_space && !dock_auto {
                    full_h as i32 + margin
                } else {
                    0
                },
            ),
            kaze_config::config_types::DockEdge::Left => (
                Anchor::LEFT,
                if dock_hidden { 2 } else { full_w },
                full_h,
                if dock_hidden {
                    (0, 0, 0, 0)
                } else {
                    (0, 0, 0, dock_edge_margin)
                },
                if dock_cfg.reserve_space && !dock_auto {
                    full_w as i32 + margin
                } else {
                    0
                },
            ),
            kaze_config::config_types::DockEdge::Right => (
                Anchor::RIGHT,
                if dock_hidden { 2 } else { full_w },
                full_h,
                if dock_hidden {
                    (0, 0, 0, 0)
                } else {
                    (0, dock_edge_margin, 0, 0)
                },
                if dock_cfg.reserve_space && !dock_auto {
                    full_w as i32 + margin
                } else {
                    0
                },
            ),
            kaze_config::config_types::DockEdge::Bottom => (
                Anchor::BOTTOM,
                full_w,
                if dock_hidden { 2 } else { full_h },
                if dock_hidden {
                    (0, 0, 0, 0)
                } else {
                    (0, 0, dock_edge_margin, 0)
                },
                if dock_cfg.reserve_space && !dock_auto {
                    full_h as i32 + margin
                } else {
                    0
                },
            ),
        };
        if is_primary {
            self.dock_blur_rect =
                (!dock_hidden).then_some((0, 0, w as i32, h as i32, dock_cfg.radius.max(0) as f32));
        }
        let scene = if dock_hidden {
            Scene::new(w, h)
        } else {
            dock.scene(&self.style)
        };
        let id = if is_primary {
            "kaze-dock".to_owned()
        } else {
            format!("kaze-dock:{}", output_name.unwrap_or_default())
        };
        surfaces.push((
            SurfaceSpec {
                id,
                namespace: "kaze-dock".to_owned(),
                role: dock_layer,
                anchor,
                width: w,
                height: h,
                exclusive_zone: zone,
                margins,
                keyboard_mode: KeyboardMode::None,
                input_rect: None,
            },
            scene,
        ));
    }

    fn append_osd_for_output(
        &mut self,
        output_name: Option<&str>,
        is_primary: bool,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let osd_active = !self.locked && self.osd.is_active_at(Instant::now());
        if self.should_absorb_osd(output_name) {
            if is_primary {
                self.motion.sync_osd(false, self.osd.value);
            }
            return;
        }
        let owner_changed = !osd_active
            && self
                .osd_output
                .as_deref()
                .is_some_and(|owner| Some(owner) != output_name);
        if owner_changed || !self.osd_enabled_for_output(output_name, is_primary) {
            if is_primary {
                self.motion.retire_osd_surface(osd_active);
            }
            return;
        }
        let (osd_visible, smooth_level) = if is_primary {
            self.motion.sync_osd(osd_active, self.osd.value)
        } else {
            (osd_active, self.osd.value)
        };
        let osd_id = match output_name {
            Some(out) if !is_primary && !out.is_empty() => format!("kaze-osd:{out}"),
            _ => "kaze-osd".to_owned(),
        };
        if osd_active {
            let (width, height, mut osd_scene) = parity_bridge::render_osd_scene_parity(
                &self.settings.config,
                &self.style,
                &self.osd_parity_state(smooth_level),
            );
            let osd_cfg = &self.settings.config.osd;
            let pos = if osd_cfg.orientation == "vertical" {
                osd_cfg.position_vertical.as_str()
            } else {
                osd_cfg.position.as_str()
            };
            let ox = osd_cfg.offset_x.max(0);
            let oy = osd_cfg.offset_y.max(0);
            let (osd_anchor, osd_margins) = match pos {
                "top_left" => (Anchor::TOP | Anchor::LEFT, (oy, 0, 0, ox)),
                "top_right" => (Anchor::TOP | Anchor::RIGHT, (oy, ox, 0, 0)),
                "top_center" => (Anchor::TOP, (oy, 0, 0, 0)),
                "bottom_left" => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, oy, ox)),
                "bottom_right" => (Anchor::BOTTOM | Anchor::RIGHT, (0, ox, oy, 0)),
                "bottom_center" => (Anchor::BOTTOM, (0, 0, oy, 0)),
                "center_left" => (Anchor::LEFT, (0, 0, 0, ox)),
                "center_right" => (Anchor::RIGHT, (0, ox, 0, 0)),
                "center" => (Anchor::empty(), (0, 0, 0, 0)),
                _ => (Anchor::TOP, (oy, 0, 0, 0)),
            };
            let mut osd_spec = SurfaceSpec {
                id: osd_id,
                namespace: "kaze-osd".to_owned(),
                role: LayerRole::OverlayPassthrough,
                anchor: osd_anchor,
                width,
                height,
                exclusive_zone: 0,
                margins: osd_margins,
                keyboard_mode: KeyboardMode::None,
                input_rect: None,
            };
            if is_primary {
                self.motion
                    .apply_osd_transition(true, &mut osd_spec, &mut osd_scene);
            }
            surfaces.push((osd_spec, osd_scene));
        } else if is_primary && osd_visible {
            if let Some((osd_spec, osd_scene)) = self.motion.exiting_osd_surface() {
                surfaces.push((osd_spec, osd_scene));
            }
        }
    }

    pub(super) fn render_surfaces(
        &mut self,
        width: u32,
        height: u32,
        include_wallpaper: bool,
        target_output: Option<&str>,
    ) -> Vec<(SurfaceSpec, Scene)> {
        let monitor_w = width.max(640);
        let monitor_h = height.max(480);
        let mut surfaces = Vec::new();
        let active = (!self.locked)
            .then(|| self.panel_manager.active().cloned())
            .flatten();
        if self.rendered_panel != active {
            self.rendered_calendar_links.clear();
            self.cc_sidebar_rect = None;
            self.cc_notification_scroll_max = None;
            self.cc_network_scroll = None;
            self.cc_weather_scroll = None;
            self.panel_hover = None;
            self.panel_scroll_hover = None;
            self.panel_slider = None;
            self.active_scrollbar = None;
            self.session_keyboard_selected = false;
            self.wallpaper_keyboard_selected = false;
        }
        self.toast_dismiss.clear();
        self.toast_hits.clear();
        self.motion.sync_toast_countdown(false);
        self.motion.notify_locked(self.locked);
        let primary_out = target_output
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(|| self.focused_output.clone())
            .or_else(|| self.output_sizes.keys().next().cloned());
        if !self.settings.config.osd.follow_focused_output {
            self.osd_output = None;
        } else if self.osd.visible(Instant::now())
            && self
                .osd_output
                .as_ref()
                .is_none_or(|name| !self.output_sizes.contains_key(name))
        {
            self.osd_output = self
                .connected_focus()
                .or(primary_out.as_deref())
                .map(str::to_owned);
        }
        self.sync_toast_outputs(primary_out.as_deref());
        self.append_wallpaper_and_backdrop(
            primary_out.as_deref(),
            monitor_w,
            monitor_h,
            include_wallpaper,
            true,
            &mut surfaces,
        );
        if self.overview_capture_enabled() {
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-overview-capture".into(),
                    namespace: "kaze-overview-capture".into(),
                    role: LayerRole::OverlayPassthrough,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: 1,
                    height: 1,
                    margins: (0, 0, 0, 0),
                    exclusive_zone: -1,
                    keyboard_mode: KeyboardMode::Exclusive,
                    input_rect: None,
                },
                Scene::new(1, 1),
            ));
        }
        self.primary_bar_output.clone_from(&primary_out);
        let origin = self.popup_origin_bar(self.panel_bar.as_ref(), monitor_w, monitor_h);
        if self
            .panel_manager
            .active()
            .is_some_and(|id| self.panel_attaches_to_bar(id))
        {
            self.panel_bar = origin.as_ref().map(|(idx, _)| {
                (
                    primary_out.as_deref().unwrap_or("__primary__").to_owned(),
                    *idx,
                )
            });
        }
        let primary_bar =
            origin
                .map(|(_, cfg)| cfg)
                .unwrap_or_else(|| kaze_config::config_types::BarConfig {
                    enabled: false,
                    ..Default::default()
                });
        let host_bar_layer = self.append_bars_for_output(
            primary_out.as_deref(),
            monitor_w,
            monitor_h,
            true,
            None,
            &mut surfaces,
        );

        if !self.locked
            && (self.settings.config.desktop_widgets.enabled || self.desktop_widgets.is_editing())
            && !self.desktop_widgets.cards().is_empty()
        {
            let snapshot = DesktopSnapshot {
                clock: self.clock_text.clone(),
                date: format_local_time("%a, %b %d"),
                cpu_percent: self.cpu_percent,
                ram_percent: self.ram_percent,
                media_title: self.media_title.clone(),
                media_artist: self.media_artist.clone(),
                weather_temp: String::new(),
                weather_desc: String::new(),
            };
            let draw =
                self.desktop_widgets
                    .paint_styled(&snapshot, &self.style, monitor_w, monitor_h);
            let scene = ui_draw_list_to_scene(&draw, monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-desktop-widgets".to_owned(),
                    namespace: "kaze-desktop-widgets".to_owned(),
                    role: LayerRole::Bottom,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: if self.desktop_widgets.is_editing() {
                        KeyboardMode::OnDemand
                    } else {
                        KeyboardMode::None
                    },
                    input_rect: None,
                },
                scene,
            ));
        }

        self.append_screen_corners_and_frame_for_output(
            primary_out.as_deref(),
            monitor_w,
            monitor_h,
            true,
            &mut surfaces,
        );

        self.append_hot_corners_for_output(None, host_bar_layer, &mut surfaces);
        self.append_dock_for_output(primary_out.as_deref(), true, &mut surfaces);

        let panel_anchor_x = self.panel_manager.context().anchor_x;
        let panel_anchor_y = self.panel_manager.context().anchor_y;
        let bar_edge = primary_bar.position.as_str();
        let panel_palette = Palette::from_theme_style(&self.style);
        let outline = panel_palette.color(kaze_ui::ColorRole::OutlineVariant);
        let accent = panel_palette.color(kaze_ui::ColorRole::Primary);
        let panel_radius = 16.0
            * self
                .settings
                .config
                .shell
                .corner_radius_scale
                .clamp(0.0, 2.0);
        self.motion.set_panel_bar_theme(
            bar_edge,
            panel_radius,
            kaze_render::core::styles::ColorF::rgba(outline.r, outline.g, outline.b, outline.a),
            kaze_render::core::styles::ColorF::rgba(accent.r, accent.g, accent.b, accent.a),
        );
        let next_center = self.estimate_panel_target_center(active.as_ref(), monitor_w, monitor_h);
        self.motion.set_panel_target_center(next_center);
        self.motion.notify_panel_change(
            active.as_ref(),
            self.last_panel_spec.clone(),
            self.last_panel_scene.as_ref(),
        );
        self.motion
            .set_panel_anchor_xy(panel_anchor_x, panel_anchor_y);
        let fallback_shield_kb = if is_hyprland_compositor() {
            KeyboardMode::Exclusive
        } else {
            KeyboardMode::OnDemand
        };
        if self.locked {
            self.rendered_panel = None;
            self.last_panel_hits.clear();
            self.last_panel_spec = None;
            self.last_panel_scene = None;
            self.panel_blur_rect = None;
            let scene = self.render_lock_scene_for(monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-lockscreen".to_owned(),
                    namespace: "kaze-lockscreen".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::Exclusive,
                    input_rect: None,
                },
                scene,
            ));
        } else if let Some(active) = active {
            let is_settings_toplevel =
                matches!(&active, PanelId::Custom(name) if name == "settings");
            let is_instant_overlay = crate::motion::is_instant_overlay_panel(&active);
            let panel_uses_grab = self.use_focus_grab && panel_uses_focus_grab(&active);
            let cached_opening = if !is_settings_toplevel
                && !is_instant_overlay
                && self.rendered_panel.as_ref() == Some(&active)
            {
                if self.last_panel_monitor != (monitor_w, monitor_h) {
                    if self.panel_scroll_hover.take().is_some() {
                        self.panel_hover = None;
                    }
                    self.motion.invalidate_panel_cache();
                }
                self.motion.opening_panel_surface(&active)
            } else {
                None
            };
            if let Some((mut opening_spec, opening_scene)) = cached_opening {
                opening_spec.keyboard_mode = resolve_panel_keyboard_mode(
                    &active,
                    self.use_focus_grab,
                    self.panel_keyboard_relaxed,
                );
                if !panel_uses_grab {
                    let shield_kb = if opening_spec.keyboard_mode == KeyboardMode::Exclusive {
                        KeyboardMode::None
                    } else {
                        fallback_shield_kb
                    };
                    surfaces.push((
                        SurfaceSpec {
                            id: "kaze-panel-shield".to_owned(),
                            namespace: "kaze-panel-shield".to_owned(),
                            role: LayerRole::Overlay,
                            anchor: Anchor::TOP | Anchor::LEFT,
                            width: monitor_w,
                            height: monitor_h,
                            exclusive_zone: -1,
                            margins: (0, 0, 0, 0),
                            keyboard_mode: shield_kb,
                            input_rect: None,
                        },
                        Scene::new(monitor_w, monitor_h),
                    ));
                }
                self.motion.record_panel_pose(&opening_scene);
                surfaces.push((opening_spec, opening_scene));
            } else {
                if is_settings_toplevel {
                    let size = self.settings_window_size.unwrap_or_else(|| {
                        parity_session::settings_window_size(monitor_w, monitor_h)
                    });
                    self.reveal_settings_focus_after_resize(size);
                }
                self.rendered_panel = None;
                self.last_panel_hits.clear();
                let panel =
                    if let Some(panel) = self.render_parity_panel(&active, monitor_w, monitor_h) {
                        self.rendered_panel = Some(active.clone());
                        panel
                    } else {
                        self.render_fallback_panel(&active, monitor_w)
                    };
                self.last_panel_hits = panel.hits;
                if self.rendered_panel.as_ref() == Some(&PanelId::ControlCenter) {
                    self.cc_tab_hits_stale = false;
                }
                if self.rendered_panel.as_ref() == Some(&PanelId::Switcher)
                    && !self.last_panel_hits.is_empty()
                {
                    self.switcher_hits_stale = false;
                }
                if let Some(pointer) = self.panel_scroll_hover {
                    let hovered = self.panel_hit(pointer.position).map(|hit| hit.id.as_str());
                    if hovered != self.panel_hover.as_deref() {
                        self.panel_hover = hovered.map(str::to_owned);
                    }
                    if !self.motion.has_panel_animations() {
                        self.panel_scroll_hover = None;
                    }
                }
                let panel_cfg = &self.settings.config.shell.panel;
                let attached = primary_bar.enabled && self.panel_attaches_to_bar(&active);
                let (panel_anchor, panel_margins) = if !is_settings_toplevel {
                    let has_bar_anchor = self.panel_manager.context().anchor_x.is_some()
                        || self.panel_manager.context().anchor_y.is_some();
                    let is_dropdown = attached;
                    let (screen_pos, open_near_click) = match &active {
                        PanelId::Launcher => (
                            panel_cfg.launcher_position.as_str(),
                            panel_cfg.open_near_click_launcher
                                || (self.dmenu_active && has_bar_anchor),
                        ),
                        PanelId::Clipboard => (
                            panel_cfg.clipboard_position.as_str(),
                            panel_cfg.open_near_click_clipboard,
                        ),
                        PanelId::ControlCenter | PanelId::Notifications => (
                            panel_cfg.control_center_position.as_str(),
                            panel_cfg.open_near_click_control_center,
                        ),
                        PanelId::Custom(name) if name == "wallpaper" => (
                            panel_cfg.wallpaper_position.as_str(),
                            panel_cfg.open_near_click_wallpaper,
                        ),
                        PanelId::Custom(name) if name == "session" => (
                            panel_cfg.session_position.as_str(),
                            panel_cfg.open_near_click_session,
                        ),
                        PanelId::Custom(name) if name == "polkit" => {
                            (panel_cfg.polkit_position.as_str(), false)
                        }
                        _ => ("auto", has_bar_anchor),
                    };
                    let bar_pos = primary_bar.position.as_str();
                    let strip = if !primary_bar.enabled {
                        0
                    } else {
                        kaze_shell_bar::auto_hide::edge_distance(&primary_bar)
                            + if attached {
                                -primary_bar.panel_overlap
                            } else {
                                panel_cfg.floating_offset
                            }
                    };
                    let screen_pos = if self.dmenu_active && has_bar_anchor {
                        "auto"
                    } else {
                        screen_pos
                    };
                    let anchor_x = self.panel_manager.context().anchor_x;
                    let anchor_y = self.panel_manager.context().anchor_y;
                    if is_dropdown
                        || !matches!(active, PanelId::Switcher | PanelId::Overview)
                            && !matches!(
                                &active,
                                PanelId::Custom(name)
                                    if matches!(
                                        name.as_str(),
                                        "annotate" | "plugin-layer" | "eyedropper" | "region-capture"
                                    )
                            )
                    {
                        let frame_insets = self.screen_frame_insets_for_output(
                            primary_out.as_deref(),
                            monitor_w,
                            monitor_h,
                            true,
                        );
                        parity_bridge::resolve_panel_anchor_and_margins(
                            (panel.width, panel.height),
                            panel.input_rect,
                            panel.anchor,
                            panel.margins,
                            (monitor_w, monitor_h),
                            bar_pos,
                            strip,
                            frame_insets,
                            (anchor_x, anchor_y),
                            screen_pos,
                            open_near_click,
                            is_dropdown,
                        )
                    } else {
                        (panel.anchor, panel.margins)
                    }
                } else {
                    (panel.anchor, panel.margins)
                };
                let mut panel_spec = SurfaceSpec {
                    id: "kaze-panel".to_owned(),
                    namespace: if is_settings_toplevel {
                        "kaze-settings".to_owned()
                    } else {
                        match &active {
                            PanelId::Custom(name) if name == "polkit" => "kaze-polkit".to_owned(),
                            PanelId::Notifications => "kaze-notify".to_owned(),
                            PanelId::Clipboard => "kaze-clipboard".to_owned(),
                            _ => "kaze-panel".to_owned(),
                        }
                    },
                    role: if is_settings_toplevel {
                        LayerRole::Toplevel
                    } else if is_instant_overlay
                        || matches!(active, PanelId::Overview | PanelId::Switcher)
                        || matches!(&active, PanelId::Custom(name) if name == "polkit")
                    {
                        LayerRole::Overlay
                    } else if attached {
                        configured_layer(if primary_bar.layer == "auto" {
                            "overlay"
                        } else {
                            &primary_bar.layer
                        })
                    } else if matches!(
                        active,
                        PanelId::Launcher
                            | PanelId::Clipboard
                            | PanelId::ControlCenter
                            | PanelId::Notifications
                    ) || matches!(&active, PanelId::Custom(name) if matches!(name.as_str(), "wallpaper" | "session"))
                    {
                        configured_layer(&panel_cfg.floating_layer)
                    } else {
                        LayerRole::Overlay
                    },
                    anchor: panel_anchor,
                    width: panel.width,
                    height: panel.height,
                    exclusive_zone: -1,
                    margins: panel_margins,
                    keyboard_mode: resolve_panel_keyboard_mode(
                        &active,
                        self.use_focus_grab,
                        self.panel_keyboard_relaxed,
                    ),
                    input_rect: panel.input_rect,
                };
                self.panel_blur_rect = if is_settings_toplevel {
                    self.settings
                        .config
                        .shell
                        .settings_window_translucent
                        .then_some((0, 0, panel.width as i32, panel.height as i32, 12.0))
                } else {
                    panel
                        .input_rect
                        .map(|(bx, by, bw, bh)| (bx, by, bw, bh, self.style.radius))
                };
                let mut panel_scene = panel.scene;
                if !is_settings_toplevel {
                    if is_instant_overlay {
                        self.last_panel_spec = None;
                        self.last_panel_scene = None;
                    } else {
                        self.last_panel_spec = Some(panel_spec.clone());
                        self.last_panel_scene = Some(panel_scene.clone());
                        self.motion.apply_panel_transition(
                            &active,
                            &mut panel_spec,
                            &mut panel_scene,
                        );
                    }
                    if !panel_uses_grab && !is_instant_overlay {
                        let shield_kb = if panel_spec.keyboard_mode == KeyboardMode::Exclusive {
                            KeyboardMode::None
                        } else {
                            fallback_shield_kb
                        };
                        surfaces.push((
                            SurfaceSpec {
                                id: "kaze-panel-shield".to_owned(),
                                namespace: "kaze-panel-shield".to_owned(),
                                role: LayerRole::Overlay,
                                anchor: Anchor::TOP | Anchor::LEFT,
                                width: monitor_w,
                                height: monitor_h,
                                exclusive_zone: -1,
                                margins: (0, 0, 0, 0),
                                keyboard_mode: shield_kb,
                                input_rect: None,
                            },
                            Scene::new(monitor_w, monitor_h),
                        ));
                    }
                } else {
                    self.last_panel_spec = None;
                    self.last_panel_scene = None;
                }
                self.motion.record_panel_pose(&panel_scene);
                surfaces.push((panel_spec, panel_scene));
            }
            if let Some((handoff_spec, handoff_scene)) = self.motion.handoff_closing_panel_surface()
            {
                surfaces.push((handoff_spec, handoff_scene));
            }
        } else {
            self.rendered_panel = None;
            self.last_panel_hits.clear();
            self.panel_blur_rect = None;
            if let Some((closing_spec, closing_scene)) = self.motion.closing_panel_surface() {
                surfaces.push((closing_spec, closing_scene));
            } else {
                self.last_panel_spec = None;
                self.last_panel_scene = None;
            }
        }

        let tray_origin = self.popup_origin_bar(self.tray_bar.as_ref(), monitor_w, monitor_h);
        let tray_sync_edge = if self.active_tray_menu.as_ref().is_some_and(|m| m.from_dock) {
            match self.settings.config.dock.position {
                kaze_config::config_types::DockEdge::Top => "top",
                kaze_config::config_types::DockEdge::Left => "left",
                kaze_config::config_types::DockEdge::Right => "right",
                kaze_config::config_types::DockEdge::Bottom => "bottom",
            }
        } else {
            match tray_origin
                .as_ref()
                .map(|(_, bar)| bar.position.as_str())
                .unwrap_or("top")
            {
                "bottom" => "bottom",
                "left" => "left",
                "right" => "right",
                _ => "top",
            }
        };
        let tray_key = (!self.locked)
            .then(|| self.active_tray_menu.as_ref().map(|m| m.item_id.as_str()))
            .flatten();
        let tray_depth = if tray_key.is_some() {
            self.tray_submenu_path.len()
        } else {
            0
        };
        self.motion
            .sync_tray_menu(tray_key, tray_sync_edge, tray_depth);
        if !self.locked {
            if let Some(active_menu) = &self.active_tray_menu {
                let menu_width = self.tray_level_width(active_menu, 0);
                let root_scroll = self.motion.sync_tray_scroll(0, self.tray_menu_scroll);
                let mut menu = TrayMenu::level_with_interaction(
                    &active_menu.view.items,
                    menu_width,
                    &self.style,
                    self.tray_menu_hovered,
                    root_scroll,
                );
                let mut scene = menu.scene(&self.style);
                let bar_pos = tray_sync_edge;
                let strip = tray_origin.as_ref().map_or(0, |(_, bar)| {
                    kaze_shell_bar::auto_hide::edge_distance(bar)
                        + self.settings.config.shell.panel.floating_offset
                });
                let max_x = (monitor_w as i32 - menu.size.0 as i32 - 8).max(8);
                let max_y = (monitor_h as i32 - menu.size.1 as i32 - 8).max(8);
                let (left, top) = if active_menu.from_dock {
                    let dock_cfg = &self.settings.config.dock;
                    let dock_h = self.build_dock().size.1.max(36) as i32;
                    let dock_margin = dock_cfg.margin_edge.max(6) + dock_h + 6;
                    match dock_cfg.position {
                        kaze_config::config_types::DockEdge::Top => (
                            active_menu.anchor_x.clamp(8, max_x),
                            dock_margin.clamp(8, max_y),
                        ),
                        kaze_config::config_types::DockEdge::Left => (
                            dock_margin.clamp(8, max_x),
                            active_menu.anchor_y.clamp(8, max_y),
                        ),
                        kaze_config::config_types::DockEdge::Right => (
                            (monitor_w as i32 - dock_margin - menu.size.0 as i32).clamp(8, max_x),
                            active_menu.anchor_y.clamp(8, max_y),
                        ),
                        kaze_config::config_types::DockEdge::Bottom => (
                            active_menu.anchor_x.clamp(8, max_x),
                            (monitor_h as i32 - dock_margin - menu.size.1 as i32).clamp(8, max_y),
                        ),
                    }
                } else {
                    match bar_pos {
                        "bottom" => (
                            active_menu.anchor_x.clamp(8, max_x),
                            (monitor_h as i32 - strip - menu.size.1 as i32).clamp(8, max_y),
                        ),
                        "left" => (strip.clamp(8, max_x), active_menu.anchor_y.clamp(8, max_y)),
                        "right" => (
                            (monitor_w as i32 - strip - menu.size.0 as i32).clamp(8, max_x),
                            active_menu.anchor_y.clamp(8, max_y),
                        ),
                        _ => (
                            active_menu.anchor_x.clamp(8, max_x),
                            strip.max(active_menu.anchor_y).clamp(8, max_y),
                        ),
                    }
                };
                if !self.use_focus_grab {
                    surfaces.push((
                        SurfaceSpec {
                            id: "kaze-tray-shield".to_owned(),
                            namespace: "kaze-panel-shield".to_owned(),
                            role: LayerRole::Overlay,
                            anchor: Anchor::TOP | Anchor::LEFT,
                            width: monitor_w,
                            height: monitor_h,
                            exclusive_zone: -1,
                            margins: (0, 0, 0, 0),
                            keyboard_mode: fallback_shield_kb,
                            input_rect: None,
                        },
                        Scene::new(monitor_w, monitor_h),
                    ));
                }
                let tray_spec = SurfaceSpec {
                    id: "kaze-tray-menu".to_owned(),
                    namespace: "kaze-panel".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: menu.size.0,
                    height: menu.size.1,
                    exclusive_zone: -1,
                    margins: (top, 0, 0, left),
                    keyboard_mode: KeyboardMode::OnDemand,
                    input_rect: None,
                };
                self.motion
                    .apply_tray_menu_transition(&tray_spec, &mut scene);
                self.motion.record_tray_pose(0, &scene);
                surfaces.push((tray_spec, scene));
                let mut cur_items = active_menu.view.items.as_slice();
                let mut parent_rect = (left, top, menu.size.0, menu.size.1);
                let mut parent_menu = menu;
                for (level_idx, &child_entry_idx) in self.tray_submenu_path.iter().enumerate() {
                    let Some(children) = TrayMenu::children_at(cur_items, child_entry_idx) else {
                        break;
                    };
                    let row_y = parent_menu
                        .entry_visual_y(child_entry_idx)
                        .unwrap_or(0.0)
                        .round() as i32;
                    let sub_hovered = self.tray_submenu_hovered.get(level_idx).copied().flatten();
                    let raw_sub_scroll = self
                        .tray_submenu_scroll
                        .get(level_idx)
                        .copied()
                        .unwrap_or(0.0);
                    let sub_scroll = self.motion.sync_tray_scroll(level_idx + 1, raw_sub_scroll);
                    let mut sub_menu = TrayMenu::level_with_interaction(
                        children,
                        self.tray_level_width(active_menu, level_idx + 1),
                        &self.style,
                        sub_hovered,
                        sub_scroll,
                    );
                    let mut sub_scene = sub_menu.scene(&self.style);
                    let (sub_left, sub_top, sub_w, sub_h) = TrayMenu::submenu_layer_rect(
                        parent_rect,
                        row_y,
                        sub_menu.size,
                        (monitor_w, monitor_h),
                    );
                    let sub_spec = SurfaceSpec {
                        id: format!("kaze-tray-submenu-{}", level_idx + 1),
                        namespace: "kaze-panel".to_owned(),
                        role: LayerRole::Overlay,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: sub_w,
                        height: sub_h,
                        exclusive_zone: -1,
                        margins: (sub_top, 0, 0, sub_left),
                        keyboard_mode: KeyboardMode::OnDemand,
                        input_rect: None,
                    };
                    self.motion.apply_tray_submenu_transition(
                        level_idx,
                        sub_left < parent_rect.0,
                        &sub_spec,
                        &mut sub_scene,
                    );
                    self.motion.record_tray_pose(level_idx + 1, &sub_scene);
                    surfaces.push((sub_spec, sub_scene));
                    cur_items = children;
                    parent_rect = (sub_left, sub_top, sub_w, sub_h);
                    parent_menu = sub_menu;
                }
            } else if let Some((exit_spec, exit_scene)) = self.motion.exiting_tray_menu_surface() {
                surfaces.push((exit_spec, exit_scene));
            }
        }

        self.append_osd_for_output(primary_out.as_deref(), true, &mut surfaces);

        let notif_center_open = self.panel_manager.active() == Some(&PanelId::Notifications)
            || (self.panel_manager.active() == Some(&PanelId::ControlCenter)
                && self.control_center.active_tab == ControlCenterTab::Notifications);
        if !self.locked
            && !notif_center_open
            && self
                .notifications
                .items
                .iter()
                .any(|item| Self::toast_visible(item, self.notifications.dnd))
            && self.toasts_enabled_for_output(primary_out.as_deref())
        {
            self.render_toasts(primary_out.as_deref(), monitor_w, monitor_h, &mut surfaces);
        }

        if self
            .tooltip_hover_bar
            .as_ref()
            .is_some_and(|(key, _)| !self.bar_caches.contains_key(key))
        {
            self.clear_tooltip();
        }
        self.sync_secondary_bar_tooltip(primary_out.as_deref());
        self.sync_secondary_dock_tooltip(primary_out.as_deref());
        let raw_tip = (!self.locked
            && self.panel_manager.active().is_none()
            && self.active_tray_menu.is_none())
        .then(|| self.tooltip_shown.clone())
        .flatten();
        if raw_tip.is_some() {
            self.tooltip_visible_bar.clone_from(&self.tooltip_hover_bar);
        }
        let tip_bar = self
            .tooltip_visible_bar
            .as_ref()
            .and_then(|(key, _)| self.bar_caches.get(key))
            .map(|entry| &entry.config);
        if tip_bar.is_none() {
            self.tooltip_visible_bar = None;
        }
        if let Some((text, rect)) = raw_tip.filter(|_| self.tooltip_from_dock || tip_bar.is_some())
        {
            let tip_edge = if let Some(bar_cfg) = tip_bar {
                match bar_cfg.position.as_str() {
                    "bottom" => "bottom",
                    "left" => "left",
                    "right" => "right",
                    _ => "top",
                }
            } else {
                match self.settings.config.dock.position {
                    kaze_config::config_types::DockEdge::Top => "top",
                    kaze_config::config_types::DockEdge::Left => "left",
                    kaze_config::config_types::DockEdge::Right => "right",
                    kaze_config::config_types::DockEdge::Bottom => "bottom",
                }
            };
            self.motion.sync_tooltip(Some((
                &text,
                rect,
                tip_edge,
                self.tooltip_from_dock,
                self.tooltip_output.as_deref(),
            )));
        } else {
            self.motion.sync_tooltip(None);
        }

        if !self.locked && self.panel_manager.active().is_none() && self.active_tray_menu.is_none()
        {
            if let Some(snap) = self
                .motion
                .active_tooltip_snapshot()
                .filter(|snap| snap.from_dock || tip_bar.is_some())
            {
                let mut tip = Tooltip::new(snap.text, 0.0, 0.0, &self.style);
                let (tw, th) = tip.size;
                let mut scene = tip.scene(&self.style);
                let origin = if let Some(bar_cfg) = tip_bar {
                    let bar_size = self.bar_surface_dims(bar_cfg, monitor_w, monitor_h);
                    let bar_extent = if matches!(bar_cfg.position.as_str(), "left" | "right") {
                        monitor_h as i32
                    } else {
                        monitor_w as i32
                    };
                    Tooltip::bar_surface_origin(
                        &snap.edge,
                        (monitor_w, monitor_h),
                        bar_size,
                        bar_cfg.margin_edge.max(0),
                        bar_cfg.margin_ends.resolve(bar_extent).max(0),
                    )
                } else {
                    let dock_cfg = &self.settings.config.dock;
                    let dock = self.build_dock_for_output(snap.output.as_deref());
                    Tooltip::dock_surface_origin(
                        &snap.edge,
                        (monitor_w, monitor_h),
                        dock.size,
                        dock_cfg.margin_edge.max(6),
                        0,
                    )
                };
                let screen_anchor = Tooltip::screen_anchor_rect(origin, snap.anchor_rect);
                let (left, top) = Tooltip::layer_position(
                    &snap.edge,
                    (monitor_w, monitor_h),
                    screen_anchor,
                    tip.size,
                    6,
                );
                let tip_spec = SurfaceSpec {
                    id: "kaze-tooltip".to_owned(),
                    namespace: "kaze-tooltip".to_owned(),
                    role: LayerRole::OverlayPassthrough,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: tw,
                    height: th,
                    exclusive_zone: -1,
                    margins: (top, 0, 0, left),
                    keyboard_mode: KeyboardMode::None,
                    input_rect: None,
                };
                self.motion
                    .apply_tooltip_transition(&snap.edge, &tip_spec, &mut scene);
                surfaces.push((tip_spec, scene));
            }
        }

        if let Some(t) = self.motion.idle_grace_progress() {
            let alpha = (t * 245.0).round() as u8;
            let mut scene = Scene::new(monitor_w, monitor_h);
            scene.push(kaze_render::RenderCommand::RoundedRect {
                rect: kaze_render::Rect::new(0.0, 0.0, monitor_w as f32, monitor_h as f32),
                radius: kaze_render::core::CornerRadius::uniform(0.0),
                color: Color::rgba(0, 0, 0, alpha),
            });
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-idle-grace".to_owned(),
                    namespace: "kaze-idle-grace".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT | Anchor::BOTTOM,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::None,
                    input_rect: None,
                },
                scene,
            ));
        }

        if !self.locked {
            if let Some((spec, scene)) = self.render_pin_surface(monitor_w, monitor_h) {
                surfaces.push((spec, scene));
            }
        }

        if !self.locked && !self.active_submap.is_empty() {
            let (sw, sh, submap_scene) = render_submap_hud_scene(
                &self.style,
                &self.active_submap,
                self.settings.config.accessibility.ui_scale,
            );
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-submap".to_owned(),
                    namespace: "kaze-submap".to_owned(),
                    role: LayerRole::OverlayPassthrough,
                    anchor: Anchor::BOTTOM,
                    width: sw,
                    height: sh,
                    exclusive_zone: 0,
                    margins: (0, 0, 24, 0),
                    keyboard_mode: KeyboardMode::None,
                    input_rect: None,
                },
                submap_scene,
            ));
        }

        self.dirty = false;
        surfaces
    }

    pub(super) fn render_secondary_output_surfaces(
        &mut self,
        output_name: &str,
        width: u32,
        height: u32,
        include_wallpaper: bool,
    ) -> Vec<(SurfaceSpec, Scene)> {
        let monitor_w = width.max(640);
        let monitor_h = height.max(480);
        let mut surfaces = Vec::new();
        self.append_wallpaper_and_backdrop(
            Some(output_name),
            monitor_w,
            monitor_h,
            include_wallpaper,
            false,
            &mut surfaces,
        );
        let host_bar_layer = self.append_bars_for_output(
            Some(output_name),
            monitor_w,
            monitor_h,
            false,
            None,
            &mut surfaces,
        );
        self.append_dock_for_output(Some(output_name), false, &mut surfaces);
        self.append_hot_corners_for_output(Some(output_name), host_bar_layer, &mut surfaces);
        self.append_screen_corners_and_frame_for_output(
            Some(output_name),
            monitor_w,
            monitor_h,
            false,
            &mut surfaces,
        );
        self.append_osd_for_output(Some(output_name), false, &mut surfaces);
        let notif_center_open = self.panel_manager.active() == Some(&PanelId::Notifications)
            || (self.panel_manager.active() == Some(&PanelId::ControlCenter)
                && self.control_center.active_tab == ControlCenterTab::Notifications);
        if !self.locked
            && !notif_center_open
            && self
                .notifications
                .items
                .iter()
                .any(|item| Self::toast_visible(item, self.notifications.dnd))
            && self.toasts_enabled_for_output(Some(output_name))
        {
            let bar_cfg =
                self.primary_bar_config_for_output(Some(output_name), monitor_w, monitor_h);
            let bar_h = kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32;
            let bar_margin = bar_cfg.margin_edge.max(0);
            self.render_toasts_for(
                Some(output_name),
                &bar_cfg.position,
                bar_h,
                bar_margin,
                &mut surfaces,
            );
        }
        if !self.locked
            && self.panel_manager.active() == Some(&PanelId::Custom("eyedropper".to_owned()))
            && self.eyedropper_overlay.is_some()
        {
            let scene = self.render_eyedropper_scene(Some(output_name), monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: format!("kaze-eyedropper:{output_name}"),
                    namespace: "kaze-panel".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::Exclusive,
                    input_rect: None,
                },
                scene,
            ));
        }
        if !self.locked
            && self.panel_manager.active() == Some(&PanelId::Custom("region-capture".to_owned()))
            && self.region_overlay.is_some()
        {
            let scene = self.render_region_capture_scene(Some(output_name), monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: format!("kaze-region-capture:{output_name}"),
                    namespace: "kaze-panel".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::Exclusive,
                    input_rect: None,
                },
                scene,
            ));
        }
        let fallback_shield_kb = if is_hyprland_compositor() {
            KeyboardMode::Exclusive
        } else {
            KeyboardMode::OnDemand
        };
        let shield_panel_kb = if !self.locked {
            self.panel_manager.active().and_then(|panel| {
                let uses_grab = self.use_focus_grab && panel_uses_focus_grab(panel);
                if uses_grab
                    || matches!(panel, PanelId::Custom(name) if name == "settings")
                    || crate::motion::is_instant_overlay_panel(panel)
                {
                    None
                } else {
                    let panel_kb = resolve_panel_keyboard_mode(
                        panel,
                        self.use_focus_grab,
                        self.panel_keyboard_relaxed,
                    );
                    Some(if panel_kb == KeyboardMode::Exclusive {
                        KeyboardMode::None
                    } else {
                        fallback_shield_kb
                    })
                }
            })
        } else {
            None
        };
        if let Some(keyboard_mode) = shield_panel_kb {
            surfaces.push((
                SurfaceSpec {
                    id: format!("kaze-panel-shield:{output_name}"),
                    namespace: "kaze-panel-shield".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode,
                    input_rect: None,
                },
                Scene::new(monitor_w, monitor_h),
            ));
        }
        if !self.locked && !self.use_focus_grab && self.active_tray_menu.is_some() {
            surfaces.push((
                SurfaceSpec {
                    id: format!("kaze-tray-shield:{output_name}"),
                    namespace: "kaze-panel-shield".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: fallback_shield_kb,
                    input_rect: None,
                },
                Scene::new(monitor_w, monitor_h),
            ));
        }
        surfaces
    }
}

fn configured_layer(token: &str) -> LayerRole {
    match token {
        "top" => LayerRole::Top,
        "bottom" => LayerRole::Bottom,
        "background" => LayerRole::Background,
        _ => LayerRole::Overlay,
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;

    fn m3_polkit() -> ShellGuiState {
        let mut state = ShellGuiState::new();
        let shell = &mut state.settings.config.shell;
        shell.corner_radius_scale = 1.45;
        shell.button_borders = false;
        shell.card_borders = false;
        shell.popup_borders = false;
        shell.input_borders = false;
        shell.panel.borders = false;
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.panel_manager.open(PanelId::Custom("polkit".into()));
        state.polkit.action_message = "Test authorization".into();
        let _ = state.render_surfaces(1920, 1080, false, None);
        state.motion.snap_all();
        state
    }

    #[test]
    fn polkit_spinner_advances_only_while_visible_and_authenticating() {
        let mut state = m3_polkit();
        let draw = |s: &mut ShellGuiState| {
            let (_, panel) = s
                .render_surfaces(1920, 1080, false, None)
                .into_iter()
                .find(|(spec, _)| spec.id == "kaze-panel")
                .expect("polkit");
            panel
                .paint_scene
                .as_ref()
                .expect("paint")
                .ops
                .iter()
                .find_map(|op| {
                    if let kaze_render::PaintOp::Spinner { transform, .. } = op {
                        Some(*transform)
                    } else {
                        None
                    }
                })
        };
        assert!(draw(&mut state).is_none());
        assert!(!state.motion.has_panel_animations());
        state.polkit_authenticating = true;
        let start = draw(&mut state).expect("spinner");
        let now = Instant::now();
        state.motion.tick(now + Duration::from_millis(300));
        let quarter = draw(&mut state).expect("spinner after tick");
        assert_ne!(start, quarter);
        assert!(state.motion.prepare_animation_frame());
        assert!(state.motion.has_panel_animations());
        state.polkit_authenticating = false;
        assert!(draw(&mut state).is_none());
        assert!(!state.motion.has_panel_animations());
        state.polkit_authenticating = true;
        state.motion.sync_config(false, 1.0, true);
        assert_eq!(draw(&mut state), Some(start));
        assert!(!state.motion.has_panel_animations());
        state.motion.sync_config(true, 1.0, false);
        state.settings.config.shell.card_borders = true;
        assert!(draw(&mut state).is_none());
        assert!(!state.motion.has_panel_animations());
    }

    #[test]
    fn opening_panel_resize_refreshes_geometry_and_hits_without_restarting() {
        for gpu in [false, true] {
            let mut state = ShellGuiState::new();
            state.motion.enable_live(1.0);
            state.motion.sync_config(true, 1.0, false);
            state.motion.set_gpu_transitions(gpu);
            state.settings.config.shell.window_switcher.style =
                kaze_config::config_types::WindowSwitcherStyle::Compact;
            state.switcher.set_windows(
                (0..8)
                    .map(|i| (i.to_string(), format!("Fixture {i}")))
                    .collect(),
            );
            state.panel_manager.open(PanelId::Switcher);
            let draw = |state: &mut ShellGuiState, w, h| {
                state
                    .render_surface_specs(w, h)
                    .into_iter()
                    .find(|(s, _)| s.id == "kaze-panel")
                    .expect("switcher")
            };
            let _ = draw(&mut state, 800, 600);
            state
                .motion
                .tick(Instant::now() + Duration::from_millis(50));
            let (_, before) = draw(&mut state, 800, 600);
            let opacity = before.transition.expect("opening").opacity;
            assert!(opacity > 0.0 && opacity < 1.0);
            let (resized, after) = draw(&mut state, 1280, 720);
            assert_eq!((resized.width, resized.height), (1280, 720));
            assert_eq!(after.transition.expect("still opening").opacity, opacity);
            let hits = state.last_panel_hits.clone();
            let selected = hits
                .iter()
                .find(|hit| hit.id == "window:0")
                .expect("first window");
            assert!((selected.rect.x + selected.rect.width * 0.5 - 640.).abs() < 1.);
            let (warm, _) = draw(&mut state, 1280, 720);
            assert_eq!(warm, resized);
            assert_eq!(state.last_panel_hits, hits);
            state.panel_manager.close();
            let (exit, _) = draw(&mut state, 1280, 720);
            assert_eq!((exit.width, exit.height), (1280, 720));
            assert_eq!(exit.keyboard_mode, KeyboardMode::None);
            assert_eq!(exit.input_rect, Some((0, 0, 0, 0)));
        }
    }

    #[test]
    fn expired_osd_does_not_reappear_when_its_output_becomes_primary_again() {
        for (draw_expiry, detach) in [(true, false), (false, false), (false, true)] {
            let mut state = ShellGuiState::new();
            state.output_sizes =
                HashMap::from([("A".into(), (1920, 1080)), ("B".into(), (1280, 720))]);
            state.focused_output = Some("A".into());
            state.settings.config.osd = Default::default();
            state.settings.config.osd.enabled = true;
            state.settings.config.osd.follow_focused_output = true;
            state.settings.config.osd.kinds.wifi = true;
            state.settings.config.osd.hide_delay_ms = 10_000;
            state.motion.enable_live(1.0);
            state.motion.set_gpu_transitions(true);
            let draw = |s: &mut ShellGuiState, out: &str| {
                s.focused_output = Some(out.to_owned());
                let mut surfaces = Vec::new();
                s.append_osd_for_output(Some(out), true, &mut surfaces);
                if out == "B" && s.output_sizes.contains_key("A") {
                    s.append_osd_for_output(Some("A"), false, &mut surfaces);
                }
                surfaces
            };
            state.show_osd(OsdKind::Wifi, 1.0, false);
            assert_eq!(draw(&mut state, "A").len(), 1);
            let t = Instant::now();
            for i in 1..=60 {
                state.motion.tick(t + Duration::from_millis(i * 16));
            }
            assert_eq!(draw(&mut state, "A").len(), 1);
            if detach {
                state.output_sizes.remove("A");
            } else {
                let secondary = draw(&mut state, "B");
                assert_eq!(secondary.len(), 1);
                assert_eq!(secondary[0].0.id, "kaze-osd:A");
            }
            state.hide_osd();
            if draw_expiry {
                assert!(draw(&mut state, "B").is_empty());
            }
            let target = if detach { "B" } else { "A" };
            assert!(
                draw(&mut state, target).is_empty(),
                "expiry={draw_expiry}, detach={detach}"
            );
            assert!(!state.motion.has_osd_animations());

            state.show_osd(OsdKind::Wifi, 0.0, false);
            assert_eq!(draw(&mut state, target).len(), 1);
            state
                .motion
                .tick(Instant::now() + Duration::from_millis(50));
            state.hide_osd();
            let (_, exit) = draw(&mut state, target).pop().expect("same-output fade");
            let alpha = exit.transition.expect("exit transform").opacity;
            assert!(alpha > 0.0 && alpha < 1.0);
        }
    }

    #[test]
    fn custom_osd_captures_the_payload_before_opening_and_reuses_it_on_exit() {
        let mut state = ShellGuiState::new();
        state.settings.config.osd = Default::default();
        state.settings.config.osd.orientation = "vertical".into();
        state.settings.config.osd.kinds.custom = true;
        state.motion.enable_live(1.25);
        state.motion.sync_config(true, 1.0, false);
        state.motion.set_gpu_transitions(false);
        state
            .handle_action(r#"osd-show {"icon":"star","text":"Demo","progress":0.4}"#)
            .expect("custom osd");
        let model = state.osd_parity_state(0.9);
        assert!(!model.vertical);
        assert!(matches!(
            model.kind,
            extras::OsdKind::Custom {
                icon: "star",
                text: "Demo",
                progress: Some(0.4),
                inactive: false,
            }
        ));

        let mut surfaces = Vec::new();
        state.append_osd_for_output(None, true, &mut surfaces);
        let (spec, opening) = surfaces.pop().expect("opening");
        let entry = opening.transition.expect("opening transform");
        let frame = entry.cached_frame.expect("payload");
        state
            .motion
            .tick(Instant::now() + Duration::from_millis(50));
        state.hide_osd();
        state.append_osd_for_output(None, true, &mut surfaces);
        let (exit_spec, closing) = surfaces.pop().expect("closing");
        assert_eq!(spec, exit_spec);
        let exit = closing.transition.expect("closing transform");
        assert!(exit.opacity > 0.0 && exit.opacity < 1.0);
        let last = exit.cached_frame.expect("exit payload");
        assert!(Arc::ptr_eq(&frame, &last));
    }

    #[test]
    fn osd_focus_precedes_selectors_and_disconnected_filters_fall_back() {
        let mut state = ShellGuiState::new();
        state.output_sizes =
            HashMap::from([("DP-1".into(), (1280, 720)), ("DP-2".into(), (1280, 720))]);
        state.focused_output = Some("DP-2".into());
        state.settings.config.osd = Default::default();
        state.settings.config.osd.monitors = vec!["DP-1".into()];
        state.settings.config.osd.follow_focused_output = true;
        state.show_osd(OsdKind::Volume, 0.4, false);
        state.focused_output = Some("DP-1".into());
        state.show_osd(OsdKind::Volume, 0.5, false);
        assert!(!state.osd_enabled_for_output(Some("DP-1"), true));
        assert!(state.osd_enabled_for_output(Some("DP-2"), false));
        state.hide_osd();
        state.show_osd(OsdKind::Volume, 0.6, false);
        assert!(state.osd_enabled_for_output(Some("DP-1"), false));
        state.settings.config.osd.follow_focused_output = false;
        assert!(!state.osd_enabled_for_output(Some("DP-2"), false));
        state.brightness_outputs.push(BrightnessOutput {
            connector: "DP-1".into(),
            description: "Dell U2723QE".into(),
            ..Default::default()
        });
        state.settings.config.osd.monitors = vec!["U2723QE".into()];
        assert!(state.osd_enabled_for_output(Some("DP-1"), true));
        assert!(!state.osd_enabled_for_output(Some("DP-2"), false));
        state.output_sizes.remove("DP-1");
        assert!(state.osd_enabled_for_output(Some("DP-2"), true));
    }

    #[test]
    fn toast_targets_survive_focus_changes_and_rebind_on_disconnect() {
        let mut state = ShellGuiState::new();
        state.settings.config.notification = Default::default();
        state.output_sizes =
            HashMap::from([("DP-1".into(), (1280, 720)), ("DP-2".into(), (1280, 720))]);
        assert!(state.toasts_enabled_for_output(Some("DP-2")));
        state.settings.config.notification.monitors = vec!["DP-1".into()];
        assert!(!state.toasts_enabled_for_output(Some("DP-2")));
        state.settings.config.notification.follow_focused_output = true;
        state.focused_output = Some("DP-1".into());
        state.push_notification(1, "App".into(), "First".into(), String::new());
        state.focused_output = Some("DP-2".into());
        state.push_notification(2, "App".into(), "Next".into(), String::new());
        let mut surfaces = vec![];
        for name in ["DP-1", "DP-2"] {
            state.render_toasts_for(Some(name), "top", 32, 0, &mut surfaces);
        }
        assert_eq!(state.toast_hits["kaze-toast:DP-1"].0, 1);
        assert_eq!(state.toast_hits["kaze-toast:DP-2"].0, 2);
        assert!(state.toast_paused_remaining.is_empty());
        state.output_sizes.remove("DP-1");
        state.sync_toast_outputs(Some("DP-2"));
        assert_eq!(state.toast_outputs[&1], "DP-2");
        state.settings.config.notification.follow_focused_output = false;
        assert!(state.toasts_enabled_for_output(Some("DP-2")));
    }
}
