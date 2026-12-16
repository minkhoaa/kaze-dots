use super::*;

pub(super) struct CachedBarEntry {
    pub(super) config: kaze_config::config_types::BarConfig,
    pub(super) widget_configs:
        std::collections::BTreeMap<String, kaze_config::config_types::WidgetConfig>,
    pub(super) factory_context: WidgetFactoryContext,
    pub(super) size: (u32, u32),
    pub(super) bar: ConfiguredBar,
    pub(super) layout_cache: Option<ParityBarCache>,
    pub(super) hits: Vec<ParityBarHit>,
    pub(super) hovered: Option<(usize, Option<String>)>,
    hover_widget_since_ms: Option<u64>,
}

impl CachedBarEntry {
    pub(super) fn set_hovered(
        &mut self,
        next: Option<(usize, Option<String>)>,
        now_ms: u64,
    ) -> bool {
        let old_widget = self.hovered.as_ref().map(|(i, _)| *i);
        let new_widget = next.as_ref().map(|(i, _)| *i);
        if old_widget != new_widget {
            self.hover_widget_since_ms = new_widget.map(|_| now_ms);
        }
        let changed = self.hovered != next;
        self.hovered = next;
        changed
    }

    fn marquee_hover_age(&self, now_ms: u64) -> u64 {
        match (
            &self.hovered,
            self.hover_widget_since_ms,
            &self.layout_cache,
        ) {
            (Some((i, _)), Some(since), Some(layout)) if layout.marquees.contains(i) => {
                now_ms.saturating_sub(since)
            }
            _ => 0,
        }
    }

    pub(super) fn hit_at(&self, position: Point) -> Option<&ParityBarHit> {
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(position))
    }
}

pub(super) fn bar_hit_tooltip(hit: &ParityBarHit) -> Option<(&str, Rect)> {
    let text = hit.tooltip.as_deref()?.trim();
    (!text.is_empty()).then_some((text, hit.rect))
}

