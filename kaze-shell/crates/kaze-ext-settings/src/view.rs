use super::{
    fields::{local, Caption, Field, PAGES},
    SettingsView,
};
use kaze_core::{
    surface::{TextAlign, SETTINGS_SURFACE},
    AppState, Color, HitTarget, KeyboardMode, Locale, PaintCmd, Rect, SurfaceSpec, TextInputState,
};
use toml::Value;

struct Ui {
    spec: SurfaceSpec,
    accent: Color,
    on_accent: Color,
    fg: Color,
    muted: Color,
    panel: Color,
    row: Color,
    border: Color,
    error: Color,
    locale: Locale,
    font_scale: f32,
}

impl Ui {
    fn new(view: &SettingsView, state: &AppState) -> Self {
        let colors = state.palette.for_mode(state.theme_mode);
        Self {
            spec: SurfaceSpec {
                id: SETTINGS_SURFACE.into(),
                namespace: SETTINGS_SURFACE.into(),
                output: None,
                layer: Default::default(),
                keyboard_interactivity: KeyboardMode::OnDemand,
                anchor: kaze_core::Anchor::empty(),
                exclusive_zone: 0,
                width: view.width,
                height: view.height,
                margin: Default::default(),
                corner_radius: 0.0,
                background: colors.surface_color(),
                border_color: Color::TRANSPARENT,
                border_width: 0.0,
                commands: Vec::new(),
                hit_targets: Vec::new(),
                animating: false,
                input_regions: None,
                ime_cursor_rect: None,
                track_pointer_motion: false,
            },
            accent: colors.primary_color(),
            on_accent: colors.on_primary_color(),
            fg: colors.on_surface_color(),
            muted: colors.on_surface_variant_color(),
            panel: colors.surface_container_color(),
            row: colors.surface_variant_color(),
            border: colors.outline_variant_color(),
            error: colors.error_color(),
            locale: state.locale,
            font_scale: state.effective_font_scale,
        }
    }

