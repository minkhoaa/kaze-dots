use super::*;

pub(super) const THEME_HUB_PRESETS: [(&str, &str, &str, &str, &str); 12] = [
    (
        "omarchy-rail",
        "Omarchy / Brutalist",
        "Angular & Minimal",
        "42px left rail, 0px flat",
        "",
    ),
    (
        "swiss-grid",
        "Swiss Grid",
        "Angular & Minimal",
        "Warm paper light, 1px grid",
        "Palette",
    ),
    (
        "corner-hud",
        "Corner HUD",
        "Angular & Minimal",
        "2 corner pods, open center",
        "",
    ),
    (
        "ghost-zero",
        "Ghost / Zero-Bar",
        "Angular & Minimal",
        "Auto-hide bar, 100% canvas",
        "",
    ),
    (
        "dynamic-island",
        "Dynamic Island",
        "Dynamic & Modern",
        "3-cluster floating pills",
        "Default",
    ),
    (
        "hardware-notch",
        "Hardware Notch",
        "Dynamic & Modern",
        "Flush top center notch",
        "",
    ),
    (
        "glass-studio",
        "Glass Studio",
        "Dynamic & Modern",
        "Frosted bar & floating dock",
        "",
    ),
    (
        "floating-rail",
        "Floating Rail",
        "Dynamic & Modern",
        "Detached rounded left rail",
        "",
    ),
    (
        "caelestia",
        "Caelestia Shell",
        "Dynamic & Modern",
        "M3 screen frame, left bar & pills",
        "",
    ),
    (
        "tui-hacker",
        "TUI / Hacker",
        "Retro & Editorial",
        "CRT phosphor terminal bar",
        "Palette",
    ),
    (
        "retro-90s",
        "Retro 90s",
        "Retro & Editorial",
        "Classic silver taskbar",
        "Palette",
    ),
    (
        "cinema-frame",
        "Cinema Frame",
        "Retro & Editorial",
        "Letterbox widescreen bars",
        "",
    ),
];

