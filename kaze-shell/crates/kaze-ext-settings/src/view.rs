use super::{
    fields::{Field, PAGES},
    SettingsView,
};
use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ControlState, DesignTokens, ForegroundRole,
    TypeRole,
};
use kaze_core::I18nKey::*;
use kaze_core::{
    surface::{TextAlign, SETTINGS_SURFACE},
    t, AppState, Color, HitTarget, I18nKey, IconKind, KeyboardMode, PaintCmd, Rect, SurfaceSpec,
    TextInputState,
};
use kaze_ui::primitives::{self as paint, Button, Content, Control, Input};
use toml::Value;

struct Ui<'a> {
    spec: SurfaceSpec,
    design: &'a DesignTokens,
    hovered: Option<String>,
    accent: Color,
    fg: Color,
    muted: Color,
    error: Color,
    font_scale: f32,
}

impl<'a> Ui<'a> {
    fn new(view: &SettingsView, state: &'a AppState) -> Self {
        let design = state.design.as_ref();
        Self {
            design,
            hovered: view.hovered.clone(),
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
                background: design.color(ColorRole::Background(BackgroundRole::Panel)),
                border_color: Color::TRANSPARENT,
                border_width: 0.0,
                commands: Vec::new(),
                hit_targets: Vec::new(),
                animating: false,
                input_regions: None,
                ime_cursor_rect: None,
                track_pointer_motion: true,
            },
            accent: design.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Ink)),
            fg: design.color(ColorRole::Foreground(ForegroundRole::Primary)),
            muted: design.color(ColorRole::Foreground(ForegroundRole::Muted)),
            error: design.color(ColorRole::Accent(AccentRole::Danger, AccentPart::Ink)),
            font_scale: state.effective_font_scale,
        }
    }

    fn rect(&mut self, rect: Rect, color: Color, radius: f32) {
        paint::fill_rect(
            &mut self.spec.commands,
            rect,
            radius.min(self.design.geometry.control_radius.0),
            color,
        );
    }

    fn text(
        &mut self,
        rect: Rect,
        text: impl Into<String>,
        color: Color,
        role: TypeRole,
        align: TextAlign,
    ) {
        paint::draw_text(
            &mut self.spec.commands,
            self.design,
            rect,
            text,
            color,
            role,
            align,
            1,
        );
    }

    fn control(&self, rect: Rect, id: &str, selected: bool) -> Control {
        Control::new(rect, BackgroundRole::Panel).with_state(ControlState {
            hovered: self.hovered.as_deref() == Some(id),
            selected,
            ..ControlState::default()
        })
    }

    fn hit(&mut self, rect: Rect, id: impl Into<String>) {
        self.spec.hit_targets.push(HitTarget {
            rect,
            id: id.into(),
        });
    }

    fn button(&mut self, rect: Rect, id: impl Into<String>, text: impl Into<String>, active: bool) {
        let id = id.into();
        let text = text.into();
        let control = self.control(rect, &id, active);
        let layout = paint::draw_button(
            &mut self.spec.commands,
            self.design,
            control,
            if active {
                Button::Primary
            } else {
                Button::Secondary
            },
            Content {
                text: &text,
                icon: None,
            },
        );
        self.spec.hit_targets.extend(layout.hit_target(id));
    }

    fn input(&mut self, rect: Rect, input: &TextInputState, placeholder: I18nKey, focused: bool) {
        let control = Control::new(rect, BackgroundRole::Panel).with_state(ControlState {
            keyboard_focus: focused,
            ..ControlState::default()
        });
        let state = Input {
            text: &input.text,
            preedit: &input.preedit,
            cursor_byte: input.cursor,
            selection: focused.then(|| input.selection_range()).flatten(),
            placeholder: t(placeholder),
            password: false,
            error: false,
        };
        let layout = if placeholder == SettingsSearch {
            paint::draw_search(&mut self.spec.commands, self.design, control, state)
        } else {
            paint::draw_input(&mut self.spec.commands, self.design, control, state)
        };
        if focused {
            self.spec.ime_cursor_rect = Some(Rect::new(
                layout.content.x,
                rect.y + rect.h,
                layout.content.w,
                1.0,
            ));
        }
    }

    fn field(&mut self, rect: Rect, index: usize, field: &Field, value: &Value, result: bool) {
        paint::draw_card(
            &mut self.spec.commands,
            self.design,
            rect,
            self.design.geometry.card_radius.0,
        );
        let left = rect.x + 11.0;
        let button_width = 74.0 * self.font_scale.max(1.0);
        let label_width = if result {
            rect.w - button_width - 26.0
        } else {
            rect.w * 0.40
        };
        let title_h = (22.0 * self.font_scale).max(22.0);
        let cap_h = (16.0 * self.font_scale).max(16.0);
        let text_top = rect.y + ((rect.h - title_h - cap_h - 2.0) * 0.5).max(4.0);
        self.text(
            Rect::new(left, text_top, label_width, title_h),
            field.title(),
            self.fg,
            TypeRole::TitleMd,
            TextAlign::Left,
        );
        self.text(
            Rect::new(left, text_top + title_h + 2.0, label_width, cap_h),
            field.key.join(" / "),
            self.muted,
            TypeRole::Caption,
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
            t(SettingsReset),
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
            let position = ((number - min) / (max - min)).clamp(0.0, 1.0) as f32;
            let id = format!("settings:slider:{index}");
            let slider = self.control(
                Rect::new(control.x, control.y + 12.0, control.w, 22.0),
                &id,
                false,
            );
            let layout = paint::draw_slider(&mut self.spec.commands, self.design, slider, position);
            self.text(
                Rect::new(control.x, control.y - 4.0, control.w, 16.0),
                format!("{number:.2}"),
                self.muted,
                TypeRole::Caption,
                TextAlign::Center,
            );
            self.hit(
                Rect::new(layout.content.x, control.y, layout.content.w, control.h),
                id,
            );
        } else if let Some(enabled) = value.as_bool() {
            let id = format!("settings:field:{index}");
            let switch = Rect::new(
                control.x + (control.w - 46.0).max(0.0),
                control.y + 4.0,
                control.w.min(46.0),
                26.0,
            );
            let control_state = self.control(switch, &id, enabled);
            let layout =
                paint::draw_toggle(&mut self.spec.commands, self.design, control_state, enabled);
            self.spec.hit_targets.extend(layout.hit_target(id));
            self.text(
                Rect::new(control.x, control.y, (control.w - 50.0).max(0.0), control.h),
                t(if enabled { StateOn } else { StateOff }),
                self.muted,
                TypeRole::LabelMd,
                TextAlign::Center,
            );
        } else if matches!(field.key.as_slice(), [a, b] if matches!((a.as_str(), b.as_str()), ("layout", "preset") | ("theme", "mode") | ("control_center", "sidebar_mode")))
            && control.w >= field.choices().len() as f32 * 43.0
        {
            let choices = field.choices();
            let part = control.w / choices.len() as f32;
            for (i, choice) in choices.iter().enumerate() {
                let id = format!("settings:choice:{index}:{i}");
                let rect = Rect::new(
                    control.x + i as f32 * part,
                    control.y + 2.0,
                    part - 2.0,
                    control.h - 4.0,
                );
                self.button(rect, id, choice.to_string(), value.as_str() == Some(choice));
            }
        } else {
            let summary = match value {
                Value::Array(values) => format!("{}  >", values.len()),
                Value::String(text) if text.is_empty() => t(SettingsAuto).into(),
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
        let sidebar_bg = ui
            .design
            .color(ColorRole::Background(BackgroundRole::Inset));
        ui.rect(Rect::new(0.0, 0.0, side, h), sidebar_bg, 0.0);
        ui.text(
            Rect::new(18.0, 12.0, side - 30.0, 43.0),
            t(SettingsTitle),
            ui.fg,
            TypeRole::TitleLg,
            TextAlign::Left,
        );
        let nav_min = (28.0 * state.effective_font_scale.max(1.0)).max(28.0);
        let nav_h = ((h - 75.0) / PAGES.len() as f32).clamp(nav_min, 43.0);
        let selected_y = 60.0 + self.page as f32 * nav_h;
        self.sidebar.set_target(selected_y);
        if self.spec.is_none() {
            self.sidebar.snap(selected_y);
        }
        if !searching {
            let pill = Rect::new(10.0, self.sidebar.value, side - 20.0, nav_h - 4.0);
            let tint = ui
                .design
                .color(ColorRole::Accent(AccentRole::Accent, AccentPart::Tint));
            ui.rect(pill, tint, ui.design.geometry.control_radius.0);
            paint::draw_active_indicator(
                &mut ui.spec.commands,
                ui.design,
                pill,
                sidebar_bg.blend_over(tint, 1.0),
            );
        }
        ui.spec.animating = !searching && !self.sidebar.is_settled();
        for (index, page) in PAGES.iter().enumerate() {
            let selected = index == self.page && !searching;
            let r = Rect::new(10.0, 60.0 + index as f32 * nav_h, side - 20.0, nav_h - 4.0);
            let id = format!("settings:page:{index}");
            if ui.hovered.as_deref() == Some(id.as_str()) {
                ui.spec.commands.push(paint::hover_feedback(
                    r,
                    ui.design.geometry.control_radius.0,
                    sidebar_bg,
                    1.0,
                ));
            }
            let icon = match page.id {
                "appearance" => IconKind::ThemeMode,
                "wallpaper" => IconKind::Photo,
                "bars" => IconKind::Layout,
                "island" => IconKind::Sliders,
                "dock" => IconKind::Windows,
                "canvas" => IconKind::Grid,
                "notifications" => IconKind::Bell,
                "launcher" => IconKind::Search,
                "display" => IconKind::Display,
                "idle" => IconKind::Lock,
                "services" => IconKind::Shield,
                _ => IconKind::Settings,
            };
            paint::draw_icon(
                &mut ui.spec.commands,
                Rect::new(r.x + 12.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0),
                icon,
                if selected { ui.accent } else { ui.muted },
                selected,
                None,
            );
            ui.text(
                Rect::new(r.x + 35.0, r.y, r.w - 44.0, r.h),
                t(page.title),
                if selected { ui.accent } else { ui.fg },
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            ui.hit(r, id);
        }
        let search = Rect::new(x, 15.0, (content_w - 175.0).max(100.0), 36.0);
        ui.input(
            search,
            &self.query,
            SettingsSearch,
            self.search && self.edit.is_none(),
        );
        ui.hit(search, "settings:search");
        if self.can_undo || self.pending.is_some() {
            ui.button(
                Rect::new(w - 174.0, 15.0, 114.0, 36.0),
                "settings:undo",
                t(SettingsUndo),
                false,
            );
        }
        ui.button(
            Rect::new(w - 52.0, 15.0, 36.0, 36.0),
            "settings:close",
            "X",
            false,
        );
        let page = &PAGES[self.page];
        let title = if self.show_images {
            t(SettingsWallpaperLibrary).into()
        } else if self.show_plugins {
            t(SettingsPluginManager).into()
        } else if self.details {
            t(SettingsWarningsAndDiagnostics).into()
        } else if let Some(items) = &self.items {
            items.field.title()
        } else if searching {
            t(SettingsSearchResults).into()
        } else if self.focus.is_empty() {
            t(page.title).into()
        } else {
            format!("{} / {}", t(page.title), self.focus.join(" / "))
        };
        ui.text(
            Rect::new(x, 59.0, content_w - 5.0, 36.0),
            title,
            ui.fg,
            TypeRole::TitleLg,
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
                TypeRole::LabelMd,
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
                t(SettingsBack),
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
                    t(SettingsAddItem),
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
            let actions: &[(&str, I18nKey)] = match page.id {
                "wallpaper" => &[
                    ("settings:library", SettingsBrowseWallpapers),
                    ("settings:overview", SettingsToggleBackdrop),
                ],
                "canvas" => &[("settings:canvas", SettingsToggleEditMode)],
                "display" => &[("settings:display", SettingsManageDisplays)],
                "services" => &[("settings:calendar", SettingsCalendarSync)],
                "idle" => &[("settings:session", SettingsSessionMenu)],
                "system" => &[
                    ("settings:plugins", SettingsPluginManager),
                    ("settings:greeter", SettingsSyncGreeter),
                    ("settings:details", SettingsDiagnostics),
                ],
                _ => &[],
            };
            for (index, (id, title)) in actions.iter().enumerate() {
                let button_w = (content_w / actions.len() as f32).min(154.0);
                ui.button(
                    Rect::new(x + index as f32 * button_w, y, button_w - 8.0, 32.0),
                    *id,
                    t(*title),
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
                    .join(" / ");
                ui.text(
                    Rect::new(x, y, content_w, 24.0),
                    monitors,
                    ui.muted,
                    TypeRole::LabelMd,
                    TextAlign::Left,
                );
                y += 26.0;
            }
            if page.id == "services" {
                for source in state.calendar.sources.iter().take(3) {
                    let status = if source.ok { "OK" } else { t(SettingsFailed) };
                    ui.text(
                        Rect::new(x, y, content_w, 23.0),
                        format!("{}: {status}", source.name),
                        if source.ok { ui.muted } else { ui.error },
                        TypeRole::LabelMd,
                        TextAlign::Left,
                    );
                    y += 24.0;
                }
            }
            if page.id == "island" {
                let active = state.active_live_activity_ids().join(", ");
                if !active.is_empty() {
                    let label = t(SettingsLiveActivities);
                    ui.text(
                        Rect::new(x, y, content_w, 28.0),
                        format!("{label}: {active}"),
                        ui.muted,
                        TypeRole::LabelMd,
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
            let warning = format!("{} ({})", t(SettingsWarnings), self.warnings.len());
            ui.text(
                Rect::new(x + 10.0, y, content_w - 190.0, 34.0),
                warning,
                ui.error,
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            ui.button(
                Rect::new(x + content_w - 165.0, y + 3.0, 75.0, 28.0),
                "settings:details",
                t(SettingsDetails),
                false,
            );
            ui.button(
                Rect::new(x + content_w - 84.0, y + 3.0, 75.0, 28.0),
                "settings:retry",
                t(SettingsRetry),
                false,
            );
            y += 42.0;
        }
        let row_h = (52.0 * state.effective_font_scale.max(1.0)).clamp(52.0, 84.0);
        let bottom = h - 35.0;
        let count = ((bottom - y).max(0.0) / (row_h + 6.0)) as usize;
        if let Some(editor) = &self.edit {
            ui.text(
                Rect::new(x, y, content_w, row_h),
                editor.field.title(),
                ui.fg,
                TypeRole::TitleMd,
                TextAlign::Left,
            );
            let input = Rect::new(x, y + row_h, content_w, 44.0);
            ui.input(input, &editor.input, SettingsEnterValue, true);
            ui.button(
                Rect::new(x, input.y + 53.0, 94.0, 35.0),
                "settings:save",
                t(SettingsSave),
                true,
            );
            ui.button(
                Rect::new(x + 103.0, input.y + 53.0, 94.0, 35.0),
                "settings:cancel",
                t(SettingsCancel),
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
                    paint::draw_swatch(&mut ui.spec.commands, ui.design, rect, color);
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
                paint::draw_card(
                    &mut ui.spec.commands,
                    ui.design,
                    rect,
                    ui.design.geometry.card_radius.0,
                );
                ui.spec.commands.push(PaintCmd::Image {
                    rect: Rect::new(rect.x + 8.0, rect.y + 6.0, rect.w - 16.0, 74.0),
                    width: *iw,
                    height: *ih,
                    rgba_premul: pixels.clone(),
                });
                ui.text(
                    Rect::new(rect.x + 8.0, rect.y + 82.0, rect.w - 16.0, 22.0),
                    path.file_name()
                        .map(|name| name.to_string_lossy())
                        .unwrap_or_default(),
                    ui.fg,
                    TypeRole::LabelMd,
                    TextAlign::Center,
                );
                ui.hit(rect, format!("settings:image:{i}"));
            }
            if self.images.is_empty() {
                ui.text(
                    Rect::new(x, y, content_w, 37.0),
                    t(SettingsNoWallpaperPreviews),
                    ui.muted,
                    TypeRole::LabelMd,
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
                    format!("{status} - perms: {perms}")
                };
                let needs_grant = !plugin.permissions.is_subset(&plugin.granted);
                let mut right = x + content_w;
                let remove_w = 72.0;
                right -= remove_w;
                ui.button(
                    Rect::new(right, at, remove_w, 34.0),
                    format!("settings:plugin:remove:{id}"),
                    t(SettingsRemove),
                    false,
                );
                right -= 6.0;
                let reload_w = 74.0;
                right -= reload_w;
                ui.button(
                    Rect::new(right, at, reload_w, 34.0),
                    format!("settings:plugin:reload:{id}"),
                    t(SettingsReload),
                    false,
                );
                right -= 6.0;
                let toggle_w = 76.0;
                right -= toggle_w;
                ui.button(
                    Rect::new(right, at, toggle_w, 34.0),
                    format!("settings:plugin:{verb}:{id}"),
                    t(if verb == "enable" {
                        SettingsEnable
                    } else {
                        SettingsDisable
                    }),
                    false,
                );
                if needs_grant {
                    right -= 6.0;
                    let (label, grant_w) = if verb == "enable" {
                        (SettingsGrantAndEnable, 132.0)
                    } else {
                        (SettingsGrant, 82.0)
                    };
                    right -= grant_w;
                    ui.button(
                        Rect::new(right, at, grant_w, 34.0),
                        format!("settings:plugin:grant:{id}"),
                        t(label),
                        true,
                    );
                }
                let text_w = (right - x - 8.0).max(80.0);
                ui.text(
                    Rect::new(x, at + 2.0, text_w, 22.0),
                    format!("{id} {}", plugin.version),
                    ui.fg,
                    TypeRole::TitleMd,
                    TextAlign::Left,
                );
                ui.text(
                    Rect::new(x, at + 26.0, text_w, 18.0),
                    subtitle,
                    ui.muted,
                    TypeRole::Caption,
                    TextAlign::Left,
                );
            }
            if self.plugin_count == 0 {
                ui.text(
                    Rect::new(x, y, content_w, 33.0),
                    t(SettingsNoPlugins),
                    ui.muted,
                    TypeRole::LabelMd,
                    TextAlign::Left,
                );
            }
        } else if self.details {
            let status = compositor_status(state);
            ui.text(
                Rect::new(x, y, content_w, 22.0),
                status,
                ui.fg,
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            let caps = compositor_capabilities(state);
            paint::draw_text(
                &mut ui.spec.commands,
                ui.design,
                Rect::new(x, y + 24.0, content_w, 34.0),
                caps,
                ui.muted,
                TypeRole::Caption,
                TextAlign::Left,
                2,
            );
            y += 62.0;
            if self.warnings.is_empty() && self.diagnostics.is_empty() {
                ui.text(
                    Rect::new(x, y, content_w, 34.0),
                    t(SettingsNoWarnings),
                    ui.muted,
                    TypeRole::LabelMd,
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
                paint::draw_text(
                    &mut ui.spec.commands,
                    ui.design,
                    rect,
                    line.clone(),
                    if warn { ui.error } else { ui.fg },
                    TypeRole::LabelMd,
                    TextAlign::Left,
                    3,
                );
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
                    t(SettingsNoMatches),
                    ui.muted,
                    TypeRole::LabelMd,
                    TextAlign::Left,
                );
            }
        }
        ui.text(
            Rect::new(x, h - 31.0, content_w, 26.0),
            t(SettingsStorageHint),
            ui.muted,
            TypeRole::Caption,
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
        format!("Wayland - {name} IPC connected")
    } else if matches!(state.compositor, Hyprland | Niri | Sway | Scroll | Umbriel) {
        format!("Wayland - {name} (IPC disconnected)")
    } else {
        format!("Wayland - {name}")
    }
}

fn compositor_capabilities(state: &AppState) -> String {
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
    let label = t(SettingsCapabilities);
    if list.is_empty() {
        format!("{label}: {}", t(SettingsBasicWayland))
    } else {
        format!("{label}: {}", list.join(", "))
    }
}
