use super::*;

pub(super) struct CachedBarEntry {
    pub(super) config: kaze_config::config_types::BarConfig,
    pub(super) widget_configs:
        std::collections::BTreeMap<String, kaze_config::config_types::WidgetConfig>,
    pub(super) size: (u32, u32),
    pub(super) bar: ConfiguredBar,
    pub(super) layout_cache: Option<ParityBarCache>,
    pub(super) hits: Vec<ParityBarHit>,
    pub(super) hovered: Option<(usize, Option<String>)>,
    pub(super) has_marquee_overflow: bool,
}

impl CachedBarEntry {
    pub(super) fn hit_at(&self, position: Point) -> Option<&ParityBarHit> {
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(position))
    }
}

pub(super) fn bar_cache_key(output: &str, index: usize) -> String {
    if index == 0 {
        output.to_owned()
    } else {
        format!("{output}:{index}")
    }
}

pub(super) fn scene_has_marquee_overflow(scene: &Scene) -> bool {
    scene.paint_scene.as_ref().is_some_and(|ps| {
        ps.ops.windows(2).any(|pair| {
            matches!(
                pair,
                [
                    kaze_render::PaintOp::PushClip { rect: clip, .. },
                    kaze_render::PaintOp::Text { rect: tr, .. },
                ] if tr.width > clip.width + 0.5
            ) || matches!(
                pair,
                [
                    kaze_render::PaintOp::PushClip { rect: clip, .. },
                    kaze_render::PaintOp::Image { rect: ir, .. },
                ] if ir.height > clip.height + 0.5
            )
        })
    })
}