    fn translate(&self, label: Caption) -> &'static str {
        local(self.locale, label)
    }

    fn rect(&mut self, rect: Rect, color: Color, radius: f32) {
        self.spec.commands.push(PaintCmd::RoundedRect {
            rect,
            radius,
            fill: Some(color),
            stroke: None,
            stroke_width: 0.0,
        });
    }

    fn text(
        &mut self,
        rect: Rect,
        text: impl Into<String>,
        color: Color,
        size: f32,
        bold: bool,
        align: TextAlign,
    ) {
        let mut text = text.into();
        // Keep the common ASCII-only settings view on the same cheap path as the bar.
        if text.is_ascii() {
            let max = (rect.w / (size * self.font_scale * 0.70)).floor() as usize;
            if text.len() > max {
                text.truncate(max.saturating_sub(3));
                if max >= 3 {
                    text.push_str("...");
                }
            }
            self.spec.commands.push(PaintCmd::Text {
                rect,
                text,
                color,
                size,
                bold,
                align,
            });
        } else {
            self.spec.commands.push(PaintCmd::RichText {
                rect,
                text,
                color,
                size,
                bold,
                align,
                max_lines: 1,
            });
        }
    }

    fn hit(&mut self, rect: Rect, id: impl Into<String>) {
        self.spec.hit_targets.push(HitTarget {
            rect,
            id: id.into(),
        });
    }

    fn button(&mut self, rect: Rect, id: impl Into<String>, text: impl Into<String>, active: bool) {
        let (bg, fg) = if active {
            (self.accent, self.on_accent)
        } else {
            (self.row, self.fg)
        };
        self.rect(rect, bg, 7.0);
        self.text(
            Rect::new(rect.x + 4.0, rect.y, rect.w - 8.0, rect.h),
            text,
            fg,
            12.5,
            active,
            TextAlign::Center,
        );
        self.hit(rect, id);
    }

    fn input(&mut self, rect: Rect, input: &TextInputState, placeholder: Caption, focused: bool) {
        self.rect(rect, self.panel, 8.0);
        let area = Rect::new(rect.x + 10.0, rect.y, rect.w - 20.0, rect.h);
        if focused {
            self.spec.ime_cursor_rect = Some(Rect::new(area.x, rect.y + rect.h, area.w, 1.0));
        }
        if input.text.is_empty() && input.preedit.is_empty() {
            self.text(
                area,
                self.translate(placeholder),
                self.muted,
                14.0,
                false,
                TextAlign::Left,
            );
            return;
        }
        self.spec.commands.push(PaintCmd::TextInputField {
            rect: area,
            text: input.text.clone(),
            preedit: input.preedit.clone(),
            cursor_byte: input.cursor,
            selection: focused.then(|| input.selection_range()).flatten(),
            placeholder: self.translate(placeholder).into(),
            password_mode: false,
            color: self.fg,
            preedit_color: self.accent,
            selection_color: self.accent.with_opacity(0.45),
            placeholder_color: self.muted,
            size: 14.0,
        });
    }

    fn field(&mut self, rect: Rect, index: usize, field: &Field, value: &Value, result: bool) {
        self.rect(rect, self.panel, 8.0);
        let left = rect.x + 11.0;
        let button_width = 74.0 * self.font_scale.max(1.0);
        let label_width = if result {
            rect.w - button_width - 26.0
        } else {
            rect.w * 0.40
        };
        self.text(
            Rect::new(left, rect.y + 1.0, label_width, rect.h * 0.54),
            field.title(self.locale),
            self.fg,
            14.0,
            true,
            TextAlign::Left,
        );
        self.text(
            Rect::new(left, rect.y + rect.h * 0.50, label_width, rect.h * 0.45),
            field.key.join(" / "),
            self.muted,
            11.0,
            false,
            TextAlign::Left,
        );
        let row_y = rect.y + (rect.h - 34.0) * 0.5;
        self.button(
            Rect::new(
                rect.x + rect.w - button_width - 9.0,
                row_y,
                button_width,
                34.0,
            ),
            format!("settings:reset:{index}"),
            self.translate(("Reset", "Đặt lại")),
            false,
        );
        if result {
            self.hit(rect, format!("settings:field:{index}"));
            return;
        }
        let control_width = (rect.w * 0.56 - button_width - 13.0).max(30.0);
        let control_x = rect.x + rect.w - button_width - control_width - 17.0;
        let control = Rect::new(control_x, row_y, control_width, 34.0);
        if let Some((min, max, _)) = field.slider() {
            let number = value
                .as_float()
                .or_else(|| value.as_integer().map(|n| n as f64))
                .unwrap_or(min);
            let track = Rect::new(control.x + 3.0, control.y + 20.0, control.w - 6.0, 4.0);
            let position = ((number - min) / (max - min)).clamp(0.0, 1.0) as f32;
            let dx = track.w * position;
            self.rect(track, self.border, 2.0);
            self.rect(
                Rect::new(track.x, track.y, dx.max(1.0), track.h),
                self.accent,
                2.0,
            );
            self.spec.commands.push(PaintCmd::Circle {
                cx: track.x + dx,
                cy: track.y + 2.0,
                radius: 6.0,
                fill: self.accent,
            });
            self.text(
                Rect::new(control.x, control.y - 3.0, control.w, 16.0),
                format!("{number:.2}"),
                self.muted,
                11.0,
                false,
                TextAlign::Center,
            );
            self.hit(control, format!("settings:slider:{index}"));
        } else {
            let summary = match value {
                Value::Boolean(true) => self.translate(("On", "Bật")).into(),
                Value::Boolean(false) => self.translate(("Off", "Tắt")).into(),
                Value::Array(values) => format!("{}  >", values.len()),
                Value::String(text) if text.is_empty() => self
                    .translate(("Auto / unset", "Tự động / chưa đặt"))
                    .into(),
                Value::String(text) => text.clone(),
                value => value.to_string(),
            };
            self.button(
                control,
                format!("settings:field:{index}"),
                summary,
                value.as_bool() == Some(true),
            );
        }
    }
}