impl ShellGuiState {
    pub(super) fn populate_theme_hub(&mut self) {
        let cfg_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        if let Some(ref cfg) = cfg_home {
            if let Ok(raw) = fs::read_to_string(cfg.join("kaze").join("style")) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    self.theme_hub_active_style = trimmed.to_owned();
                }
            }
        }
        let dark = self.effective_theme_mode_dark();
        let to_rgb = |c: kaze_theme::color::RgbaColor| [c.r, c.g, c.b];
        let mut palettes: Vec<(String, String, String, [[f32; 3]; 6])> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for builtin in kaze_theme::builtin_palettes::builtin_palettes() {
            let fixed = if dark {
                &builtin.dark.palette
            } else {
                &builtin.light.palette
            };
            let swatches = [
                to_rgb(fixed.surface),
                to_rgb(fixed.surface_container),
                to_rgb(fixed.primary),
                to_rgb(fixed.secondary),
                to_rgb(fixed.tertiary),
                to_rgb(fixed.error),
            ];
            seen.insert(builtin.name.to_ascii_lowercase());
            palettes.push((
                builtin.name.to_owned(),
                builtin.name.to_owned(),
                "Built-in".to_owned(),
                swatches,
            ));
        }
        if let Some(ref cfg) = cfg_home {
            let dir = cfg.join("kaze-shell").join("palettes");
            if let Ok(entries) = fs::read_dir(dir) {
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
                    .collect();
                files.sort();
                for path in files {
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if seen.contains(&stem.to_ascii_lowercase()) {
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(&path) else {
                        continue;
                    };
                    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                        continue;
                    };
                    let mode_obj = val
                        .get(if dark { "dark" } else { "light" })
                        .or_else(|| val.get("dark"))
                        .unwrap_or(&val);
                    let swatches = [
                        json_hex_rgb(mode_obj, &["surface", "mSurface"], [0.12, 0.12, 0.16]),
                        json_hex_rgb(
                            mode_obj,
                            &["surface_container", "mSurfaceVariant"],
                            [0.18, 0.18, 0.24],
                        ),
                        json_hex_rgb(mode_obj, &["primary", "mPrimary"], [0.5, 0.62, 0.85]),
                        json_hex_rgb(mode_obj, &["secondary", "mSecondary"], [0.58, 0.5, 0.72]),
                        json_hex_rgb(mode_obj, &["tertiary", "mTertiary"], [0.46, 0.58, 0.42]),
                        json_hex_rgb(mode_obj, &["error", "mError"], [0.85, 0.35, 0.38]),
                    ];
                    seen.insert(stem.to_ascii_lowercase());
                    palettes.push((
                        stem.to_owned(),
                        stem.to_owned(),
                        "Custom".to_owned(),
                        swatches,
                    ));
                }
            }
        }
        let live_pal = kaze_ui::Palette::from_theme_style(&self.style);
        let role_rgb = |role: kaze_ui::ColorRole| {
            let c = kaze_ui::kit_controls::ControlPalette(&live_pal).color(role);
            [c.r, c.g, c.b]
        };
        let active_swatches = [
            role_rgb(kaze_ui::ColorRole::Surface),
            role_rgb(kaze_ui::ColorRole::SurfaceContainer),
            role_rgb(kaze_ui::ColorRole::Primary),
            role_rgb(kaze_ui::ColorRole::Secondary),
            role_rgb(kaze_ui::ColorRole::Tertiary),
            role_rgb(kaze_ui::ColorRole::Error),
        ];
        palettes.push((
            "wallpaper".to_owned(),
            "Wallpaper M3".to_owned(),
            "Material 3".to_owned(),
            active_swatches,
        ));
        self.theme_hub_palettes = palettes;
    }

    pub(super) fn vm_settings_selected(&self) -> bool {
        matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "settings")
            && self.active_settings_page_index() == parity_session::SETTINGS_VM_TAB
    }

    pub(super) fn vm_settings_visible(&self) -> bool {
        self.vm_settings_selected()
            && self.settings_subview == 0
            && self.settings.query().trim().is_empty()
    }

    pub(super) fn settings_owns_vm_keyboard(&self) -> bool {
        self.vm_settings_visible() && (self.settings_focus.is_some() || self.settings_menu_open)
    }

    pub(super) fn vm_hub_open(&self) -> bool {
        self.vm_settings_selected()
            || matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "vm")
    }

    pub(super) fn clear_vm_hub(&mut self) {
        self.vm_hub_load_gen = self.vm_hub_load_gen.wrapping_add(1);
        self.reset_vm_hub_snapshots();
        self.vm_hub_scroll = 0.0;
        self.vm_hub_status.clear();
        self.vm_hub_armed_delete = None;
        self.vm_hub_name_input.set_value("");
        self.vm_hub_name_input.set_preedit("");
        self.vm_hub_items.clear();
    }

    pub(super) fn apply_vm_hub_snapshot(
        &mut self,
        cli_ok: bool,
        kvm_ready: bool,
        items: Vec<crate::live_features::VmLauncherEntry>,
    ) {
        self.vm_hub_kvm_ready = kvm_ready;
        self.vm_hub_cli_available = cli_ok;
        let mut running_names: Vec<String> = items
            .iter()
            .filter(|v| v.state == "running")
            .map(|v| v.name.clone())
            .collect();
        running_names.sort();
        self.vm_running_count = running_names.len() as u32;
        self.vm_status_detail = running_names.join(",");
        self.vm_hub_items = items;
        if self.vm_hub_snaps_vm.as_deref().is_some_and(|name| {
            !self
                .vm_hub_items
                .iter()
                .any(|v| v.name == name && v.state != "running")
        }) {
            self.reset_vm_hub_snapshots();
        }
        let max = self.vm_hub_max_scroll();
        self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
        if self.vm_hub_status == "Refreshing..." {
            self.vm_hub_status.clear();
        }
        self.mark_bar_dirty();
        if self.vm_hub_open() {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn populate_keybinds(&mut self) {
        self.keybinds_load_gen = self.keybinds_load_gen.wrapping_add(1);
        let generation = self.keybinds_load_gen;
        if !self.live_mode {
            let items = load_keybinds_items();
            if !items.is_empty() {
                self.keybinds_items = items;
                self.sync_keybinds_selection();
            }
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-keybinds-load".to_owned())
            .spawn(move || {
                let items = load_keybinds_items();
                let _ = tx.send(CaptureJobResult::KeybindsLoaded { generation, items });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    pub(super) fn populate_vm_hub(&mut self) {
        self.vm_hub_load_gen = self.vm_hub_load_gen.wrapping_add(1);
        let generation = self.vm_hub_load_gen;
        if !self.live_mode {
            let kvm_ready = Path::new("/dev/kvm").exists();
            let (cli_ok, items) = crate::live_features::query_kaze_vm_list();
            self.apply_vm_hub_snapshot(cli_ok, kvm_ready, items);
            return;
        }
        if self.vm_hub_status.is_empty() {
            self.vm_hub_status = "Refreshing...".to_owned();
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-list".to_owned())
            .spawn(move || {
                let kvm_ready = Path::new("/dev/kvm").exists();
                let (cli_available, items) = crate::live_features::query_kaze_vm_list();
                let _ = tx.send(CaptureJobResult::VmHubLoaded {
                    generation,
                    cli_available,
                    kvm_ready,
                    items,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    pub(super) fn reset_vm_hub_snapshots(&mut self) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        self.vm_hub_snaps_vm = None;
        self.vm_hub_snaps_loading = false;
        self.vm_hub_snaps.clear();
        self.vm_hub_armed_snap_delete = None;
    }

    pub(super) fn spawn_vm_snapshots_load(&mut self, vm_name: String) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        let generation = self.vm_hub_snaps_gen;
        self.vm_hub_snaps_vm = Some(vm_name.clone());
        self.vm_hub_snaps_loading = true;
        self.vm_hub_snaps.clear();
        self.vm_hub_armed_snap_delete = None;
        self.vm_hub_status = format!("Loading snapshots for {vm_name}...");
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-snaps".to_owned())
            .spawn(move || {
                let result = crate::live_features::query_kaze_vm_snapshots(&vm_name);
                let _ = tx.send(CaptureJobResult::VmSnapshotsLoaded {
                    generation,
                    vm_name,
                    result,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    pub(super) fn spawn_vm_snapshot_op(
        &mut self,
        action: &'static str,
        vm_name: String,
        tag: String,
    ) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        let generation = self.vm_hub_snaps_gen;
        self.vm_hub_snaps_vm = Some(vm_name.clone());
        self.vm_hub_snaps_loading = true;
        self.vm_hub_armed_snap_delete = None;
        self.vm_hub_status = match action {
            "save" => format!("Saving snapshot {tag}..."),
            "restore" => format!("Restoring snapshot {tag}..."),
            "rm" => format!("Deleting snapshot {tag}..."),
            _ => format!("Updating snapshot {tag}..."),
        };
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-snap-op".to_owned())
            .spawn(move || {
                let result = crate::live_features::run_kaze_vm_snapshot_op(action, &vm_name, &tag)
                    .and_then(|()| crate::live_features::query_kaze_vm_snapshots(&vm_name));
                let _ = tx.send(CaptureJobResult::VmSnapshotOpDone {
                    generation,
                    vm_name,
                    action: action.to_owned(),
                    tag,
                    result,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    pub(super) fn vm_hub_max_scroll(&self) -> f32 {
        let (panel_w, panel_h, scale) = if self.vm_settings_selected() {
            let (w, h) = self.settings_window_dims();
            let rect = parity_session::settings_body_rect(w, h);
            (rect.width, rect.height, 1.0)
        } else {
            let scale = self.settings.config.accessibility.ui_scale.max(1.0);
            (
                (820.0 * scale).min(1040.0),
                (580.0 * scale).min(640.0),
                scale,
            )
        };
        let layout = extras::VmHubLayout::new(panel_w, scale);
        let px = |n: f32| n * scale;
        let pad = px(14.0);
        let gap = px(8.0);
        let toolbar = px(32.0);
        let sub_h = px(20.0);
        let footer_h = px(20.0);
        let body_top = pad + toolbar + px(4.0) + sub_h + gap;
        let body_bottom = panel_h - pad - footer_h - px(6.0);
        match self.vm_hub_tab {
            extras::VmHubTab::Instances => {
                let body_h = (body_bottom - body_top).max(1.0);
                let expanded = self.vm_hub_snaps_vm.as_deref().and_then(|vm_name| {
                    self.vm_hub_items
                        .iter()
                        .any(|item| item.state != "running" && item.name == vm_name)
                        .then_some((self.vm_hub_snaps_loading, self.vm_hub_snaps.len()))
                });
                let extent = layout.instances_extent(self.vm_hub_items.len(), expanded, scale);
                (extent - body_h).max(0.0)
            }
            extras::VmHubTab::Create => {
                let search_h = px(38.0);
                let preset_h = if self.vm_settings_selected() {
                    let cfg = &self.settings.config;
                    layout.settings_preset_height(
                        panel_w,
                        parity_session::control_theme_from_config(cfg).font_scale,
                        &cfg.shell.font_family,
                    )
                } else {
                    px(32.0)
                };
                let grid_y = body_top + search_h + gap + preset_h + gap;
                let body_h = (body_bottom - grid_y).max(1.0);
                let extent = layout.create_extent(extras::DEFAULT_VM_DISTROS.len(), scale);
                (extent - body_h).max(0.0)
            }
        }
    }

    pub(super) fn theme_hub_presets(&self) -> Vec<extras::ThemeHubPreset<'_>> {
        THEME_HUB_PRESETS
            .iter()
            .map(
                |&(id, title, category, summary, badge)| extras::ThemeHubPreset {
                    id,
                    title,
                    category,
                    summary,
                    badge,
                    active: self.theme_hub_active_style == id,
                },
            )
            .collect()
    }

    pub(super) fn theme_hub_palettes_view(
        &self,
        active_palette: &str,
    ) -> Vec<extras::ThemeHubPalette<'_>> {
        self.theme_hub_palettes
            .iter()
            .map(|(id, name, kind, colors)| extras::ThemeHubPalette {
                id: id.as_str(),
                name: name.as_str(),
                kind: kind.as_str(),
                colors: *colors,
                active: id.eq_ignore_ascii_case(active_palette),
            })
            .collect()
    }

    pub(super) fn theme_hub_filtered_count(&self) -> usize {
        let query = self.theme_hub_input.value();
        match self.theme_hub_tab {
            extras::ThemeHubTab::Styles => {
                let presets = self.theme_hub_presets();
                extras::theme_hub_filtered_preset_indices(&presets, query).len()
            }
            extras::ThemeHubTab::Palettes => {
                let palettes = self.theme_hub_palettes_view("");
                extras::theme_hub_filtered_palette_indices(&palettes, query).len()
            }
        }
    }

    fn theme_hub_body_height(&self) -> f32 {
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let panel_h = px(600.0).min(640.0);
        let pad = px(14.0);
        let gap = px(8.0);
        let toolbar = px(32.0);
        let sub_h = px(20.0);
        let search_h = px(32.0);
        let footer_h = px(20.0);
        (panel_h
            - 2.0 * pad
            - toolbar
            - px(4.0)
            - sub_h
            - px(6.0)
            - search_h
            - gap
            - footer_h
            - px(6.0))
        .max(1.0)
    }

    pub(super) fn theme_hub_sync_scroll_to_selection(&mut self) {
        let Some(pos) = self.theme_hub_selected else {
            return;
        };
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let body_h = self.theme_hub_body_height();
        let (card_h, row_gap) = match self.theme_hub_tab {
            extras::ThemeHubTab::Styles => (px(152.0), px(12.0)),
            extras::ThemeHubTab::Palettes => (px(86.0), px(10.0)),
        };
        let row = pos / 2;
        let top = row as f32 * (card_h + row_gap);
        let bottom = top + card_h;
        let max = self.theme_hub_max_scroll();
        if top < self.theme_hub_scroll {
            self.theme_hub_scroll = top.clamp(0.0, max);
        } else if bottom > self.theme_hub_scroll + body_h {
            self.theme_hub_scroll = (bottom - body_h).clamp(0.0, max);
        }
    }

    pub(super) fn apply_theme_hub_style(&mut self, style_id: &str) -> bool {
        if style_id.is_empty()
            || !style_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return false;
        }
        self.theme_hub_active_style = style_id.to_owned();
        if self.live_mode && !cfg!(test) {
            let cmd = format!("kaze-style {style_id}");
            let _ = crate::live_features::spawn_detached_shell_command(&cmd);
        }
        true
    }

    pub(super) fn apply_theme_hub_palette(&mut self, pal_id: &str) -> bool {
        if pal_id.is_empty()
            || !pal_id
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        {
            return false;
        }
        if pal_id.eq_ignore_ascii_case("wallpaper") {
            self.settings.config.theme.source = kaze_config::config_types::PaletteSource::Wallpaper;
        } else if kaze_theme::builtin_palettes::find_builtin_palette(pal_id).is_some() {
            self.settings.config.theme.source = kaze_config::config_types::PaletteSource::Builtin;
            self.settings.config.theme.builtin_palette = pal_id.to_owned();
            self.settings.config.theme.custom_palette.clear();
        } else {
            self.settings.config.theme.source = kaze_config::config_types::PaletteSource::Custom;
            self.settings.config.theme.custom_palette = pal_id.to_owned();
        }
        if self.live_mode && !cfg!(test) {
            let cmd = format!("kaze-style --theme '{pal_id}'");
            let _ = crate::live_features::spawn_detached_shell_command(&cmd);
        }
        true
    }

    pub(super) fn theme_hub_max_scroll(&self) -> f32 {
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let body_h = self.theme_hub_body_height();
        let count = self.theme_hub_filtered_count();
        let extent = match self.theme_hub_tab {
            extras::ThemeHubTab::Styles => {
                let rows = count.div_ceil(2);
                let card_h = px(152.0);
                let col_gap = px(12.0);
                rows as f32 * card_h + rows.saturating_sub(1) as f32 * col_gap
            }
            extras::ThemeHubTab::Palettes => {
                let rows = count.div_ceil(2);
                let card_h = px(86.0);
                let row_gap = px(10.0);
                rows as f32 * card_h + rows.saturating_sub(1) as f32 * row_gap
            }
        };
        (extent - body_h).max(0.0)
    }

    pub(super) fn keybinds_as_items(&self) -> Vec<extras::KeybindItem<'_>> {
        self.keybinds_items
            .iter()
            .map(|(group, chord, desc)| extras::KeybindItem {
                group: group.as_str(),
                chord: chord.as_str(),
                desc: desc.as_str(),
            })
            .collect()
    }

    pub(super) fn keybinds_filtered_indices(&self) -> Vec<usize> {
        let items = self.keybinds_as_items();
        extras::keybinds_filtered_indices(
            &items,
            self.keybinds_input.value(),
            self.keybinds_group.as_deref(),
        )
    }

    pub(super) fn sync_keybinds_selection(&mut self) {
        let filtered = self.keybinds_filtered_indices();
        if let Some(sel) = self.keybinds_selected {
            if filtered.contains(&sel) {
                self.keybinds_scroll = self.keybinds_scroll_for(Some(sel)).offset();
                return;
            }
        }
        self.keybinds_selected = filtered.first().copied();
    }

    pub(super) fn copy_keybind_chord(&mut self, orig_idx: usize) {
        let Some((_, chord, _)) = self.keybinds_items.get(orig_idx).cloned() else {
            return;
        };
        self.keybinds_selected = Some(orig_idx);
        self.enqueue_copy_text(chord.clone());
        if !self.clipboard_paused
            && self
                .clipboard
                .entries
                .first()
                .is_none_or(|top| top.text != chord)
        {
            self.push_clipboard_text_entry(chord.clone());
        }
        self.keybinds_status = format!("Copied: {chord}");
        self.push_transient_notification(
            0x4B5A_0114,
            "Kaze Keybinds".to_owned(),
            "Shortcut copied".to_owned(),
            chord,
            Duration::from_secs(3),
        );
        self.dirty = true;
        self.mark_panel_dirty();
    }

    pub(super) fn keybinds_scroll_for(&self, selected_index: Option<usize>) -> ScrollState {
        let style =
            parity_bridge::extra_style(parity_bridge::detached_panel_style(&self.settings.config));
        extras::keybinds_scroll_state(
            &style,
            &extras::KeybindsState {
                items: &self.keybinds_as_items(),
                query: self.keybinds_input.value(),
                active_group: self.keybinds_group.as_deref(),
                selected_index,
                scroll_offset: self.keybinds_scroll,
                ..Default::default()
            },
        )
    }

    pub(super) fn keybinds_max_scroll(&self) -> f32 {
        self.keybinds_scroll_for(None).max_offset()
    }
}

pub(super) fn parse_keybind_list_line(line: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let group = trimmed[1..close].trim().to_owned();
    let rest = trimmed[close + 1..].trim_start();
    let split_at = rest.find("  ")?;
    let chord = rest[..split_at].trim().to_owned();
    let desc = rest[split_at..].trim().to_owned();
    if group.is_empty() || chord.is_empty() || desc.is_empty() {
        return None;
    }
    Some((group, chord, desc))
}

pub(super) fn is_valid_vm_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub(super) fn is_valid_snapshot_name(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || bytes[0] == b'-' {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
}

pub(super) fn is_supported_vm_distro(distro: &str) -> bool {
    matches!(distro, "alpine" | "arch" | "debian" | "ubuntu" | "fedora")
}

pub(super) fn load_keybinds_items() -> Vec<(String, String, String)> {
    let mut bins: Vec<PathBuf> = vec![PathBuf::from("kaze-keys")];
    if let Some(home) = std::env::var_os("HOME") {
        bins.push(PathBuf::from(home).join(".local/bin/kaze-keys"));
    }
    for bin in bins {
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--list");
        if let Ok(out) =
            crate::live_features::command_output_bounded(&mut cmd, Duration::from_millis(800))
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let items: Vec<(String, String, String)> =
                    stdout.lines().filter_map(parse_keybind_list_line).collect();
                if !items.is_empty() {
                    return items;
                }
            }
        }
    }
    Vec::new()
}