pub(super) fn bar_cache_key(output: &str, index: usize) -> String {
    if index == 0 {
        output.to_owned()
    } else {
        format!("{output}:{index}")
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_cached_bar_entry(
    entry: &mut CachedBarEntry,
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    motion: BarMotion,
    groups: &[(usize, kaze_render::animation::SpringAnimation)],
    tray_meta: &[LiveTrayItem],
    icon_paths: &HashMap<String, String>,
    live_mode: bool,
    font_family: &str,
) -> Scene {
    let mut palette = kaze_ui::Palette::from_theme_style(style);
    palette.outline_variant = style.outline;
    let load_tex = |path: &Path, size: u32| -> Option<kaze_render::core::Texture> {
        let path_str = path.to_str()?;
        if live_mode {
            kaze_render::load_scaled_image_texture(path_str, size, size)
        } else {
            kaze_render::load_scaled_image_texture_sync(path_str, size, size)
        }
    };
    let icon_lookup = |name: &str, size: u32| -> Option<kaze_render::core::Texture> {
        if let Some(id) = name.strip_prefix("tray-pixmap:") {
            if let Some(item) = tray_meta.iter().find(|t| t.id == id) {
                let pix = if item.attention {
                    item.attention_icon_rgba
                        .as_ref()
                        .or(item.icon_rgba.as_ref())
                } else {
                    item.icon_rgba.as_ref()
                };
                if let Some((w, h, rgba)) = pix {
                    return kaze_render::core::Texture::new(*w, *h, rgba.as_ref().clone());
                }
            }
        }
        if let Some(item) = tray_meta
            .iter()
            .find(|t| t.icon_name == name || t.id == name)
        {
            if !item.icon_theme_path.is_empty() {
                let base = Path::new(&item.icon_theme_path);
                let sz = size.to_string();
                let candidates = [
                    base.join(format!("{name}.png")),
                    base.join(format!("{name}.svg")),
                    base.join(format!("{sz}x{sz}/apps/{name}.png")),
                    base.join(format!("{sz}x{sz}/status/{name}.png")),
                    base.join(format!("hicolor/{sz}x{sz}/apps/{name}.png")),
                    base.join(format!("hicolor/{sz}x{sz}/status/{name}.png")),
                    base.join(format!("hicolor/scalable/apps/{name}.svg")),
                    base.join(format!("hicolor/scalable/status/{name}.svg")),
                ];
                for candidate in candidates {
                    if candidate.is_file() {
                        if let Some(tex) = load_tex(&candidate, size) {
                            return Some(tex);
                        }
                    }
                }
            }
            let pix = if item.attention {
                item.attention_icon_rgba
                    .as_ref()
                    .or(item.icon_rgba.as_ref())
            } else {
                item.icon_rgba.as_ref()
            };
            if let Some((w, h, rgba)) = pix {
                return kaze_render::core::Texture::new(*w, *h, rgba.as_ref().clone());
            }
        }
        let path = snapshot
            .app_icon_paths
            .get(name)
            .map(String::as_str)
            .or_else(|| icon_paths.get(name).map(String::as_str))
            .or_else(|| Path::new(name).is_file().then_some(name))?;
        load_tex(Path::new(path), size)
    };
    let resources = BarPaintResources {
        palette: &palette,
        font_family,
        icon: Some(&icon_lookup),
    };
    let (scene, hits, _) = paint_configured_bar_scene_cached_with_accordions(
        &mut entry.layout_cache,
        &entry.config,
        entry.size,
        &entry.bar.start,
        &entry.bar.center,
        &entry.bar.end,
        snapshot,
        style,
        entry.hovered.as_ref(),
        &entry.widget_configs,
        &resources,
        motion,
        groups,
    );
    entry.hits = hits;
    scene
}

#[derive(Clone, Debug)]
pub(super) struct DockDragPress {
    pub(super) surface_id: String,
    pub(super) output_key: String,
    pub(super) app_index: usize,
    pub(super) start_pos: Point,
    pub(super) hold_deadline: Instant,
    pub(super) active: Option<DockDragState>,
}

impl ShellGuiState {
    pub(super) fn build_bar_snapshot(&self) -> BarSnapshot {
        self.build_bar_snapshot_for_output(None)
    }

    pub(super) fn build_bar_snapshot_for_output(&self, output_name: Option<&str>) -> BarSnapshot {
        let alerted: HashSet<&str> = self.workspace_alerts.iter().map(String::as_str).collect();
        let monitor_name = output_name
            .filter(|name| !name.is_empty() && *name != "__primary__")
            .map(str::to_owned)
            .unwrap_or_default();
        BarSnapshot {
            monitor_name,
            windows_known: self.windows_known,
            workspaces: self
                .workspaces
                .iter()
                .map(|ws| {
                    let count = self
                        .running_windows
                        .iter()
                        .filter(|w| ws.contains(&w.workspace))
                        .count() as u32;
                    let is_alerted = alerted.contains(ws.name.as_str())
                        || alerted.contains(ws.id.to_string().as_str());
                    WorkspaceSnapshot {
                        id: ws.id,
                        name: ws.name.clone(),
                        active: ws.active,
                        occupied: count > 0 || (!self.windows_known && ws.occupied),
                        urgent: ws.urgent
                            || self
                                .running_windows
                                .iter()
                                .any(|w| w.urgent && ws.contains(&w.workspace)),
                        alerted: is_alerted,
                        window_count: count,
                        monitor: self
                            .workspace_outputs
                            .get(&ws.id)
                            .cloned()
                            .unwrap_or_default(),
                    }
                })
                .collect(),
            windows: self
                .running_windows
                .iter()
                .map(|w| {
                    let workspace_id = self
                        .workspaces
                        .iter()
                        .find(|ws| ws.contains(&w.workspace))
                        .map(|ws| ws.id)
                        .unwrap_or_else(|| w.workspace.parse::<i32>().unwrap_or(0));
                    WindowSnapshot {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        app_id: w.app_id.clone(),
                        workspace_id,
                        active: w.focused,
                        urgent: w.urgent,
                        minimized: self.minimized_windows.contains(&w.id),
                    }
                })
                .collect(),
            window_workspaces: self
                .running_windows
                .iter()
                .map(|w| (w.id.clone(), w.workspace.clone()))
                .collect(),
            taskbar_pinned_apps: self.taskbar_pinned_apps.clone(),
            app_icon_paths: {
                let mut map = std::collections::BTreeMap::new();
                for w in &self.running_windows {
                    if !w.app_id.is_empty() {
                        if let Some(path) = self.icon_paths.get(&w.app_id) {
                            map.insert(w.app_id.clone(), path.clone());
                        } else if let Some(de) = self.desktop_entries.iter().find(|e| {
                            e.id.eq_ignore_ascii_case(&w.app_id)
                                || e.name.eq_ignore_ascii_case(&w.app_id)
                                || (!e.startup_wm_class.is_empty()
                                    && e.startup_wm_class.eq_ignore_ascii_case(&w.app_id))
                        }) {
                            let key = de.path.to_string_lossy();
                            if let Some(path) = self.icon_paths.get(key.as_ref()) {
                                map.insert(w.app_id.clone(), path.clone());
                            }
                        }
                    }
                }
                for app_id in &self.taskbar_pinned_apps {
                    if let Some(path) = self.icon_paths.get(app_id) {
                        map.insert(app_id.clone(), path.clone());
                    }
                }
                map
            },
            active_window_title: self.active_window_title.clone(),
            active_window_class: self
                .running_windows
                .iter()
                .find(|w| w.focused)
                .map(|w| w.app_id.clone())
                .unwrap_or_default(),
            clock: self.clock_text.clone(),
            clock_time_format: normalize_shell_time_format(&self.settings.config.shell.time_format)
                .to_owned(),
            date: self.date_text.clone(),
            unix_seconds: self.clock_unix_seconds,
            clock_utc_offset_secs: self.clock_utc_offset_secs,
            cpu_percent: self.cpu_percent,
            ram_percent: self.ram_percent,
            net_rx_kbps: self.net_rx_bps.map_or(0.0, |bps| (bps / 1000.0) as f32),
            net_tx_kbps: self.net_tx_bps.map_or(0.0, |bps| (bps / 1000.0) as f32),
            net_rx_bps: self.net_rx_bps,
            net_tx_bps: self.net_tx_bps,
            volume_percent: self.audio_volume,
            volume_muted: self.audio_muted,
            mic_percent: (self.control_center.mic_volume * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
            mic_muted: self.control_center.mic_muted,
            brightness_percent: self.brightness_percent,
            battery_percent: self.battery_percent,
            battery_charging: self.battery_charging,
            battery_plugged: self.battery_plugged,
            battery_time_remaining: self.battery_time_remaining.clone(),
            power_profile: self.power_profile.clone(),
            network_connected: self.network_connected,
            network_kind: if !self.network_kind.is_empty() {
                self.network_kind.clone()
            } else if self.wifi_enabled {
                "wifi".to_owned()
            } else {
                "wired".to_owned()
            },
            network_ssid: self.network_ssid.clone(),
            network_signal: self.network_signal,
            network_vpn: self.network_vpn,
            network_status: self.network_status.clone(),
            bluetooth_adapter_present: self.bluetooth_available,
            bluetooth_powered: self.bluetooth_powered,
            bluetooth_connected: self.bluetooth_connected_count > 0,
            bluetooth_connected_count: self.bluetooth_connected_count,
            media_playing: self.media_playing,
            media_title: self.media_title.clone(),
            media_artist: self.media_artist.clone(),
            media_player: self.media_player.clone(),
            media_bus_name: self.media_players.first().cloned().unwrap_or_default(),
            media_art_path: self.media_art_path.clone().unwrap_or_default(),
            media_position_us: if self.media_playing && self.media_length_us > 0 {
                let drift = self
                    .media_position_synced_at
                    .map_or(0, |t| t.elapsed().as_micros() as i64);
                self.media_position_us
                    .saturating_add(drift)
                    .clamp(0, self.media_length_us)
            } else {
                self.media_position_us
            },
            media_length_us: self.media_length_us,
            media_has_player: !self.media_players.is_empty()
                || !self.media_player.is_empty()
                || self.media_playing
                || !self.media_title.is_empty()
                || !self.media_artist.is_empty(),
            audio_spectrum: if self.bar_has_audio_visualizer() {
                self.media_spectrum.clone()
            } else {
                Vec::new()
            },
            tray_items: {
                let tray_cfg_raw = self.settings.config.widgets.get("tray");
                let tray_cfg = kaze_shell_bar::widgets_rich::resolve_tray_config(tray_cfg_raw);
                let explicit_passive = tray_cfg_raw
                    .and_then(|w| w.find_setting("passive"))
                    .and_then(|v| v.as_strings())
                    .unwrap_or(&[]);
                if !self.tray_meta.is_empty() {
                    let mut visible_items: Vec<&LiveTrayItem> = self
                        .tray_meta
                        .iter()
                        .filter(|item| {
                            !tray_cfg.hidden.iter().any(|h| {
                                item.id.eq_ignore_ascii_case(h)
                                    || item.title.eq_ignore_ascii_case(h)
                            }) && !(tray_cfg.hide_passive
                                && !item.attention
                                && explicit_passive.iter().any(|p| {
                                    item.id.eq_ignore_ascii_case(p)
                                        || item.title.eq_ignore_ascii_case(p)
                                }))
                        })
                        .collect();
                    visible_items.sort_by_key(|item| {
                        let is_pinned = tray_cfg.pinned.iter().any(|p| {
                            item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                        });
                        !is_pinned
                    });
                    let mut out: Vec<TrayItemSnapshot> = Vec::new();
                    let mut has_drawer_items = false;
                    for item in visible_items {
                        let is_pinned = tray_cfg.pinned.iter().any(|p| {
                            item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                        });
                        if tray_cfg.drawer && !is_pinned && !item.attention {
                            has_drawer_items = true;
                            continue;
                        }
                        let blacklisted =
                            tray_cfg.is_icon_override_blacklisted(&item.id, &item.title);
                        let icon_name = if blacklisted {
                            if item.icon_rgba.is_some() || item.attention_icon_rgba.is_some() {
                                format!("tray-pixmap:{}", item.id)
                            } else {
                                item.icon_name.clone()
                            }
                        } else if !item.icon_name.is_empty() {
                            item.icon_name.clone()
                        } else if item.icon_rgba.is_some() || item.attention_icon_rgba.is_some() {
                            format!("tray-pixmap:{}", item.id)
                        } else {
                            String::new()
                        };
                        out.push(TrayItemSnapshot {
                            id: item.id.clone(),
                            title: item.title.clone(),
                            icon_name,
                            tooltip: item.tooltip.clone(),
                            has_menu: item.has_menu,
                            attention: item.attention,
                        });
                    }
                    if tray_cfg.drawer && has_drawer_items {
                        out.push(TrayItemSnapshot {
                            id: "__tray_drawer__".to_owned(),
                            title: "Tray Drawer".to_owned(),
                            icon_name: "chevron-up".to_owned(),
                            tooltip: "Hidden tray items".to_owned(),
                            has_menu: true,
                            attention: false,
                        });
                    }
                    out
                } else {
                    self.tray_items
                        .iter()
                        .filter(|id| {
                            !tray_cfg.hidden.iter().any(|h| id.eq_ignore_ascii_case(h))
                                && !(tray_cfg.hide_passive
                                    && explicit_passive.iter().any(|p| id.eq_ignore_ascii_case(p)))
                        })
                        .map(|id| {
                            let lower = id.to_ascii_lowercase();
                            let blacklisted = tray_cfg.is_icon_override_blacklisted(id, id);
                            let icon_name = if blacklisted {
                                id.clone()
                            } else if lower.contains("fcitx")
                                || lower.contains("ibus")
                                || lower.contains("keyboard")
                                || lower.contains("input")
                            {
                                "keyboard".to_owned()
                            } else if lower.contains("network") || lower.contains("nm-") {
                                "wifi".to_owned()
                            } else if lower.contains("blue") {
                                "bluetooth".to_owned()
                            } else if id.contains('/') || id.starts_with(':') {
                                "keyboard".to_owned()
                            } else {
                                id.clone()
                            };
                            TrayItemSnapshot {
                                id: id.clone(),
                                title: id.clone(),
                                icon_name,
                                tooltip: id.clone(),
                                has_menu: true,
                                attention: false,
                            }
                        })
                        .collect()
                }
            },
            passive_tray_ids: {
                let tray_cfg_raw = self.settings.config.widgets.get("tray");
                let explicit_passive = tray_cfg_raw
                    .and_then(|w| w.find_setting("passive"))
                    .and_then(|v| v.as_strings())
                    .unwrap_or(&[]);
                let mut passive: Vec<String> = self
                    .tray_items
                    .iter()
                    .filter(|id| {
                        (!self.tray_meta.is_empty()
                            && !self.tray_meta.iter().any(|item| &item.id == *id))
                            || explicit_passive.iter().any(|p| id.eq_ignore_ascii_case(p))
                    })
                    .cloned()
                    .collect();
                for p in explicit_passive {
                    if !passive.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                        passive.push(p.clone());
                    }
                }
                passive
            },
            marquee_time_ms: if self.bar_has_active_marquee() {
                self.motion_elapsed_ms().max(1)
            } else {
                0
            },
            marquee_hover_time_ms: None,
            notification_count: self.notification_history.len() as u32,
            notification_unread_count: self.notification_unread_count,
            notifications_panel_open: self.notification_panel_latch
                || matches!(self.panel_manager.active(), Some(PanelId::Notifications)),
            do_not_disturb: self.notifications.dnd,
            keyboard_layout: self.keyboard_layout.clone(),
            keyboard_layout_count: self.layout_count,
            keyboard_input_method: self
                .tray_meta
                .iter()
                .find(|item| {
                    !item.title.is_empty()
                        && [item.id.as_str(), item.icon_name.as_str()]
                            .iter()
                            .any(|name| name.to_ascii_lowercase().contains("fcitx"))
                })
                .map(|item| item.title.clone()),
            caps_lock: self.caps_lock,
            num_lock: self.num_lock,
            scroll_lock: self.scroll_lock,
            privacy_mic: if !self.privacy_mic_apps.is_empty() {
                !filter_privacy_apps(
                    &self.privacy_mic_apps,
                    &self.settings.config.shell.privacy.mic_filter_regex,
                )
                .is_empty()
            } else {
                self.privacy_mic
            },
            privacy_camera: if !self.privacy_camera_apps.is_empty() {
                !filter_privacy_apps(
                    &self.privacy_camera_apps,
                    &self.settings.config.shell.privacy.cam_filter_regex,
                )
                .is_empty()
            } else {
                self.privacy_camera
            },
            privacy_screen: if !self.privacy_screen_apps.is_empty() {
                !filter_privacy_apps(
                    &self.privacy_screen_apps,
                    &self.settings.config.shell.privacy.screen_filter_regex,
                )
                .is_empty()
            } else {
                self.privacy_screen
            },
            privacy_mic_apps: filter_privacy_apps(
                &self.privacy_mic_apps,
                &self.settings.config.shell.privacy.mic_filter_regex,
            ),
            privacy_camera_apps: filter_privacy_apps(
                &self.privacy_camera_apps,
                &self.settings.config.shell.privacy.cam_filter_regex,
            ),
            privacy_screen_apps: filter_privacy_apps(
                &self.privacy_screen_apps,
                &self.settings.config.shell.privacy.screen_filter_regex,
            ),
            plugin_outputs: self
                .plugin_widget_outputs
                .get(output_name.unwrap_or("__primary__"))
                .cloned()
                .unwrap_or_default(),
            nightlight_active: self.nightlight_active,
            nightlight_forced: self.nightlight_forced,
            caffeine_active: self.caffeine_active,
            idle_inhibited: self.caffeine_active,
            dark_mode: self.effective_theme_mode_dark(),
            clipboard_count: self.clipboard.entries.len() as u32,
            wallpaper_name: self
                .wallpaper_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            vm_running_count: self.vm_running_count,
            vm_status_detail: self.vm_status_detail.clone(),
            display_status_mode: self
                .display_status
                .as_ref()
                .map(|(m, _)| m.clone())
                .unwrap_or_default(),
            display_status_detail: self
                .display_status
                .as_ref()
                .map(|(_, d)| d.clone())
                .unwrap_or_default(),
            island_activities: self
                .island_activities
                .iter()
                .map(|(id, raw)| parse_island_activity_view(id, raw))
                .collect(),
            recording_elapsed_secs: self
                .recording_started_at
                .map(|started| Instant::now().saturating_duration_since(started).as_secs()),
            timer_active: !matches!(self.focus_timer, FocusTimerState::Idle),
            timer_paused: matches!(self.focus_timer, FocusTimerState::Paused { .. }),
            timer_remaining_secs: self.timer_status_snapshot(Instant::now()).remaining_secs,
            timer_label: match &self.focus_timer {
                FocusTimerState::Running { label, .. } | FocusTimerState::Paused { label, .. } => {
                    label.clone()
                }
                FocusTimerState::Idle => String::new(),
            },
            absorbed_osd: self.absorbed_osd_snapshot(output_name),
            ..BarSnapshot::default()
        }
    }

    pub(super) fn default_output_name(&self) -> String {
        self.focused_output
            .clone()
            .or_else(|| self.output_sizes.keys().next().cloned())
            .unwrap_or_else(|| "default".to_owned())
    }

    pub(super) fn output_identity(name: &str) -> kaze_config::config_types::OutputIdentity<'_> {
        kaze_config::config_types::OutputIdentity {
            connector_name: name,
            description: "",
            make: "",
            model: "",
            serial_number: "",
        }
    }

    pub(super) fn bar_name(index: usize, cfg: &kaze_config::config_types::BarConfig) -> String {
        if !cfg.name.is_empty() {
            cfg.name.clone()
        } else if index == 0 {
            "default".into()
        } else {
            format!("bar-{index}")
        }
    }

    pub(super) fn bar_ipc_visible(&self, name: &str, out: Option<&str>) -> bool {
        let key = name.to_owned();
        out.and_then(|out| {
            self.bar_visibility
                .get(&(key.clone(), Some(out.to_owned())))
        })
        .or_else(|| self.bar_visibility.get(&(key, None)))
        .copied()
        .unwrap_or(self.bar_visible)
    }

    pub(super) fn panel_attaches_to_bar(&self, panel: &PanelId) -> bool {
        use kaze_config::config_types::PanelPlacement;
        let cfg = &self.settings.config.shell.panel;
        let placement = match panel {
            PanelId::Launcher => cfg.launcher_placement,
            PanelId::Clipboard => cfg.clipboard_placement,
            PanelId::ControlCenter | PanelId::Notifications => cfg.control_center_placement,
            PanelId::Custom(name) if name == "wallpaper" => cfg.wallpaper_placement,
            PanelId::Custom(name) if name == "session" => cfg.session_placement,
            PanelId::Custom(name) if name == "polkit" => cfg.polkit_placement,
            PanelId::Calendar => return true,
            PanelId::Custom(name)
                if matches!(
                    name.as_str(),
                    "settings"
                        | "annotate"
                        | "plugin-layer"
                        | "eyedropper"
                        | "region-capture"
                        | "lock"
                ) =>
            {
                return false
            }
            PanelId::Switcher | PanelId::Overview => return false,
            _ => return self.panel_bar.is_some(),
        };
        placement == PanelPlacement::Attached
    }

    pub(super) fn bar_held(&self, key: &str) -> bool {
        self.bar_peek_forced
            || (self
                .panel_manager
                .active()
                .is_some_and(|id| self.panel_attaches_to_bar(id))
                && self
                    .panel_bar
                    .as_ref()
                    .is_some_and(|(o, i)| bar_cache_key(o, *i) == key))
            || (self.active_tray_menu.as_ref().is_some_and(|m| !m.from_dock)
                && self
                    .tray_bar
                    .as_ref()
                    .is_some_and(|(o, i)| bar_cache_key(o, *i) == key))
    }

    pub(super) fn bar_target(
        &self,
        key: &str,
        out: Option<&str>,
        bar: &kaze_config::config_types::BarConfig,
    ) -> bool {
        !(bar.auto_hide || bar.smart_auto_hide)
            || self.bar_held(key)
            || (bar.smart_auto_hide && self.output_smart_auto_hide_keep(out))
            || self.bar_auto_hide_by_output.get(key).is_some_and(|ctrl| {
                ctrl.is_visible_at(self.motion_elapsed_ms(), true, false, false)
            })
    }

    fn bar_instances(&self) -> Vec<(String, Option<String>, kaze_config::config_types::BarConfig)> {
        let mut result = Vec::new();
        let mut collect = |out: Option<&str>, w, h| {
            for (idx, cfg) in self.matching_bars_for_output(out, w, h) {
                result.push((
                    bar_cache_key(out.unwrap_or("__primary__"), idx),
                    out.map(str::to_owned),
                    cfg,
                ));
            }
        };
        if self.output_sizes.is_empty() {
            collect(None, self.monitor_w, self.monitor_h);
        } else {
            for (name, &(w, h)) in &self.output_sizes {
                collect(Some(name), w, h);
            }
        }
        result
    }

    pub(super) fn prune_bar_instances(&mut self) {
        self.prune_dock_outputs();
        let keys: HashSet<_> = self
            .bar_instances()
            .into_iter()
            .map(|(key, _, _)| key)
            .collect();
        self.bar_caches.retain(|key, _| keys.contains(key));
        self.bar_scroll_accum.retain(|key, _| keys.contains(key));
        self.motion.retain_bar_groups(|key| keys.contains(key));
        self.bar_hover_by_output.retain(|key, _| keys.contains(key));
        self.bar_auto_hide_by_output
            .retain(|key, _| keys.contains(key));
        for origin in [&mut self.panel_bar, &mut self.tray_bar] {
            if origin
                .as_ref()
                .is_some_and(|(o, i)| !keys.contains(&bar_cache_key(o, *i)))
            {
                *origin = None;
            }
        }
    }

    pub(super) fn matching_bars_for_output(
        &self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> Vec<(usize, kaze_config::config_types::BarConfig)> {
        let fallback = [kaze_config::config_types::BarConfig::default()];
        let configured = &self.settings.config.bars;
        let bars = if configured.is_empty() {
            &fallback[..]
        } else {
            configured.as_slice()
        };
        bars.iter()
            .enumerate()
            .filter_map(|(idx, base)| {
                let name = Self::bar_name(idx, base);
                if !self.bar_ipc_visible(&name, output_name) {
                    return None;
                }
                let resolved = if let Some(out) =
                    output_name.filter(|o| !o.is_empty() && *o != "__primary__")
                {
                    ConfigService::resolve_bar_for_output(
                        base,
                        &Self::output_identity(out),
                        width as i32,
                        height as i32,
                    )
                } else {
                    base.clone()
                };
                resolved.enabled.then_some((idx, resolved))
            })
            .collect()
    }

    pub(super) fn primary_bar_config_for_output(
        &self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> kaze_config::config_types::BarConfig {
        let mut cfg = self
            .matching_bars_for_output(output_name, width, height)
            .into_iter()
            .next()
            .map(|(_, cfg)| cfg)
            .unwrap_or_else(|| kaze_config::config_types::BarConfig {
                enabled: false,
                ..Default::default()
            });
        if output_name.is_none() || output_name == Some("__primary__") {
            cfg.background_opacity = self.bar_bg_opacity;
        }
        cfg
    }

    pub(super) fn bar_surface_dims(
        &self,
        bar_cfg: &kaze_config::config_types::BarConfig,
        output_w: u32,
        output_h: u32,
    ) -> (u32, u32) {
        let thickness = kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32;
        let vertical = matches!(bar_cfg.position.as_str(), "left" | "right");
        let extent = if vertical { output_h } else { output_w };
        let margin = bar_cfg
            .margin_ends
            .resolve(extent as i32)
            .clamp(0, (extent.saturating_sub(1) / 2) as i32) as u32;
        let length = extent.saturating_sub(2 * margin).max(1);
        if vertical {
            (thickness, length)
        } else {
            (length, thickness)
        }
    }

    pub(super) fn widget_factory_context(&self) -> WidgetFactoryContext {
        WidgetFactoryContext {
            clipboard_enabled: self.settings.config.shell.clipboard_enabled,
            screenshots_available: self.screenshots_available,
            lock_keys_available: self.lock_keys_available,
            plugin_widgets: self.plugin_widget_specs.clone(),
        }
    }

    pub(super) fn bar_has_audio_visualizer(&self) -> bool {
        self.bar_caches.iter().any(|(key, entry)| {
            self.cache_is_visible(key)
                && entry
                    .bar
                    .start
                    .iter()
                    .chain(&entry.bar.center)
                    .chain(&entry.bar.end)
                    .any(|w| matches!(w.widget_type(), "audio-visualizer" | "audio_visualizer"))
        })
    }

    pub(super) fn bar_wants_second_ticks(&self) -> bool {
        self.bar_caches.iter().any(|(key, entry)| {
            entry.layout_cache.as_ref().is_some_and(|layout| {
                layout.second_ticks
                    || entry
                        .hovered
                        .as_ref()
                        .is_some_and(|(idx, _)| layout.tooltip_ticks.contains(idx))
            }) && self.cache_is_visible(key)
        })
    }

    pub(super) fn bar_media_progress_active(&self) -> bool {
        self.media_playing
            && self.media_length_us > 0
            && self.bar_caches.iter().any(|(key, entry)| {
                entry
                    .layout_cache
                    .as_ref()
                    .is_some_and(|layout| layout.media_progress)
                    && self.cache_is_visible(key)
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn bar_cache_hit_and_render(
        &mut self,
        cache_key: &str,
        output_name: Option<&str>,
        bar_cfg: &kaze_config::config_types::BarConfig,
        width: u32,
        height: u32,
        hover_pos: Option<Point>,
        bar_outer: Option<Rect>,
        shadow: Option<kaze_render::core::styles::ShadowStyle>,
    ) -> Scene {
        let size = (width.max(1), height.max(1));
        let mut snapshot = self.build_bar_snapshot_for_output(output_name);
        if !self.plugin_widget_outputs.is_empty() {
            snapshot.plugin_outputs = self
                .plugin_widget_outputs
                .get(cache_key)
                .cloned()
                .unwrap_or_default();
        }
        let factory_context = self.widget_factory_context();
        let widget_configs = &self.settings.config.widgets;
        let cached = self.bar_caches.get(cache_key);
        let replace_widgets = cached.is_none_or(|entry| {
            &entry.config != bar_cfg
                || &entry.widget_configs != widget_configs
                || entry.factory_context != factory_context
        });
        if replace_widgets {
            self.bar_scroll_accum.remove(cache_key);
        }
        if replace_widgets || cached.is_some_and(|entry| entry.size != size) {
            self.motion.retain_bar_groups(|key| key != cache_key);
            let bar = build_configured_bar_with_context(
                bar_cfg,
                widget_configs,
                size.0,
                size.1,
                &factory_context,
            );
            self.bar_caches.insert(
                cache_key.to_owned(),
                CachedBarEntry {
                    config: bar_cfg.clone(),
                    widget_configs: widget_configs.clone(),
                    factory_context,
                    size,
                    bar,
                    layout_cache: None,
                    hits: Vec::new(),
                    hovered: None,
                    hover_widget_since_ms: None,
                },
            );
        }
        let next_hovered = self.bar_caches.get(cache_key).and_then(|entry| {
            hover_pos.and_then(|pos| {
                entry
                    .hits
                    .iter()
                    .rev()
                    .find(|hit| hit.rect.contains(pos))
                    .map(|hit| (hit.widget, hit.sub_item.clone()))
            })
        });
        let mut motion = self.motion.bar_motion();
        motion.bar_outer = bar_outer;
        motion.shadow = shadow;
        let now_ms = self.motion_elapsed_ms();
        let entry = self
            .bar_caches
            .get_mut(cache_key)
            .expect("cached bar entry inserted");
        let layout = entry.layout_cache.as_ref();
        let selected = next_hovered
            .as_ref()
            .and_then(|(idx, _)| layout?.accordion_for(*idx));
        let groups = self.motion.sync_bar_groups(
            cache_key,
            selected,
            layout.and_then(ParityBarCache::instant_accordion),
        );
        entry.bar.set_motion(motion);
        entry.set_hovered(next_hovered, now_ms);
        snapshot.marquee_hover_time_ms = Some(entry.marquee_hover_age(now_ms));
        render_cached_bar_entry(
            entry,
            &snapshot,
            &self.style,
            motion,
            groups,
            &self.tray_meta,
            &self.icon_paths,
            self.live_mode,
            &self.settings.config.shell.font_family,
        )
    }

    pub(super) fn sync_rendered_bar_tooltip(&mut self, cache_key: &str, hover_pos: Option<Point>) {
        if self
            .tooltip_hover_bar
            .as_ref()
            .is_none_or(|(key, _)| key != cache_key)
            || self.tooltip_from_dock
            || self.locked
            || self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
        {
            return;
        }
        let Some((title, rect)) = hover_pos
            .and_then(|pos| self.bar_caches.get(cache_key)?.hit_at(pos))
            .and_then(bar_hit_tooltip)
        else {
            self.update_tooltip_candidate(None, false);
            return;
        };
        if let Some((text, anchor, _)) = self.tooltip_candidate.as_mut() {
            if text == title && *anchor == rect {
                return;
            }
            if self.tooltip_shown.is_none() {
                title.clone_into(text);
                *anchor = rect;
                return;
            }
        }
        self.update_tooltip_candidate(Some((title.to_owned(), rect)), false);
    }

    pub(super) fn cache_is_visible(&self, key: &str) -> bool {
        let (out, idx) = key
            .rsplit_once(':')
            .and_then(|(o, i)| i.parse::<usize>().ok().map(|idx| (o, idx)))
            .unwrap_or((key, 0));
        let bound = if out == "__primary__" {
            self.output_sizes.is_empty()
        } else {
            self.output_sizes.contains_key(out)
        };
        if !bound || self.locked {
            return false;
        }
        let (w, h) = self
            .output_sizes
            .get(out)
            .copied()
            .unwrap_or((self.monitor_w, self.monitor_h));
        self.matching_bars_for_output(Some(out), w, h)
            .iter()
            .any(|(i, bar)| {
                *i == idx
                    && (!(bar.auto_hide || bar.smart_auto_hide)
                        || self
                            .bar_auto_hide_by_output
                            .get(key)
                            .is_some_and(|ctrl| ctrl.slide_progress > 0.001))
            })
    }

    pub(super) fn bar_has_active_marquee(&self) -> bool {
        self.bar_caches.iter().any(|(key, entry)| {
            entry.layout_cache.as_ref().is_some_and(|layout| {
                layout.marquees.iter().any(|idx| {
                    let Some(widget) = entry
                        .bar
                        .start
                        .iter()
                        .chain(&entry.bar.center)
                        .chain(&entry.bar.end)
                        .nth(*idx)
                    else {
                        return false;
                    };
                    let mode = entry
                        .widget_configs
                        .get(widget.config_name())
                        .map_or("none", |cfg| cfg.get_string("title_scroll", "none"));
                    mode == "always"
                        || mode == "on_hover"
                            && entry
                                .hovered
                                .as_ref()
                                .is_some_and(|(hovered, _)| hovered == idx)
                })
            }) && self.cache_is_visible(key)
        })
    }

    pub(super) fn trigger_bar_workspace_peek(&mut self) {
        if let Some(out) = self.focused_output.clone() {
            self.trigger_bar_workspace_peek_for_outputs(&[out]);
        } else if self.output_sizes.is_empty() {
            self.trigger_bar_workspace_peek_for_outputs(&["__primary__".to_owned()]);
        }
    }

    pub(super) fn trigger_bar_workspace_peek_for_outputs(&mut self, affected_outputs: &[String]) {
        if affected_outputs.is_empty() {
            return;
        }
        let now_ms = self.motion_elapsed_ms();
        let mut changed = false;
        for (key, out, cfg) in self.bar_instances() {
            let out_key = out.as_deref().unwrap_or("__primary__");
            if (cfg.auto_hide || cfg.smart_auto_hide)
                && cfg.show_on_workspace_switch
                && affected_outputs.iter().any(|o| o == out_key)
            {
                changed |= self
                    .bar_auto_hide_by_output
                    .entry(key)
                    .or_default()
                    .schedule_peek(now_ms, 80, 450);
            }
        }
        if changed {
            self.mark_bar_dirty();
        }
    }

    pub(super) fn has_bar_auto_hide_slide_animating(&self) -> bool {
        if self.locked || self.bar_auto_hide_by_output.is_empty() {
            return false;
        }
        self.bar_instances().into_iter().any(|(key, out, cfg)| {
            (cfg.auto_hide || cfg.smart_auto_hide)
                && self.bar_auto_hide_by_output.get(&key).is_some_and(|ctrl| {
                    ctrl.is_slide_animating(self.bar_target(&key, out.as_deref(), &cfg))
                })
        })
    }

    pub(super) fn dock_has_open_popup(&self, out_key: &str) -> bool {
        self.active_tray_menu.as_ref().is_some_and(|menu| {
            menu.from_dock
                && match menu.output.as_deref() {
                    Some(out) => out == out_key,
                    None => out_key == "__primary__",
                }
        }) || (self.dock_context_menu.is_some()
            && self.active_tray_menu.is_none()
            && out_key == "__primary__")
    }

    pub(super) fn has_dock_auto_hide_slide_animating(&self) -> bool {
        let now_ms = self.motion_elapsed_ms();
        self.dock_auto_hide_by_output.iter().any(|(out_key, ctrl)| {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let dock_cfg = match out_opt {
                Some(out) => ConfigService::resolve_dock_for_output(
                    &self.settings.config.dock,
                    &Self::output_identity(out),
                ),
                None => self.settings.config.dock.clone(),
            };
            let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
            let dock_smart_keep =
                dock_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(out_opt);
            let popup_open = self.dock_has_open_popup(out_key);
            let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, popup_open);
            dock_auto && ctrl.is_slide_animating(target)
        })
    }

    pub(super) fn tick_auto_hide_slides(&mut self, now: Instant) {
        let dt_ms = self.last_auto_hide_tick.replace(now).map_or(16.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32() * 1000.0
        });
        let duration_ms = if self.motion.is_active_mode() {
            150.0 / self.motion.speed()
        } else {
            0.0
        };
        let now_ms = self.motion_elapsed_ms();
        let mut bar_sliding = false;
        for (key, out, cfg) in self.bar_instances() {
            if !cfg.auto_hide && !cfg.smart_auto_hide {
                continue;
            }
            let target = self.bar_target(&key, out.as_deref(), &cfg);
            let ctrl = self.bar_auto_hide_by_output.entry(key).or_default();
            let changed = ctrl.tick_slide(target, dt_ms, duration_ms);
            bar_sliding |= ctrl.is_slide_animating(target);
            if changed {
                self.mark_bar_dirty();
            }
        }
        let mut dock_keys: Vec<String> = self.dock_auto_hide_by_output.keys().cloned().collect();
        for out in self.output_sizes.keys() {
            if !dock_keys.contains(out) {
                dock_keys.push(out.clone());
            }
        }
        if !dock_keys.iter().any(|k| k == "__primary__") {
            dock_keys.push("__primary__".to_owned());
        }
        let mut dock_sliding = false;
        for out_key in dock_keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let dock_cfg = match out_opt {
                Some(out) => ConfigService::resolve_dock_for_output(
                    &self.settings.config.dock,
                    &Self::output_identity(out),
                ),
                None => self.settings.config.dock.clone(),
            };
            let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
            if !dock_auto && !self.dock_auto_hide_by_output.contains_key(&out_key) {
                continue;
            }
            let dock_smart_keep =
                dock_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(out_opt);
            let popup_open = self.dock_has_open_popup(&out_key);
            let (ticked, animating) = {
                let ctrl = self
                    .dock_auto_hide_by_output
                    .entry(out_key)
                    .or_insert_with(|| AutoHideController::new(!dock_auto));
                let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, popup_open);
                (
                    ctrl.tick_slide(target, dt_ms, duration_ms),
                    ctrl.is_slide_animating(target),
                )
            };
            if ticked {
                self.mark_dock_dirty();
            }
            if animating {
                dock_sliding = true;
            }
        }
        if !bar_sliding && !dock_sliding {
            self.last_auto_hide_tick = None;
        }
    }

    pub(super) fn bar_input_target(&self, id: &str) -> (Option<String>, usize) {
        let suffix = id.strip_prefix("kaze-bar:").unwrap_or_default();
        let (output, index) = suffix.split_once(':').map_or((suffix, 0), |(output, idx)| {
            (output, idx.parse().unwrap_or_default())
        });
        let output = if output.is_empty() {
            self.primary_bar_output.clone().or_else(|| {
                (!self
                    .bar_caches
                    .contains_key(&bar_cache_key("__primary__", index)))
                .then(|| self.default_output_name())
            })
        } else {
            Some(output.to_owned())
        };
        (output, index)
    }

    pub(super) fn build_overview_workspaces(&self) -> Vec<OverviewWorkspace> {
        self.overview_workspaces_for("")
    }

    pub(super) fn overview_workspaces_for(&self, search: &str) -> Vec<OverviewWorkspace> {
        let query = search.trim().to_lowercase();
        let alerted: HashSet<&str> = self.workspace_alerts.iter().map(String::as_str).collect();
        self.workspaces
            .iter()
            .filter_map(|ws| {
                let windows = self
                    .running_windows
                    .iter()
                    .filter(|w| ws.contains(&w.workspace));
                if !kaze_shell_panels::overview::overview_workspace_matches(
                    &query,
                    &ws.name,
                    windows
                        .clone()
                        .map(|w| (w.title.as_str(), w.app_id.as_str())),
                ) {
                    return None;
                }
                let windows = windows
                    .map(|w| OverviewWindow {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        workspace: ws.id,
                    })
                    .collect();
                let urgent = alerted.contains(ws.name.as_str())
                    || alerted.contains(ws.id.to_string().as_str());
                Some(OverviewWorkspace {
                    id: ws.id,
                    name: ws.name.clone(),
                    active: ws.active,
                    urgent,
                    windows,
                })
            })
            .collect()
    }

    pub(super) fn dock_motion_output<'a>(
        name: Option<&'a str>,
        outputs: &'a HashMap<String, (u32, u32)>,
    ) -> Option<&'a str> {
        if name.is_none() && outputs.len() == 1 {
            outputs.keys().next().map(String::as_str)
        } else {
            name
        }
    }

    fn prune_dock_outputs(&mut self) {
        let outputs = &self.output_sizes;
        self.motion.retain_dock_outputs(|out| {
            out.map_or(outputs.is_empty(), |key| outputs.contains_key(key))
        });
        self.dock_hover_by_output.retain(|key, _| {
            outputs.contains_key(key) || (key == "__primary__" && outputs.len() <= 1)
        });
    }

    pub(super) fn sync_rendered_dock_tooltip(&mut self, output: Option<&str>, dock: &Dock) {
        if !self.tooltip_from_dock
            || (self.tooltip_candidate.is_none() && self.tooltip_shown.is_none())
            || self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
            || Self::dock_motion_output(self.tooltip_output.as_deref(), &self.output_sizes)
                != output
        {
            return;
        }
        let Some((title, (_, rect))) = dock.hovered_title().zip(dock.hovered_hit_rect()) else {
            self.update_tooltip_candidate(None, true);
            return;
        };
        if let Some((text, anchor, _)) = self.tooltip_candidate.as_mut() {
            if text == title && *anchor == rect {
                return;
            }
            if self.tooltip_shown.is_none() {
                title.clone_into(text);
                *anchor = rect;
                return;
            }
        }
        self.update_tooltip_candidate(Some((title.to_owned(), rect)), true);
    }

    pub(super) fn build_dock(&self) -> Dock {
        self.build_dock_for_output(None)
    }

    pub(super) fn build_dock_for_output(&self, output_key: Option<&str>) -> Dock {
        let out_name = output_key.filter(|k| !k.is_empty() && *k != "__primary__");
        let mut base_dock = self.settings.config.dock.clone();
        if base_dock.pinned != self.pinned_apps {
            base_dock.pinned = self.pinned_apps.clone();
        }
        let dock_cfg = match out_name {
            Some(out) => {
                ConfigService::resolve_dock_for_output(&base_dock, &Self::output_identity(out))
            }
            None => base_dock,
        };
        let target_output = out_name.or(self.focused_output.as_deref());
        let scoped_windows: Vec<&LiveWindow> = self
            .running_windows
            .iter()
            .filter(|w| {
                if !dock_cfg.active_monitor_only {
                    return true;
                }
                target_output
                    .is_none_or(|out| self.window_output_name(w).is_none_or(|wo| wo == out))
            })
            .collect();
        let window_matches_entry = |w: &LiveWindow, entry: &DesktopEntry| {
            w.app_id.eq_ignore_ascii_case(&entry.id)
                || w.app_id.eq_ignore_ascii_case(&entry.name)
                || (!entry.startup_wm_class.is_empty()
                    && w.app_id.eq_ignore_ascii_case(&entry.startup_wm_class))
                || w.title.eq_ignore_ascii_case(&entry.name)
        };
        let mut apps: Vec<DockApp> = dock_cfg
            .pinned
            .iter()
            .filter_map(|pinned| {
                self.desktop_entries
                    .iter()
                    .find(|entry| entry.id == *pinned || entry.name == *pinned)
                    .map(|entry| {
                        let running = scoped_windows
                            .iter()
                            .any(|w| window_matches_entry(w, entry));
                        DockApp {
                            id: entry.path.to_string_lossy().into_owned(),
                            title: entry.name.clone(),
                            running,
                            pinned: true,
                        }
                    })
            })
            .collect();
        if dock_cfg.show_running {
            let mut seen_ids: HashSet<String> = apps.iter().map(|a| a.id.clone()).collect();
            for win in &scoped_windows {
                if win.app_id.is_empty() {
                    continue;
                }
                if let Some(entry) = self
                    .desktop_entries
                    .iter()
                    .find(|e| window_matches_entry(win, e))
                {
                    let path_id = entry.path.to_string_lossy().into_owned();
                    if seen_ids.insert(path_id.clone()) {
                        apps.push(DockApp {
                            id: path_id,
                            title: entry.name.clone(),
                            running: true,
                            pinned: false,
                        });
                    }
                } else {
                    let win_key = format!("app:{}", win.app_id);
                    if seen_ids.insert(win_key.clone()) {
                        apps.push(DockApp {
                            id: win_key,
                            title: if win.title.is_empty() {
                                win.app_id.clone()
                            } else {
                                win.title.clone()
                            },
                            running: true,
                            pinned: false,
                        });
                    }
                }
            }
        }
        let state = DockState {
            apps,
            hovered: None,
            auto_hide: dock_cfg.auto_hide,
            floating: true,
            visibility: Default::default(),
        };
        let width = (state.apps.len() as u32 * 52 + 24).clamp(160, 960);
        let mut dock = Dock::new(width, 56, state, &self.style);
        dock.configure_from(&dock_cfg);
        for app in &dock.state.apps.clone() {
            let mut windows = Vec::new();
            let mut desktop_actions = Vec::new();
            if let Some(app_id) = app.id.strip_prefix("app:") {
                for w in &scoped_windows {
                    if w.app_id.eq_ignore_ascii_case(app_id) {
                        windows.push(DockWindowInfo {
                            id: w.id.clone(),
                            title: w.title.clone(),
                            active: w.focused,
                            minimized: self.minimized_windows.contains(&w.id),
                        });
                    }
                }
            } else if let Some(entry) = self
                .desktop_entries
                .iter()
                .find(|e| e.path == Path::new(&app.id))
            {
                for w in &scoped_windows {
                    if window_matches_entry(w, entry) {
                        windows.push(DockWindowInfo {
                            id: w.id.clone(),
                            title: w.title.clone(),
                            active: w.focused,
                            minimized: self.minimized_windows.contains(&w.id),
                        });
                    }
                }
                desktop_actions = entry
                    .actions
                    .iter()
                    .map(|a| DockDesktopAction {
                        id: a.id.clone(),
                        name: a.name.clone(),
                        exec: a.exec.clone(),
                    })
                    .collect();
            }
            dock.set_app_meta(
                app.id.clone(),
                DockAppMeta {
                    windows,
                    desktop_actions,
                },
            );
        }
        if !self.icon_paths.is_empty() {
            dock.set_icon_paths(self.icon_paths.clone());
        }
        let (rec_w, rec_h) = dock.recommended_size();
        dock.size = (rec_w.max(36), rec_h.max(36));
        let hover_key = output_key.unwrap_or("__primary__");
        let hover_pos = self
            .dock_hover_by_output
            .get(hover_key)
            .copied()
            .or_else(|| {
                if self.output_sizes.len() == 1 && self.output_sizes.contains_key(hover_key) {
                    self.dock_hover_by_output.get("__primary__").copied()
                } else {
                    None
                }
            });
        if let Some(drag) = self
            .dock_drag_press
            .as_ref()
            .filter(|d| d.output_key == hover_key)
            .and_then(|d| d.active.clone())
        {
            dock.set_drag_state(Some(drag));
        }
        if let Some(position) = hover_pos {
            dock.set_pointer_pos(Some(position));
        }
        if dock_cfg.magnification {
            let output = Self::dock_motion_output(out_name, &self.output_sizes);
            let (ptr_main, strength) = self.motion.dock_motion_for_output(output);
            if hover_pos.is_some() || (ptr_main.is_some() && strength > 0.01) {
                dock.set_magnification_motion(ptr_main, strength);
            }
        }
        let _ = dock.draw_list(&self.style);
        if let Some(position) = hover_pos {
            dock.set_hover(position);
        }
        dock
    }
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;
    use kaze_config::config_types::{BarCapsuleGroupStyle, BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_shell_bar::widget_factory::build_configured_bar;

    #[test]
    fn bar_accordions_follow_the_rendered_group_and_retire_with_the_bar() {
        let mut state = ShellGuiState::new();
        for key in ["a", "b", "c", "d", "e", "f"] {
            let mut widget = WidgetConfig {
                r#type: "custom_button".into(),
                ..Default::default()
            };
            widget
                .settings
                .insert("glyph".into(), WidgetSettingValue::String("search".into()));
            state.settings.config.widgets.insert(key.into(), widget);
        }
        let group = |id: &str, members: [&str; 3]| BarCapsuleGroupStyle {
            id: id.to_owned(),
            members: members.into_iter().map(str::to_owned).collect(),
            accordion: true,
            ..Default::default()
        };
        let bar = BarConfig {
            start_widgets: vec!["group:first".into(), "group:second".into()],
            center_widgets: vec![],
            end_widgets: vec![],
            widget_capsule_groups: vec![
                group("first", ["a", "b", "c"]),
                group("second", ["d", "e", "f"]),
            ],
            ..Default::default()
        };
        state.settings.config.bars = vec![
            bar.clone(),
            BarConfig {
                position: "bottom".into(),
                ..bar
            },
        ];
        state.output_sizes = HashMap::from([("A".into(), (1920, 1080)), ("B".into(), (1280, 720))]);
        state.motion.enable_live(1.0);
        let paint = |s: &mut ShellGuiState, out: &str| {
            let (w, h) = s.output_sizes[out];
            s.append_bars_for_output(Some(out), w, h, false, None, &mut Vec::new());
        };
        let ids = |s: &ShellGuiState, key: &str| {
            s.bar_caches[key]
                .hits
                .iter()
                .map(|h| h.widget)
                .collect::<Vec<_>>()
        };
        paint(&mut state, "A");
        paint(&mut state, "B");
        assert_eq!(ids(&state, "A"), [0, 3]);
        let r = state.bar_caches["A"].hits[0].rect;
        let pos = Point {
            x: r.x + r.width * 0.5,
            y: r.y + r.height * 0.5,
        };
        state.handle_input("kaze-bar:A", InputEvent::Move(pos));
        paint(&mut state, "A");
        paint(&mut state, "B");
        let t = Instant::now();
        for i in 1..=60 {
            state.motion.tick(t + Duration::from_millis(i * 16));
        }
        paint(&mut state, "A");
        paint(&mut state, "B");
        assert_eq!(ids(&state, "A"), [0, 1, 2, 3]);
        for key in ["A:1", "B", "B:1"] {
            assert_eq!(ids(&state, key), [0, 3]);
        }
        state.handle_input("kaze-bar:A", InputEvent::Leave);
        paint(&mut state, "A");
        assert!(state.motion.has_bar_animations());
        state.output_sizes.remove("A");
        state.prune_bar_instances();
        assert!(!state.motion.has_bar_animations());

        state.motion.sync_config(true, 1.0, true);
        state.handle_input("kaze-bar:B", InputEvent::Move(pos));
        paint(&mut state, "B");
        assert_eq!(ids(&state, "B"), [0, 1, 2, 3]);
        state.motion.sync_config(true, 1.0, false);
        paint(&mut state, "B");
        assert_eq!(ids(&state, "B"), [0, 1, 2, 3]);
        assert!(!state.motion.has_bar_animations());
        state.handle_input("kaze-bar:B", InputEvent::Leave);
        paint(&mut state, "B");
        assert!(state.motion.has_bar_animations());
        state.settings.config.bars[0].auto_hide = true;
        state
            .bar_auto_hide_by_output
            .insert("B".into(), AutoHideController::new(false));
        paint(&mut state, "B");
        assert!(!state.bar_caches.contains_key("B"));
        assert!(!state.motion.has_bar_animations());

        state.handle_input("kaze-bar:B:1", InputEvent::Move(pos));
        paint(&mut state, "B");
        assert!(state.motion.has_bar_animations());
        state.apply_config(state.settings.config.clone(), None);
        assert!(!state.motion.has_bar_animations());
        assert!(state.bar_caches.is_empty());
    }

    #[test]
    fn dock_tooltip_tracks_the_magnified_hit_without_another_pointer_move() {
        use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
        for (surface, out, count) in [
            ("kaze-dock", "__primary__", 0),
            ("kaze-dock", "__primary__", 1),
            ("kaze-dock:A", "A", 2),
        ] {
            let mut state = ShellGuiState::new();
            state.settings.config.dock = DockConfig {
                enabled: true,
                position: DockEdge::Bottom,
                launcher_position: DockLauncherPosition::None,
                magnification: true,
                magnification_scale: 1.45,
                ..Default::default()
            };
            state.dock_visible = true;
            state.motion.enable_live(1.0);
            state.motion.sync_config(true, 1.0, false);
            for name in ["A", "B"].into_iter().take(count) {
                state.output_sizes.insert(name.into(), (1920, 1080));
            }
            state.desktop_entries.clear();
            state.pinned_apps.clear();
            state.running_windows = ["alpha", "beta", "gamma"]
                .into_iter()
                .map(|app| LiveWindow {
                    id: app.into(),
                    app_id: app.into(),
                    title: app.into(),
                    urgent: false,
                    focused: false,
                    workspace: "1".into(),
                })
                .collect();
            let settle = |s: &mut ShellGuiState| {
                let start = Instant::now();
                for i in 1..=90 {
                    s.motion.tick(start + Duration::from_millis(i * 16));
                }
                s.mark_dock_dirty();
                let _ = s.render_surfaces(1920, 1080, false, None);
            };
            for shown in [false, true] {
                state.handle_input(surface, InputEvent::Move(Point { x: 123.0, y: 58.0 }));
                settle(&mut state);
                state.handle_input(surface, InputEvent::Move(Point { x: 83.0, y: 58.0 }));
                let (title, _, due) = state.tooltip_candidate.clone().expect("hovering beta");
                assert_eq!(title, "beta");
                settle(&mut state);
                let dock = state.build_dock_for_output(Some(out));
                let (_, anchor) = dock.hovered_hit_rect().expect("new hit");
                if count == 1 {
                    assert_eq!(
                        state.build_dock_for_output(Some("A")).hovered_hit_rect(),
                        dock.hovered_hit_rect()
                    );
                }
                assert_eq!(dock.hovered_title(), Some("alpha"));
                if !shown {
                    assert!(state.tick_tooltip(due));
                }
                assert_eq!(state.tooltip_shown, Some(("alpha".to_owned(), anchor)));
                let _ = state.render_surfaces(1920, 1080, false, None);
                let tip = state.motion.active_tooltip_snapshot().expect("visible tip");
                assert_eq!(tip.text, "alpha");
            }
            state.handle_input(surface, InputEvent::Leave);
            settle(&mut state);
            assert!(state.tooltip_candidate.is_none() && state.tooltip_shown.is_none());
        }
    }

    #[test]
    fn secondary_output_dock_tooltip_syncs_in_primary_render_without_stranding_dirty() {
        use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
        let mut state = ShellGuiState::new();
        state.settings.config.dock = DockConfig {
            enabled: true,
            position: DockEdge::Bottom,
            launcher_position: DockLauncherPosition::None,
            magnification: true,
            magnification_scale: 1.45,
            ..Default::default()
        };
        state.dock_visible = true;
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.output_sizes.insert("A".into(), (1920, 1080));
        state.output_sizes.insert("B".into(), (1920, 1080));
        state.desktop_entries.clear();
        state.pinned_apps.clear();
        state.running_windows = ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|app| LiveWindow {
                id: app.into(),
                app_id: app.into(),
                title: app.into(),
                urgent: false,
                focused: false,
                workspace: "1".into(),
            })
            .collect();
        let tick_settle = |s: &mut ShellGuiState| {
            let start = Instant::now();
            for i in 1..=90 {
                s.motion.tick(start + Duration::from_millis(i * 16));
            }
        };
        state.handle_input("kaze-dock:B", InputEvent::Move(Point { x: 123.0, y: 58.0 }));
        tick_settle(&mut state);
        let _ = state.render_surfaces(1920, 1080, false, Some("A"));
        let (_, _, due) = state.tooltip_candidate.clone().expect("initial candidate");
        assert!(state.tick_tooltip(due));
        let _ = state.render_surfaces(1920, 1080, false, Some("A"));

        state.handle_input("kaze-dock:B", InputEvent::Move(Point { x: 83.0, y: 58.0 }));
        assert_eq!(
            state.tooltip_shown.as_ref().map(|(text, _)| text.as_str()),
            Some("beta")
        );
        tick_settle(&mut state);
        state.dirty_surfaces.clear();
        let _ = state.render_surfaces(1920, 1080, false, Some("A"));
        let tip = state
            .motion
            .active_tooltip_snapshot()
            .expect("updated secondary tip");
        assert_eq!(tip.text, "alpha");
        let drained = std::mem::take(&mut state.dirty_surfaces);
        assert!(drained.contains("kaze-tooltip"));
        let _ = state.render_secondary_output_surfaces("B", 1920, 1080, false);
        assert!(!state.dirty);
        assert!(state.dirty_surfaces.is_empty());
    }

    #[test]
    fn dock_hover_magnifies_only_its_output_and_prunes_disconnected_tracks() {
        use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
        let mut state = ShellGuiState::new();
        state.settings.config.dock = DockConfig {
            enabled: true,
            position: DockEdge::Bottom,
            launcher_position: DockLauncherPosition::None,
            magnification: true,
            ..Default::default()
        };
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.output_sizes = HashMap::from([("A".into(), (1920, 1080)), ("B".into(), (1280, 720))]);
        state.desktop_entries.clear();
        state.pinned_apps.clear();
        state.running_windows = ["alpha", "beta", "beta"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| LiveWindow {
                id: i.to_string(),
                focused: false,
                urgent: false,
                title: name.into(),
                app_id: name.into(),
                workspace: "1".into(),
            })
            .collect();
        let p = Point { x: 123.0, y: 58.0 };
        let hover = |state: &mut ShellGuiState, id: &str| {
            state.handle_input(id, InputEvent::Move(p));
            let t = Instant::now();
            for i in 1..=90 {
                state.motion.tick(t + Duration::from_millis(i * 16));
            }
        };
        hover(&mut state, "kaze-dock:A");
        let scales = state.build_dock_for_output(Some("A")).item_scales();
        assert!(scales[1] > 1.4);
        assert_eq!(
            state.build_dock_for_output(Some("B")).item_scales(),
            [1.0, 1.0]
        );
        state.output_sizes.remove("A");
        state.prune_dock_outputs();
        assert_eq!(state.motion.dock_motion_for_output(Some("A")), (None, 0.0));
        assert!(!state.dock_hover_by_output.contains_key("A"));
        hover(&mut state, "kaze-dock");
        assert_eq!(state.build_dock_for_output(Some("B")).item_scales(), scales);
    }

    #[test]
    fn multi_bar_auto_hide_settles_without_infinite_loop_and_bar_peek_slides_to_one() {
        let mut state = ShellGuiState::new();
        let bar0 = BarConfig {
            name: "main".to_owned(),
            enabled: true,
            auto_hide: false,
            smart_auto_hide: false,
            ..BarConfig::default()
        };
        let bar1 = BarConfig {
            name: "secondary".to_owned(),
            enabled: true,
            auto_hide: true,
            smart_auto_hide: false,
            ..BarConfig::default()
        };
        state.settings.config.bars = vec![bar0, bar1];
        let mut ctrl = AutoHideController::new(true);
        ctrl.on_leave(0, 0);
        state
            .bar_auto_hide_by_output
            .insert("__primary__:1".to_owned(), ctrl);

        let mut now = Instant::now();
        for _ in 0..30 {
            now += Duration::from_millis(20);
            state.tick_auto_hide_slides(now);
        }
        assert!(
            !state.has_bar_auto_hide_slide_animating(),
            "multi-bar auto-hide must settle cleanly"
        );
        let progress = state
            .bar_auto_hide_by_output
            .get("__primary__:1")
            .expect("primary auto-hide ctrl")
            .slide_progress;
        assert!(
            progress <= 0.001,
            "expected settled hidden bar, got {progress}"
        );

        assert!(state.handle_action("bar-peek on").is_ok());
        assert!(state.bar_peek_forced);
        assert!(state.has_bar_auto_hide_slide_animating());
        for _ in 0..30 {
            now += Duration::from_millis(20);
            state.tick_auto_hide_slides(now);
        }
        assert!(!state.has_bar_auto_hide_slide_animating());
        let peeked = state
            .bar_auto_hide_by_output
            .get("__primary__:1")
            .expect("primary auto-hide ctrl")
            .slide_progress;
        assert!(
            (peeked - 1.0).abs() <= 0.001,
            "bar-peek on must slide hidden bar to 1.0, got {peeked}"
        );

        assert!(state.handle_action("bar-peek off").is_ok());
        assert!(!state.bar_peek_forced);
        assert!(state.has_bar_auto_hide_slide_animating());
        for _ in 0..30 {
            now += Duration::from_millis(20);
            state.tick_auto_hide_slides(now);
        }
        assert!(!state.has_bar_auto_hide_slide_animating());
        let unpeeked = state
            .bar_auto_hide_by_output
            .get("__primary__:1")
            .expect("primary auto-hide ctrl")
            .slide_progress;
        assert!(
            unpeeked <= 0.001,
            "bar-peek off must slide bar back to 0.0, got {unpeeked}"
        );
    }

    #[test]
    fn bar_has_active_marquee_uses_built_widgets_with_disabled_and_grouped_prefixes() {
        let mut state = ShellGuiState::new();
        state.active_window_title = "A very long active window title for marquee test".to_owned();

        let mut disabled_clock = WidgetConfig::default();
        disabled_clock
            .settings
            .insert("enabled".to_owned(), WidgetSettingValue::Bool(false));
        let mut active_win_cfg = WidgetConfig::default();
        active_win_cfg.settings.insert(
            "title_scroll".to_owned(),
            WidgetSettingValue::String("on_hover".to_owned()),
        );
        let mut widgets = std::collections::BTreeMap::new();
        widgets.insert("clock".to_owned(), disabled_clock);
        widgets.insert("active_window".to_owned(), active_win_cfg);
        state.settings.config.widgets = widgets.clone();

        let bar_cfg = BarConfig {
            widget_capsule_groups: vec![BarCapsuleGroupStyle {
                id: "g1".to_owned(),
                enabled: true,
                members: vec!["workspaces".to_owned(), "battery".to_owned()],
                ..BarCapsuleGroupStyle::default()
            }],
            start_widgets: vec![
                "clock".to_owned(),
                "group:g1".to_owned(),
                "active_window".to_owned(),
            ],
            center_widgets: Vec::new(),
            end_widgets: Vec::new(),
            ..BarConfig::default()
        };

        let bar = build_configured_bar(&bar_cfg, &widgets, 1280, 38);
        let built_idx = bar
            .start
            .iter()
            .position(|w| w.widget_type() == "active_window" || w.widget_type() == "active-window")
            .expect("built active_window widget");
        assert_eq!(built_idx, 2);

        state.active_window_title = "Long window title ".repeat(45);
        state.settings.config.bars = vec![bar_cfg.clone()];
        state.bar_cache_hit_and_render("__primary__", None, &bar_cfg, 1280, 38, None, None, None);
        let hit = state.bar_caches["__primary__"]
            .hits
            .iter()
            .find(|hit| hit.widget == built_idx)
            .expect("active window");
        let pos = Point {
            x: hit.rect.x + 1.0,
            y: hit.rect.y + 1.0,
        };
        state.bar_cache_hit_and_render(
            "__primary__",
            None,
            &bar_cfg,
            1280,
            38,
            Some(pos),
            None,
            None,
        );
        assert!(state.bar_has_active_marquee());
        state.bar_cache_hit_and_render("__primary__", None, &bar_cfg, 1280, 38, None, None, None);
        assert!(!state.bar_has_active_marquee());
    }
}