impl SettingsView {
    pub(super) fn draw(&mut self, state: &AppState) {
        let mut ui = Ui::new(self, state);
        let w = self.width as f32;
        let h = self.height as f32;
        let side = (w * 0.245).clamp(166.0, 246.0);
        let x = side + 17.0;
        let content_w = (w - x - 16.0).max(200.0);
        let searching = !self.query.text.trim().is_empty();
        ui.rect(Rect::new(0.0, 0.0, side, h), ui.panel, 0.0);
        ui.text(
            Rect::new(18.0, 12.0, side - 30.0, 43.0),
            ui.translate(("Kaze Settings", "Cài đặt Kaze")),
            ui.fg,
            22.0,
            true,
            TextAlign::Left,
        );
        let nav_h = ((h - 75.0) / PAGES.len() as f32).clamp(23.0, 43.0);
        for (index, page) in PAGES.iter().enumerate() {
            let selected = index == self.page && !searching;
            let r = Rect::new(9.0, 60.0 + index as f32 * nav_h, side - 18.0, nav_h - 3.0);
            if selected {
                ui.rect(r, ui.accent, 7.0);
            }
            ui.text(
                Rect::new(r.x + 9.0, r.y, r.w - 18.0, r.h),
                ui.translate(page.title),
                if selected { ui.on_accent } else { ui.fg },
                12.5,
                selected,
                TextAlign::Left,
            );
            ui.hit(r, format!("settings:page:{index}"));
        }
        let search = Rect::new(x, 15.0, (content_w - 175.0).max(100.0), 36.0);
        ui.input(
            search,
            &self.query,
            ("Search settings (Ctrl+F)", "Tìm cài đặt (Ctrl+F)"),
            self.search && self.edit.is_none(),
        );
        ui.hit(search, "settings:search");
        if self.can_undo || self.pending.is_some() {
            ui.button(
                Rect::new(w - 176.0, 15.0, 114.0, 36.0),
                "settings:undo",
                ui.translate(("Undo last change", "Hoàn tác")),
                false,
            );
        }
        ui.button(
            Rect::new(w - 53.0, 15.0, 36.0, 36.0),
            "settings:close",
            "X",
            false,
        );
        let page = &PAGES[self.page];
        let title = if self.show_images {
            ui.translate(("Wallpaper library", "Thư viện hình nền"))
                .into()
        } else if self.show_plugins {
            ui.translate(("Plugin Manager", "Quản lý plugin")).into()
        } else if self.details {
            ui.translate(("Warnings and diagnostics", "Cảnh báo và chẩn đoán"))
                .into()
        } else if let Some(items) = &self.items {
            items.field.title(ui.locale)
        } else if searching {
            ui.translate(("Search results", "Kết quả tìm kiếm")).into()
        } else if self.focus.is_empty() {
            ui.translate(page.title).into()
        } else {
            format!("{} / {}", ui.translate(page.title), self.focus.join(" / "))
        };
        ui.text(
            Rect::new(x, 59.0, content_w - 5.0, 36.0),
            title,
            ui.fg,
            20.0,
            true,
            TextAlign::Left,
        );
        let mut y = 102.0;
        if let Some(error) = &self.error {
            ui.rect(
                Rect::new(x, y, content_w, 30.0),
                ui.error.with_opacity(0.13),
                5.0,
            );
            ui.text(
                Rect::new(x + 8.0, y, content_w - 16.0, 30.0),
                error,
                ui.error,
                12.0,
                false,
                TextAlign::Left,
            );
            y += 36.0;
        }
        let detail = !self.focus.is_empty()
            || self.show_images
            || self.show_plugins
            || self.items.is_some()
            || self.details;
        if !searching && detail {
            ui.button(
                Rect::new(x, y, 91.0, 32.0),
                "settings:back",
                ui.translate(("< Back", "< Quay lại")),
                false,
            );
            if self
                .items
                .as_ref()
                .is_some_and(|items| items.choices.is_empty())
                && self.edit.is_none()
            {
                ui.button(
                    Rect::new(x + 100.0, y, 108.0, 32.0),
                    "settings:list-add",
                    ui.translate(("+ Add item", "+ Thêm mục")),
                    true,
                );
            }
            y += 40.0;
        }
        if !searching
            && self.items.is_none()
            && !self.show_images
            && !self.show_plugins
            && !self.details
            && self.edit.is_none()
            && self.focus.is_empty()
        {
            let actions: &[(&str, Caption)] = match page.id {
                "wallpaper" => &[
                    ("settings:library", ("Browse wallpapers", "Chọn hình nền")),
                    (
                        "settings:overview",
                        ("Toggle backdrop", "Bật/tắt phông nền"),
                    ),
                ],
                "canvas" => &[(
                    "settings:canvas",
                    ("Toggle edit mode", "Bật/tắt sửa bố cục"),
                )],
                "display" => &[("settings:display", ("Manage displays", "Quản lý màn hình"))],
                "services" => &[(
                    "settings:calendar",
                    ("Test calendar sync", "Thử đồng bộ lịch"),
                )],
                "idle" => &[("settings:session", ("Session menu", "Tùy chọn phiên"))],
                "system" => &[
                    ("settings:plugins", ("Plugin Manager", "Quản lý plugin")),
                    ("settings:greeter", ("Sync greeter", "Đồng bộ đăng nhập")),
                    ("settings:details", ("Diagnostics", "Chẩn đoán")),
                ],
                _ => &[],
            };
            for (index, (id, title)) in actions.iter().enumerate() {
                let button_w = (content_w / actions.len() as f32).min(154.0);
                ui.button(
                    Rect::new(x + index as f32 * button_w, y, button_w - 8.0, 32.0),
                    *id,
                    ui.translate(*title),
                    false,
                );
            }
            if !actions.is_empty() {
                y += 40.0;
            }
            if page.id == "idle" && state.power_profile.available {
                let profiles = &state.power_profile.available_profiles;
                let button_w = (content_w / profiles.len().max(1) as f32).min(140.0);
                for (i, profile) in profiles.iter().enumerate() {
                    ui.button(
                        Rect::new(x + i as f32 * button_w, y, button_w - 4.0, 32.0),
                        format!("settings:power:{i}"),
                        profile,
                        *profile == state.power_profile.active,
                    );
                }
                y += 39.0;
            }
            if page.id == "canvas" && !state.outputs.is_empty() {
                let monitors = state
                    .outputs
                    .keys()
                    .filter(|name| *name != "kaze-share")
                    .map(|name| state.monitor_id(name))
                    .collect::<Vec<_>>()
                    .join(" · ");
                ui.text(
                    Rect::new(x, y, content_w, 24.0),
                    monitors,
                    ui.muted,
                    12.0,
                    false,
                    TextAlign::Left,
                );
                y += 26.0;
            }
            if page.id == "services" {
                for source in state.calendar.sources.iter().take(3) {
                    let status = if source.ok {
                        "OK"
                    } else {
                        ui.translate(("Failed", "Lỗi"))
                    };
                    ui.text(
                        Rect::new(x, y, content_w, 23.0),
                        format!("{}: {status}", source.name),
                        if source.ok { ui.muted } else { ui.error },
                        12.0,
                        false,
                        TextAlign::Left,
                    );
                    y += 24.0;
                }
            }
            if page.id == "island" {
                let active = state.active_live_activity_ids().join(" · ");
                if !active.is_empty() {
                    let label = ui.translate(("Live activities", "Hoạt động trực tiếp"));
                    ui.text(
                        Rect::new(x, y, content_w, 28.0),
                        format!("{label}: {active}"),
                        ui.muted,
                        12.0,
                        false,
                        TextAlign::Left,
                    );
                    y += 31.0;
                }
            }
            if page.id == "appearance" {
                let roles = state.palette.for_mode(state.theme_mode);
                let colors = [
                    roles.primary_color(),
                    roles.secondary_color(),
                    roles.tertiary_color(),
                    roles.error_color(),
                    roles.surface_color(),
                    roles.on_surface_color(),
                    roles.outline_color(),
                ];
                for (index, color) in colors.into_iter().enumerate() {
                    ui.rect(
                        Rect::new(x + index as f32 * 38.0, y, 32.0, 23.0),
                        color,
                        5.0,
                    );
                }
                y += 30.0;
            }
        }
        if !self.warnings.is_empty()
            && matches!(page.id, "appearance" | "system")
            && !self.details
            && !searching
            && self.edit.is_none()
        {
            ui.rect(
                Rect::new(x, y, content_w, 34.0),
                ui.error.with_opacity(0.13),
                5.0,
            );
            let warning = format!(
                "{} ({})",
                ui.translate(("Warnings", "Cảnh báo")),
                self.warnings.len()
            );
            ui.text(
                Rect::new(x + 10.0, y, content_w - 190.0, 34.0),
                warning,
                ui.error,
                12.0,
                true,
                TextAlign::Left,
            );
            ui.button(
                Rect::new(x + content_w - 165.0, y + 3.0, 75.0, 28.0),
                "settings:details",
                ui.translate(("Details", "Chi tiết")),
                false,
            );
            ui.button(
                Rect::new(x + content_w - 84.0, y + 3.0, 75.0, 28.0),
                "settings:retry",
                ui.translate(("Retry", "Thử lại")),
                false,
            );
            y += 42.0;
        }
        let row_h = (46.0 * state.effective_font_scale.max(1.0)).clamp(46.0, 78.0);
        let bottom = h - 35.0;
        let count = ((bottom - y).max(0.0) / (row_h + 6.0)) as usize;
        if let Some(editor) = &self.edit {
            ui.text(
                Rect::new(x, y, content_w, row_h),
                editor.field.title(ui.locale),
                ui.fg,
                17.0,
                true,
                TextAlign::Left,
            );
            let input = Rect::new(x, y + row_h, content_w, 44.0);
            ui.input(input, &editor.input, ("Enter value", "Nhập giá trị"), true);
            ui.button(
                Rect::new(x, input.y + 53.0, 94.0, 35.0),
                "settings:save",
                ui.translate(("Save", "Lưu")),
                true,
            );
            ui.button(
                Rect::new(x + 103.0, input.y + 53.0, 94.0, 35.0),
                "settings:cancel",
                ui.translate(("Cancel", "Hủy")),
                false,
            );
            if editor.field.color() {
                let palette = state.palette.for_mode(state.theme_mode);
                for (i, color) in [
                    Color::rgba(0, 0, 0, 255),
                    Color::rgba(255, 255, 255, 255),
                    palette.primary_color(),
                    palette.secondary_color(),
                    palette.tertiary_color(),
                    palette.surface_color(),
                    palette.on_surface_color(),
                    palette.error_color(),
                ]
                .into_iter()
                .enumerate()
                {
                    let rect = Rect::new(x + i as f32 * 38.0, input.y + 98.0, 32.0, 28.0);
                    ui.rect(rect, color, 5.0);
                    ui.hit(rect, format!("settings:swatch:{}", color.to_hex_rgb()));
                }
            }
        } else if self.show_images {
            let cols = (content_w / 150.0).floor().max(1.0) as usize;
            let tile_width = content_w / cols as f32;
            let rows = ((bottom - y).max(0.0) / 116.0) as usize;
            for (i, (path, iw, ih, pixels)) in self
                .images
                .iter()
                .enumerate()
                .skip(self.scroll)
                .take(cols * rows)
            {
                let position = i - self.scroll;
                let rect = Rect::new(
                    x + (position % cols) as f32 * tile_width,
                    y + (position / cols) as f32 * 116.0,
                    tile_width - 8.0,
                    107.0,
                );
                ui.rect(rect, ui.panel, 7.0);
                ui.spec.commands.push(PaintCmd::Image {
                    rect: Rect::new(rect.x + 5.0, rect.y + 4.0, rect.w - 10.0, 76.0),
                    width: *iw,
                    height: *ih,
                    rgba_premul: pixels.clone(),
                });
                ui.text(
                    Rect::new(rect.x + 4.0, rect.y + 80.0, rect.w - 8.0, 25.0),
                    path.file_name()
                        .map(|name| name.to_string_lossy())
                        .unwrap_or_default(),
                    ui.fg,
                    12.0,
                    false,
                    TextAlign::Center,
                );
                ui.hit(rect, format!("settings:image:{i}"));
            }
            if self.images.is_empty() {
                ui.text(
                    Rect::new(x, y, content_w, 37.0),
                    ui.translate(("No wallpaper previews available", "Chưa có ảnh xem trước")),
                    ui.muted,
                    13.0,
                    false,
                    TextAlign::Left,
                );
            }
        } else if self.show_plugins {
            for (index, (id, plugin)) in state
                .plugin_info
                .iter()
                .skip(self.scroll)
                .take(count)
                .enumerate()
            {
                use kaze_core::plugin::PluginStatus::*;
                let at = y + index as f32 * (row_h + 6.0);
                let (status, verb) = match &plugin.status {
                    Disabled => ("Disabled".into(), "enable"),
                    Running => ("Running".into(), "disable"),
                    Loading => ("Loading".into(), "disable"),
                    Faulted { reason } => (format!("Faulted: {reason}"), "disable"),
                };
                let subtitle = if plugin.permissions.is_empty() {
                    status
                } else {
                    let perms = plugin
                        .permissions
                        .iter()
                        .map(|perm| {
                            let state = if plugin.granted.contains(perm) {
                                "granted"
                            } else {
                                "denied"
                            };
                            format!("{} ({state})", super::perm_name(*perm))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{status} · perms: {perms}")
                };
                let needs_grant = !plugin.permissions.is_subset(&plugin.granted);
                let mut right = x + content_w;
                let remove_w = 72.0;
                right -= remove_w;
                ui.button(
                    Rect::new(right, at, remove_w, 34.0),
                    format!("settings:plugin:remove:{id}"),
                    ui.translate(("Remove", "Gỡ bỏ")),
                    false,
                );
                right -= 6.0;
                let reload_w = 74.0;
                right -= reload_w;
                ui.button(
                    Rect::new(right, at, reload_w, 34.0),
                    format!("settings:plugin:reload:{id}"),
                    ui.translate(("Reload", "Tải lại")),
                    false,
                );
                right -= 6.0;
                let toggle_w = 76.0;
                right -= toggle_w;
                ui.button(
                    Rect::new(right, at, toggle_w, 34.0),
                    format!("settings:plugin:{verb}:{id}"),
                    if verb == "enable" {
                        ui.translate(("Enable", "Bật"))
                    } else {
                        ui.translate(("Disable", "Tắt"))
                    },
                    false,
                );
                if needs_grant {
                    right -= 6.0;
                    let (label, grant_w) = if verb == "enable" {
                        (("Grant & Enable", "Cấp & Bật"), 132.0)
                    } else {
                        (("Grant", "Cấp quyền"), 82.0)
                    };
                    right -= grant_w;
                    ui.button(
                        Rect::new(right, at, grant_w, 34.0),
                        format!("settings:plugin:grant:{id}"),
                        ui.translate(label),
                        true,
                    );
                }
                let text_w = (right - x - 8.0).max(80.0);
                ui.text(
                    Rect::new(x, at, text_w, 23.0),
                    format!("{id} {}", plugin.version),
                    ui.fg,
                    14.0,
                    true,
                    TextAlign::Left,
                );
                ui.text(
                    Rect::new(x, at + 22.0, text_w, 24.0),
                    subtitle,
                    ui.muted,
                    11.0,
                    false,
                    TextAlign::Left,
                );
            }
            if self.plugin_count == 0 {
                ui.text(
                    Rect::new(x, y, content_w, 33.0),
                    ui.translate(("No plugins installed", "Chưa cài plugin")),
                    ui.muted,
                    13.0,
                    false,
                    TextAlign::Left,
                );
            }
        } else if self.details {
            let status = compositor_status(state);
            ui.text(
                Rect::new(x, y, content_w, 22.0),
                status,
                ui.fg,
                13.0,
                true,
                TextAlign::Left,
            );
            let caps = compositor_capabilities(state, ui.locale);
            ui.spec.commands.push(PaintCmd::RichText {
                rect: Rect::new(x, y + 21.0, content_w, 28.0),
                text: caps,
                color: ui.muted,
                size: 11.0,
                bold: false,
                align: TextAlign::Left,
                max_lines: 2,
            });
            y += 52.0;
            if self.warnings.is_empty() && self.diagnostics.is_empty() {
                ui.text(
                    Rect::new(x, y, content_w, 34.0),
                    ui.translate((
                        "No config or template warnings",
                        "Không có cảnh báo cấu hình hoặc mẫu",
                    )),
                    ui.muted,
                    13.0,
                    false,
                    TextAlign::Left,
                );
            }
            let rem = ((bottom - y).max(0.0) / (row_h + 6.0)) as usize;
            for (index, (line, warn)) in self
                .warnings
                .iter()
                .map(|line| (line, true))
                .chain(self.diagnostics.iter().map(|line| (line, false)))
                .skip(self.scroll)
                .take(rem)
                .enumerate()
            {
                let rect = Rect::new(x, y + index as f32 * (row_h + 6.0), content_w, row_h);
                ui.spec.commands.push(PaintCmd::RichText {
                    rect,
                    text: line.clone(),
                    color: if warn { ui.error } else { ui.fg },
                    size: 12.0,
                    bold: false,
                    align: TextAlign::Left,
                    max_lines: 3,
                });
            }
        } else if let Some(items) = self
            .items
            .as_ref()
            .filter(|items| !items.choices.is_empty())
        {
            for (i, choice) in items
                .choices
                .iter()
                .enumerate()
                .skip(self.scroll)
                .take(count)
            {
                let y = y + (i - self.scroll) as f32 * (row_h + 6.0);
                let active = items.field.value.as_str() == Some(choice.as_str())
                    || items
                        .values
                        .iter()
                        .any(|value| value.as_str() == Some(choice.as_str()));
                ui.button(
                    Rect::new(x, y, content_w, row_h),
                    format!("settings:option:{i}"),
                    choice,
                    active,
                );
            }
        } else if let Some(items) = &self.items {
            for (i, value) in items
                .values
                .iter()
                .enumerate()
                .skip(self.scroll)
                .take(count)
            {
                let y = y + (i - self.scroll) as f32 * (row_h + 6.0);
                let title = value
                    .get("id")
                    .and_then(Value::as_str)
                    .or_else(|| value.as_str());
                ui.button(
                    Rect::new(x, y, 45.0, row_h),
                    format!("settings:reorder:{i}"),
                    "=",
                    false,
                );
                ui.button(
                    Rect::new(x + 51.0, y, content_w - 104.0, row_h),
                    format!("settings:item:{i}"),
                    title.map_or_else(|| value.to_string(), ToString::to_string),
                    false,
                );
                ui.button(
                    Rect::new(x + content_w - 47.0, y, 47.0, row_h),
                    format!("settings:remove:{i}"),
                    "-",
                    false,
                );
            }
        } else {
            for (line, (index, field)) in self.visible().skip(self.scroll).take(count).enumerate() {
                let value = self
                    .pending
                    .as_ref()
                    .filter(|pending| pending.key == field.key)
                    .and_then(|pending| pending.value.as_ref())
                    .unwrap_or(&field.value);
                ui.field(
                    Rect::new(x, y + line as f32 * (row_h + 6.0), content_w, row_h),
                    index,
                    field,
                    value,
                    searching,
                );
            }
            if self.count() == 0 {
                ui.text(
                    Rect::new(x, y, content_w, 38.0),
                    ui.translate(("No matching settings", "Không có cài đặt phù hợp")),
                    ui.muted,
                    13.0,
                    false,
                    TextAlign::Left,
                );
            }
        }
        ui.text(
            Rect::new(x, h - 31.0, content_w, 26.0),
            ui.translate((
                "Reset inherits config.toml or the default value. Changes go to settings.toml.",
                "Đặt lại dùng config.toml hoặc mặc định. Thay đổi lưu trong settings.toml.",
            )),
            ui.muted,
            10.5,
            false,
            TextAlign::Left,
        );
        ui.hit(
            Rect::new(x, 98.0, content_w, (h - 98.0).max(1.0)),
            "settings:scroll",
        );
        self.spec = Some(ui.spec);
    }
}

fn compositor_name(kind: kaze_core::compositor::CompositorKind) -> &'static str {
    use kaze_core::compositor::CompositorKind::*;
    match kind {
        Hyprland => "Hyprland",
        Niri => "Niri",
        Sway => "Sway",
        Scroll => "Scroll",
        Labwc => "Labwc",
        Mango => "Mango",
        Dwl => "Dwl",
        Umbriel => "Umbriel",
        Generic => "Generic",
    }
}

fn compositor_status(state: &AppState) -> String {
    use kaze_core::compositor::CompositorKind::*;
    let name = compositor_name(state.compositor);
    if state.compositor_connected {
        format!("Wayland · {name} IPC connected")
    } else if matches!(state.compositor, Hyprland | Niri | Sway | Scroll | Umbriel) {
        format!("Wayland · {name} (IPC disconnected)")
    } else {
        format!("Wayland · {name}")
    }
}

fn compositor_capabilities(state: &AppState, locale: Locale) -> String {
    let c = &state.capabilities;
    let list: Vec<&str> = [
        (c.workspaces, "workspaces"),
        (c.toplevels, "toplevels"),
        (c.window_focus, "window_focus"),
        (c.window_close, "window_close"),
        (c.window_minimize, "window_minimize"),
        (c.window_fullscreen, "window_fullscreen"),
        (c.window_float, "window_float"),
        (c.window_pin, "window_pin"),
        (c.window_preview, "window_preview"),
        (c.session_exit, "session_exit"),
        (c.dynamic_layout_rules, "dynamic_layout_rules"),
        (c.overview_events, "overview_events"),
        (c.output_management, "output_management"),
    ]
    .into_iter()
    .filter_map(|(enabled, name)| enabled.then_some(name))
    .collect();
    let label = local(locale, ("Capabilities", "Khả năng"));
    if list.is_empty() {
        format!(
            "{label}: {}",
            local(locale, ("basic Wayland", "Wayland cơ bản"))
        )
    } else {
        format!("{label}: {}", list.join(", "))
    }
}