pub(super) fn render_cached_bar_entry(
    entry: &mut CachedBarEntry,
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    motion: BarMotion,
    tray_meta: &[LiveTrayItem],
    icon_paths: &HashMap<String, String>,
    live_mode: bool,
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
        font_family: "",
        icon: Some(&icon_lookup),
    };
    let (scene, hits, _) = paint_configured_bar_scene_cached(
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
    );
    entry.hits = hits;
    entry.has_marquee_overflow = scene_has_marquee_overflow(&scene);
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
    pub(super) fn bar_surface_width(&self, monitor_w: u32) -> u32 {
        let inset = (self.bar_margin_ends.max(0) as u32).saturating_mul(2);
        monitor_w.saturating_sub(inset).max(320)
    }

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
            workspaces: self
                .workspaces
                .iter()
                .map(|ws| {
                    let count = self
                        .running_windows
                        .iter()
                        .filter(|w| w.workspace == ws.name || w.workspace == ws.id.to_string())
                        .count() as u32;
                    let is_alerted = alerted.contains(ws.name.as_str())
                        || alerted.contains(ws.id.to_string().as_str());
                    WorkspaceSnapshot {
                        id: ws.id,
                        name: ws.name.clone(),
                        active: ws.active,
                        occupied: count > 0 || ws.active,
                        urgent: is_alerted,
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
                        .find(|ws| ws.name == w.workspace || ws.id.to_string() == w.workspace)
                        .map(|ws| ws.id)
                        .unwrap_or_else(|| w.workspace.parse::<i32>().unwrap_or(0));
                    WindowSnapshot {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        app_id: w.app_id.clone(),
                        workspace_id,
                        active: w.focused,
                        urgent: false,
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
            date: self.date_text.clone(),
            cpu_percent: self.cpu_percent,
            ram_percent: self.ram_percent,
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
            media_has_player: self.media_playing
                || !self.media_title.is_empty()
                || !self.media_artist.is_empty(),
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
            notification_count: self.notification_history.len() as u32,
            do_not_disturb: self.notifications.dnd,
            keyboard_layout: self.keyboard_layout.clone(),
            caps_lock: self.caps_lock,
            num_lock: self.num_lock,
            scroll_lock: self.scroll_lock,
            privacy_mic: self.privacy_mic,
            privacy_camera: self.privacy_camera,
            privacy_screen: self.privacy_screen,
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
            absorbed_osd: self.absorbed_osd_snapshot(),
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

    pub(super) fn matching_bars_for_output(
        &self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> Vec<(usize, kaze_config::config_types::BarConfig)> {
        if self.settings.config.bars.is_empty() {
            return vec![(0, kaze_config::config_types::BarConfig::default())];
        }
        let Some(out_name) = output_name.filter(|n| !n.is_empty() && *n != "__primary__") else {
            return self
                .settings
                .config
                .bars
                .iter()
                .enumerate()
                .filter(|(idx, bar)| *idx == 0 || bar.enabled)
                .map(|(idx, bar)| (idx, bar.clone()))
                .collect();
        };
        let identity = Self::output_identity(out_name);
        let mut matched = Vec::new();
        for (idx, base) in self.settings.config.bars.iter().enumerate() {
            if idx > 0
                && !base.name.is_empty()
                && base.name != "default"
                && !base.name.eq_ignore_ascii_case(out_name)
                && self.output_sizes.contains_key(&base.name)
            {
                continue;
            }
            let resolved =
                ConfigService::resolve_bar_for_output(base, &identity, width as i32, height as i32);
            if idx == 0 || resolved.enabled {
                matched.push((idx, resolved));
            }
        }
        if matched.is_empty() {
            let base = &self.settings.config.bars[0];
            matched.push((
                0,
                ConfigService::resolve_bar_for_output(base, &identity, width as i32, height as i32),
            ));
        }
        matched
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
            .unwrap_or_default();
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
        let thickness = bar_cfg.thickness.clamp(28, 72) as u32;
        let margin_ends = bar_cfg
            .margin_ends
            .resolve(if matches!(bar_cfg.position.as_str(), "left" | "right") {
                output_h as i32
            } else {
                output_w as i32
            })
            .clamp(0, 512) as u32;
        if matches!(bar_cfg.position.as_str(), "left" | "right") {
            (
                thickness,
                output_h
                    .saturating_sub(margin_ends.saturating_mul(2))
                    .max(320),
            )
        } else {
            (
                output_w
                    .saturating_sub(margin_ends.saturating_mul(2))
                    .max(320),
                thickness,
            )
        }
    }

    pub(super) fn bar_cache_hit_and_render(
        &mut self,
        cache_key: &str,
        output_name: Option<&str>,
        bar_cfg: &kaze_config::config_types::BarConfig,
        width: u32,
        height: u32,
        hover_pos: Option<Point>,
    ) -> Scene {
        let size = if matches!(bar_cfg.position.as_str(), "left" | "right") {
            (width.max(24), height.max(320))
        } else {
            (width.max(320), height.max(24))
        };
        let snapshot = self.build_bar_snapshot_for_output(output_name);
        let widget_configs = &self.settings.config.widgets;
        let rebuild = match self.bar_caches.get(cache_key) {
            Some(entry) => {
                &entry.config != bar_cfg
                    || &entry.widget_configs != widget_configs
                    || entry.size != size
            }
            None => true,
        };
        if rebuild {
            let bar = build_configured_bar(bar_cfg, widget_configs, size.0, size.1);
            self.bar_caches.insert(
                cache_key.to_owned(),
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
            .get_mut(cache_key)
            .expect("cached bar entry inserted");
        entry.bar.set_motion(motion);
        let next_hovered = hover_pos.and_then(|pos| {
            entry
                .hits
                .iter()
                .rev()
                .find(|hit| hit.rect.contains(pos))
                .map(|hit| (hit.widget, hit.sub_item.clone()))
        });
        entry.hovered = next_hovered;
        render_cached_bar_entry(
            entry,
            &snapshot,
            &self.style,
            motion,
            &self.tray_meta,
            &self.icon_paths,
            self.live_mode,
        )
    }

    pub(super) fn bar_has_active_marquee(&self) -> bool {
        let has_active_text = !self.active_window_title.is_empty();
        let has_media_text = !self.media_title.is_empty() || !self.media_artist.is_empty();
        if !has_active_text && !has_media_text {
            return false;
        }
        self.bar_caches.values().any(|entry| {
            if !entry.has_marquee_overflow {
                return false;
            }
            let title_scroll_for = |w: &dyn kaze_shell_bar::widget::BarWidget| {
                entry
                    .widget_configs
                    .get(w.config_name())
                    .or_else(|| self.settings.config.widgets.get(w.config_name()))
                    .map_or("none", |cfg| cfg.get_string("title_scroll", "none"))
            };
            let widget_has_text = |w: &dyn kaze_shell_bar::widget::BarWidget| match w.widget_type()
            {
                "active_window" | "active-window" => has_active_text,
                "media" => has_media_text,
                _ => false,
            };
            let always_active = entry
                .bar
                .start
                .iter()
                .chain(entry.bar.center.iter())
                .chain(entry.bar.end.iter())
                .any(|w| widget_has_text(w.as_ref()) && title_scroll_for(w.as_ref()) == "always");
            let hover_active = entry.hovered.as_ref().is_some_and(|(idx, _)| {
                entry
                    .bar
                    .start
                    .iter()
                    .chain(entry.bar.center.iter())
                    .chain(entry.bar.end.iter())
                    .nth(*idx)
                    .is_some_and(|w| {
                        widget_has_text(w.as_ref()) && title_scroll_for(w.as_ref()) == "on_hover"
                    })
            });
            always_active || hover_active
        })
    }

    pub(super) fn trigger_bar_workspace_peek(&mut self) {
        let now_ms = self.motion_elapsed_ms();
        let mut keys: Vec<(String, u32, u32)> = Vec::new();
        if self.output_sizes.is_empty() {
            keys.push(("__primary__".to_owned(), self.monitor_w, self.monitor_h));
        } else {
            for (name, &(w, h)) in &self.output_sizes {
                keys.push((name.clone(), w, h));
            }
            if !self.output_sizes.contains_key("__primary__") {
                keys.push(("__primary__".to_owned(), self.monitor_w, self.monitor_h));
            }
        }
        let mut changed = false;
        for (out_key, ow, oh) in keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let bars = self.matching_bars_for_output(out_opt, ow, oh);
            if bars.iter().any(|(_, cfg)| {
                (cfg.auto_hide || cfg.smart_auto_hide) && cfg.show_on_workspace_switch
            }) && self
                .bar_auto_hide_by_output
                .entry(out_key)
                .or_default()
                .trigger_peek(now_ms, 1500)
            {
                changed = true;
            }
        }
        if changed {
            self.mark_bar_dirty();
        }
    }

    fn bar_auto_hide_policy_for_output(
        &self,
        out_opt: Option<&str>,
        ow: u32,
        oh: u32,
    ) -> Option<(bool, bool)> {
        let bars = self.matching_bars_for_output(out_opt, ow, oh);
        if bars.is_empty() {
            return None;
        }
        let smart_keep = self.output_smart_auto_hide_keep(out_opt);
        let any_auto = bars
            .iter()
            .any(|(_, cfg)| cfg.auto_hide || cfg.smart_auto_hide);
        let any_smart_keep = bars
            .iter()
            .any(|(_, cfg)| cfg.smart_auto_hide && smart_keep);
        Some((any_auto, any_smart_keep))
    }

    pub(super) fn has_bar_auto_hide_slide_animating(&self) -> bool {
        let now_ms = self.motion_elapsed_ms();
        let panel_or_menu_open = self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
            || self.bar_peek_forced;
        self.bar_auto_hide_by_output.iter().any(|(out_key, ctrl)| {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let (ow, oh) = out_opt
                .and_then(|n| self.output_sizes.get(n).copied())
                .unwrap_or((self.monitor_w, self.monitor_h));
            let Some((auto_hide, bar_smart_keep)) =
                self.bar_auto_hide_policy_for_output(out_opt, ow, oh)
            else {
                return false;
            };
            let target = ctrl.is_visible_at(now_ms, auto_hide, bar_smart_keep, panel_or_menu_open);
            auto_hide && ctrl.is_slide_animating(target)
        })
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
            let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, false);
            dock_auto && ctrl.is_slide_animating(target)
        })
    }

    pub(super) fn tick_auto_hide_slides(&mut self, now: Instant) {
        let dt_ms = self.last_auto_hide_tick.replace(now).map_or(16.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32() * 1000.0
        });
        let duration_ms = if self.motion.is_active_mode() {
            150.0 / self.motion.speed().clamp(0.5, 2.2)
        } else {
            0.0
        };
        let now_ms = self.motion_elapsed_ms();
        let panel_or_menu_open = self.panel_manager.active().is_some()
            || self.active_tray_menu.is_some()
            || self.bar_peek_forced;
        let mut bar_keys: Vec<String> = self.bar_auto_hide_by_output.keys().cloned().collect();
        for out in self.output_sizes.keys() {
            if !bar_keys.contains(out) {
                bar_keys.push(out.clone());
            }
        }
        if !bar_keys.iter().any(|k| k == "__primary__") {
            bar_keys.push("__primary__".to_owned());
        }
        let mut bar_sliding = false;
        for out_key in bar_keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let (ow, oh) = out_opt
                .and_then(|n| self.output_sizes.get(n).copied())
                .unwrap_or((self.monitor_w, self.monitor_h));
            let Some((auto_hide, bar_smart_keep)) =
                self.bar_auto_hide_policy_for_output(out_opt, ow, oh)
            else {
                continue;
            };
            if !auto_hide && !self.bar_auto_hide_by_output.contains_key(&out_key) {
                continue;
            }
            let (ticked, animating) = {
                let ctrl = self
                    .bar_auto_hide_by_output
                    .entry(out_key)
                    .or_insert_with(|| AutoHideController::new(!auto_hide));
                let target =
                    ctrl.is_visible_at(now_ms, auto_hide, bar_smart_keep, panel_or_menu_open);
                (
                    ctrl.tick_slide(target, dt_ms, duration_ms),
                    auto_hide && ctrl.is_slide_animating(target),
                )
            };
            if ticked {
                self.mark_bar_dirty();
            }
            if animating {
                bar_sliding = true;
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
            let (ticked, animating) = {
                let ctrl = self
                    .dock_auto_hide_by_output
                    .entry(out_key)
                    .or_insert_with(|| AutoHideController::new(!dock_auto));
                let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, false);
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
        let alerted: HashSet<&str> = self.workspace_alerts.iter().map(String::as_str).collect();
        self.workspaces
            .iter()
            .map(|ws| {
                let windows = self
                    .running_windows
                    .iter()
                    .filter(|w| w.workspace == ws.name || w.workspace == ws.id.to_string())
                    .map(|w| OverviewWindow {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        workspace: ws.id,
                    })
                    .collect();
                let urgent = alerted.contains(ws.name.as_str())
                    || alerted.contains(ws.id.to_string().as_str());
                OverviewWorkspace {
                    id: ws.id,
                    name: ws.name.clone(),
                    active: ws.active,
                    urgent,
                    windows,
                }
            })
            .collect()
    }

    pub(super) fn build_dock(&self) -> Dock {
        self.build_dock_for_output(None)
    }

    pub(super) fn build_dock_for_output(&self, output_key: Option<&str>) -> Dock {
        let dock_cfg = match output_key.filter(|k| !k.is_empty() && *k != "__primary__") {
            Some(out) => ConfigService::resolve_dock_for_output(
                &self.settings.config.dock,
                &Self::output_identity(out),
            ),
            None => self.settings.config.dock.clone(),
        };
        let window_matches_entry = |w: &LiveWindow, entry: &DesktopEntry| {
            w.app_id.eq_ignore_ascii_case(&entry.id)
                || w.app_id.eq_ignore_ascii_case(&entry.name)
                || (!entry.startup_wm_class.is_empty()
                    && w.app_id.eq_ignore_ascii_case(&entry.startup_wm_class))
                || w.title.eq_ignore_ascii_case(&entry.name)
        };
        let mut apps: Vec<DockApp> = if self.pinned_apps.is_empty() {
            self.desktop_entries
                .iter()
                .filter(|entry| !entry.no_display)
                .take(5)
                .map(|entry| {
                    let running = self
                        .running_windows
                        .iter()
                        .any(|w| window_matches_entry(w, entry));
                    DockApp {
                        id: entry.path.to_string_lossy().into_owned(),
                        title: entry.name.clone(),
                        running,
                        pinned: true,
                    }
                })
                .collect()
        } else {
            self.pinned_apps
                .iter()
                .filter_map(|pinned| {
                    self.desktop_entries
                        .iter()
                        .find(|entry| entry.id == *pinned || entry.name == *pinned)
                        .map(|entry| {
                            let running = self
                                .running_windows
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
                .collect()
        };
        if dock_cfg.show_running {
            let mut seen_ids: HashSet<String> = apps.iter().map(|a| a.id.clone()).collect();
            for win in &self.running_windows {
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
                for w in &self.running_windows {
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
                for w in &self.running_windows {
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
        let hover_pos = self.dock_hover_by_output.get(hover_key).copied();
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
            let (ptr_main, strength) = self.motion.dock_motion();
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
            .insert("__primary__".to_owned(), ctrl);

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
            .get("__primary__")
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
            .get("__primary__")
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
            .get("__primary__")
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

        state.bar_caches.insert(
            "__primary__:0".to_owned(),
            CachedBarEntry {
                config: bar_cfg,
                widget_configs: widgets,
                size: (1280, 38),
                bar,
                layout_cache: None,
                hits: Vec::new(),
                hovered: Some((built_idx, None)),
                has_marquee_overflow: true,
            },
        );
        assert!(state.bar_has_active_marquee());

        state
            .bar_caches
            .get_mut("__primary__:0")
            .expect("bar cache")
            .hovered = Some((0, None));
        assert!(!state.bar_has_active_marquee());

        let mut custom_media = WidgetConfig {
            r#type: "media".to_owned(),
            ..WidgetConfig::default()
        };
        custom_media.settings.insert(
            "title_scroll".to_owned(),
            WidgetSettingValue::String("always".to_owned()),
        );
        let mut custom_widgets = std::collections::BTreeMap::new();
        custom_widgets.insert("my_media".to_owned(), custom_media);
        let custom_bar_cfg = BarConfig {
            start_widgets: vec!["my_media".to_owned()],
            center_widgets: Vec::new(),
            end_widgets: Vec::new(),
            ..BarConfig::default()
        };
        let custom_bar = build_configured_bar(&custom_bar_cfg, &custom_widgets, 1280, 38);
        state.media_title = "Long Media Title".to_owned();
        state.bar_caches.clear();
        state.bar_caches.insert(
            "__primary__:0".to_owned(),
            CachedBarEntry {
                config: custom_bar_cfg,
                widget_configs: custom_widgets,
                size: (1280, 38),
                bar: custom_bar,
                layout_cache: None,
                hits: Vec::new(),
                hovered: None,
                has_marquee_overflow: true,
            },
        );
        assert!(state.bar_has_active_marquee());
    }
}
