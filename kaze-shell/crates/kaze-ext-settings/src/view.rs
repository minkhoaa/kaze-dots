use super::{
    fields::{Field, PAGES},
    SettingsView,
};
use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ControlState, DesignTokens,
    ForegroundRole, TypeRole, ACTIVE_PILL_CLEARANCE,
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
        let pad = self.design.geometry.panel_inset.0.min(12.0);
        let gap = self.design.geometry.item_gap.0;
        let ctrl_h = self
            .design
            .geometry
            .control_height
            .0
            .min((rect.h - 12.0).max(28.0));
        let left = rect.x + pad;
        let button_width = 74.0 * self.font_scale.max(1.0);
        let reset_x = rect.x + rect.w - pad - button_width;
        let label_width = if result {
            (reset_x - gap - left).max(40.0)
        } else {
            (rect.w * 0.40 - pad).max(60.0)
        };
        let title_h = (22.0 * self.font_scale).max(22.0);
        let cap_h = (16.0 * self.font_scale).max(16.0);
        let text_top = rect.y + ((rect.h - title_h - cap_h - 2.0) * 0.5).max(6.0);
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
        let row_y = rect.y + (rect.h - ctrl_h) * 0.5;
        self.button(
            Rect::new(reset_x, row_y, button_width, ctrl_h),
            format!("settings:reset:{index}"),
            t(SettingsReset),
            false,
        );
        if result {
            self.hit(rect, format!("settings:field:{index}"));
            return;
        }
        let control_x = left + label_width + gap;
        let control_width = (reset_x - gap - control_x).max(40.0);
        let control = Rect::new(control_x, row_y, control_width, ctrl_h);
        if let Some((min, max, _)) = field.slider() {
            let number = value
                .as_float()
                .or_else(|| value.as_integer().map(|n| n as f64))
                .unwrap_or(min);
            let position = ((number - min) / (max - min)).clamp(0.0, 1.0) as f32;
            let id = format!("settings:slider:{index}");
            let label_h = 16.0;
            let slider_y = rect.y + 6.0 + label_h;
            let slider_h = (rect.h - 12.0 - label_h).max(20.0);
            let slider = self.control(
                Rect::new(control.x, slider_y, control.w, slider_h),
                &id,
                false,
            );
            let layout = paint::draw_slider(&mut self.spec.commands, self.design, slider, position);
            self.text(
                Rect::new(control.x, rect.y + 6.0, control.w, label_h),
                format!("{number:.2}"),
                self.muted,
                TypeRole::Caption,
                TextAlign::Center,
            );
            self.hit(
                Rect::new(
                    layout.content.x,
                    rect.y + 4.0,
                    layout.content.w,
                    (rect.h - 8.0).max(1.0),
                ),
                id,
            );
        } else if let Some(enabled) = value.as_bool() {
            let id = format!("settings:field:{index}");
            let toggle_w = control.w.min(46.0);
            let toggle_h = 26.0;
            let switch = Rect::new(
                control.x + (control.w - toggle_w).max(0.0),
                control.y + (control.h - toggle_h) * 0.5,
                toggle_w,
                toggle_h,
            );
            let control_state = self.control(switch, &id, enabled);
            let layout =
                paint::draw_toggle(&mut self.spec.commands, self.design, control_state, enabled);
            self.spec.hit_targets.extend(layout.hit_target(id));
            self.text(
                Rect::new(
                    control.x,
                    control.y,
                    (control.w - toggle_w - gap).max(0.0),
                    control.h,
                ),
                t(if enabled { StateOn } else { StateOff }),
                self.muted,
                TypeRole::LabelMd,
                TextAlign::Center,
            );
        } else if matches!(field.key.as_slice(), [a, b] if matches!((a.as_str(), b.as_str()), ("layout", "preset") | ("theme", "mode") | ("control_center", "sidebar_mode")))
            && control.w >= field.choices().len() as f32 * 43.0
        {
            let choices = field.choices();
            let choice_gap = (gap * 0.5).max(4.0);
            let part = (control.w - choice_gap * choices.len().saturating_sub(1) as f32)
                / choices.len() as f32;
            for (i, choice) in choices.iter().enumerate() {
                let id = format!("settings:choice:{index}:{i}");
                let rect = Rect::new(
                    control.x + i as f32 * (part + choice_gap),
                    control.y,
                    part,
                    control.h,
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
        let inset = ui.design.geometry.panel_inset.0;
        let gap = ui.design.geometry.item_gap.0;
        let section_gap = ui.design.geometry.section_gap.0;
        let ctrl_h = ui.design.geometry.control_height.0;
        let side = (w * 0.245).clamp(166.0, 246.0);
        let x = side + inset;
        let content_w = (w - x - inset).max(200.0);
        let searching = !self.query.text.trim().is_empty();
        let sidebar_bg = ui
            .design
            .color(ColorRole::Background(BackgroundRole::Inset));
        ui.rect(Rect::new(0.0, 0.0, side, h), sidebar_bg, 0.0);
        paint::draw_hairline(
            &mut ui.spec.commands,
            Rect::new(side, 0.0, 0.0, h),
            true,
            ui.design.color(ColorRole::Border(BorderRole::Divider)),
        );
        ui.text(
            Rect::new(inset, inset, side - inset * 2.0, ctrl_h),
            t(SettingsTitle),
            ui.fg,
            TypeRole::TitleLg,
            TextAlign::Left,
        );
        let nav_pad = (inset * 0.75).clamp(8.0, 12.0);
        let nav_top = inset + ctrl_h + section_gap;
        let nav_min = (28.0 * state.effective_font_scale.max(1.0)).max(28.0);
        let nav_h = ((h - nav_top - inset) / PAGES.len() as f32).clamp(nav_min, 42.0);
        let selected_y = nav_top + self.page as f32 * nav_h;
        self.sidebar.set_target(selected_y);
        if self.spec.is_none() {
            self.sidebar.snap(selected_y);
        }
        if !searching {
            let pill = Rect::new(
                nav_pad,
                self.sidebar.value,
                side - nav_pad * 2.0,
                nav_h - 4.0,
            );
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
            let r = Rect::new(
                nav_pad,
                nav_top + index as f32 * nav_h,
                side - nav_pad * 2.0,
                nav_h - 4.0,
            );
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
            let icon_x = r.x + ACTIVE_PILL_CLEARANCE.0;
            paint::draw_icon(
                &mut ui.spec.commands,
                Rect::new(icon_x, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0),
                icon,
                if selected { ui.accent } else { ui.muted },
                selected,
                None,
            );
            let text_x = icon_x + 22.0;
            ui.text(
                Rect::new(text_x, r.y, (r.x + r.w - text_x - 10.0).max(1.0), r.h),
                t(page.title),
                if selected { ui.accent } else { ui.fg },
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            ui.hit(r, id);
        }
        let close_w = ctrl_h;
        let close_x = x + content_w - close_w;
        let undo_w = 112.0;
        let undo_x = close_x - gap - undo_w;
        let search_w = (undo_x - gap - x).max(120.0);
        let search = Rect::new(x, inset, search_w, ctrl_h);
        ui.input(
            search,
            &self.query,
            SettingsSearch,
            self.search && self.edit.is_none(),
        );
        ui.hit(search, "settings:search");
        if self.can_undo || self.pending.is_some() {
            ui.button(
                Rect::new(undo_x, inset, undo_w, ctrl_h),
                "settings:undo",
                t(SettingsUndo),
                false,
            );
        }
        ui.button(
            Rect::new(close_x, inset, close_w, ctrl_h),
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
        let title_y = inset + ctrl_h + section_gap;
        ui.text(
            Rect::new(x, title_y, content_w, ctrl_h),
            title,
            ui.fg,
            TypeRole::TitleLg,
            TextAlign::Left,
        );
        let scroll_top = title_y + ctrl_h + gap;
        let mut y = scroll_top;
        if let Some(error) = &self.error {
            ui.rect(
                Rect::new(x, y, content_w, ctrl_h),
                ui.error.with_opacity(0.13),
                ui.design.geometry.control_radius.0,
            );
            ui.text(
                Rect::new(x + 12.0, y, (content_w - 24.0).max(1.0), ctrl_h),
                error,
                ui.error,
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            y += ctrl_h + gap;
        }
        let detail = !self.focus.is_empty()
            || self.show_images
            || self.show_plugins
            || self.items.is_some()
            || self.details;
        if !searching && detail {
            ui.button(
                Rect::new(x, y, 92.0, ctrl_h),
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
                    Rect::new(x + 92.0 + gap, y, 112.0, ctrl_h),
                    "settings:list-add",
                    t(SettingsAddItem),
                    true,
                );
            }
            y += ctrl_h + gap;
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
                let button_w = ((content_w - gap * actions.len().saturating_sub(1) as f32)
                    / actions.len() as f32)
                    .min(154.0);
                ui.button(
                    Rect::new(x + index as f32 * (button_w + gap), y, button_w, ctrl_h),
                    *id,
                    t(*title),
                    false,
                );
            }
            if !actions.is_empty() {
                y += ctrl_h + gap;
            }
            if page.id == "idle" && state.power_profile.available {
                let profiles = &state.power_profile.available_profiles;
                let button_w = ((content_w - gap * profiles.len().saturating_sub(1) as f32)
                    / profiles.len().max(1) as f32)
                    .min(140.0);
                for (i, profile) in profiles.iter().enumerate() {
                    ui.button(
                        Rect::new(x + i as f32 * (button_w + gap), y, button_w, ctrl_h),
                        format!("settings:power:{i}"),
                        profile,
                        *profile == state.power_profile.active,
                    );
                }
                y += ctrl_h + gap;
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
                y += 24.0 + gap;
            }
            if page.id == "services" {
                for source in state.calendar.sources.iter().take(3) {
                    let status = if source.ok { "OK" } else { t(SettingsFailed) };
                    ui.text(
                        Rect::new(x, y, content_w, 22.0),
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
                        Rect::new(x, y, content_w, 24.0),
                        format!("{label}: {active}"),
                        ui.muted,
                        TypeRole::LabelMd,
                        TextAlign::Left,
                    );
                    y += 24.0 + gap;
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
                        Rect::new(x + index as f32 * (32.0 + gap), y, 32.0, 24.0),
                        color,
                        ui.design.geometry.control_radius.0,
                    );
                }
                y += 24.0 + gap;
            }
        }
        if !self.warnings.is_empty()
            && matches!(page.id, "appearance" | "system")
            && !self.details
            && !searching
            && self.edit.is_none()
        {
            let banner_h = ctrl_h + 8.0;
            let btn_w = 76.0;
            let retry_x = x + content_w - 8.0 - btn_w;
            let details_x = retry_x - gap - btn_w;
            ui.rect(
                Rect::new(x, y, content_w, banner_h),
                ui.error.with_opacity(0.13),
                ui.design.geometry.control_radius.0,
            );
            let warning = format!("{} ({})", t(SettingsWarnings), self.warnings.len());
            ui.text(
                Rect::new(
                    x + 12.0,
                    y,
                    (details_x - gap - (x + 12.0)).max(60.0),
                    banner_h,
                ),
                warning,
                ui.error,
                TypeRole::LabelMd,
                TextAlign::Left,
            );
            ui.button(
                Rect::new(details_x, y + 4.0, btn_w, ctrl_h),
                "settings:details",
                t(SettingsDetails),
                false,
            );
            ui.button(
                Rect::new(retry_x, y + 4.0, btn_w, ctrl_h),
                "settings:retry",
                t(SettingsRetry),
                false,
            );
            y += banner_h + gap;
        }
        let row_h = (56.0 * state.effective_font_scale.max(1.0)).clamp(56.0, 88.0);
        let row_step = row_h + gap;
        let footer_h = 20.0;
        let footer_y = h - inset - footer_h;
        let bottom = footer_y - gap;
        let count = ((bottom - y).max(0.0) / row_step) as usize;
        if let Some(editor) = &self.edit {
            ui.text(
                Rect::new(x, y, content_w, ctrl_h),
                editor.field.title(),
                ui.fg,
                TypeRole::TitleMd,
                TextAlign::Left,
            );
            let input_h = ctrl_h.max(40.0);
            let input = Rect::new(x, y + ctrl_h + gap, content_w, input_h);
            ui.input(input, &editor.input, SettingsEnterValue, true);
            let btn_y = input.y + input.h + section_gap;
            ui.button(
                Rect::new(x, btn_y, 96.0, ctrl_h),
                "settings:save",
                t(SettingsSave),
                true,
            );
            ui.button(
                Rect::new(x + 96.0 + gap, btn_y, 96.0, ctrl_h),
                "settings:cancel",
                t(SettingsCancel),
                false,
            );
            if editor.field.color() {
                let palette = state.palette.for_mode(state.theme_mode);
                let swatch_y = btn_y + ctrl_h + section_gap;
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
                    let rect = Rect::new(x + i as f32 * (32.0 + gap), swatch_y, 32.0, 28.0);
                    paint::draw_swatch(&mut ui.spec.commands, ui.design, rect, color);
                    ui.hit(rect, format!("settings:swatch:{}", color.to_hex_rgb()));
                }
            }
        } else if self.show_images {
            let cols = (content_w / 156.0).floor().max(1.0) as usize;
            let tile_w = (content_w - gap * cols.saturating_sub(1) as f32) / cols as f32;
            let tile_h = 114.0;
            let rows = ((bottom - y).max(0.0) / (tile_h + gap)) as usize;
            for (i, (path, iw, ih, pixels)) in self
                .images
                .iter()
                .enumerate()
                .skip(self.scroll)
                .take(cols * rows)
            {
                let position = i - self.scroll;
                let rect = Rect::new(
                    x + (position % cols) as f32 * (tile_w + gap),
                    y + (position / cols) as f32 * (tile_h + gap),
                    tile_w,
                    tile_h,
                );
                paint::draw_card(
                    &mut ui.spec.commands,
                    ui.design,
                    rect,
                    ui.design.geometry.card_radius.0,
                );
                ui.spec.commands.push(PaintCmd::Image {
                    rect: Rect::new(rect.x + 10.0, rect.y + 10.0, rect.w - 20.0, 72.0),
                    width: *iw,
                    height: *ih,
                    rgba_premul: pixels.clone(),
                });
                ui.text(
                    Rect::new(rect.x + 10.0, rect.y + 86.0, rect.w - 20.0, 20.0),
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
                    Rect::new(x, y, content_w, ctrl_h),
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
                let at = y + index as f32 * row_step;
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
                    Rect::new(right, at, remove_w, ctrl_h),
                    format!("settings:plugin:remove:{id}"),
                    t(SettingsRemove),
                    false,
                );
                right -= gap;
                let reload_w = 74.0;
                right -= reload_w;
                ui.button(
                    Rect::new(right, at, reload_w, ctrl_h),
                    format!("settings:plugin:reload:{id}"),
                    t(SettingsReload),
                    false,
                );
                right -= gap;
                let toggle_w = 76.0;
                right -= toggle_w;
                ui.button(
                    Rect::new(right, at, toggle_w, ctrl_h),
                    format!("settings:plugin:{verb}:{id}"),
                    t(if verb == "enable" {
                        SettingsEnable
                    } else {
                        SettingsDisable
                    }),
                    false,
                );
                if needs_grant {
                    right -= gap;
                    let (label, grant_w) = if verb == "enable" {
                        (SettingsGrantAndEnable, 132.0)
                    } else {
                        (SettingsGrant, 82.0)
                    };
                    right -= grant_w;
                    ui.button(
                        Rect::new(right, at, grant_w, ctrl_h),
                        format!("settings:plugin:grant:{id}"),
                        t(label),
                        true,
                    );
                }
                let text_w = (right - x - gap).max(80.0);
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
                    Rect::new(x, y, content_w, ctrl_h),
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
                    Rect::new(x, y, content_w, ctrl_h),
                    t(SettingsNoWarnings),
                    ui.muted,
                    TypeRole::LabelMd,
                    TextAlign::Left,
                );
            }
            let rem = ((bottom - y).max(0.0) / row_step) as usize;
            for (index, (line, warn)) in self
                .warnings
                .iter()
                .map(|line| (line, true))
                .chain(self.diagnostics.iter().map(|line| (line, false)))
                .skip(self.scroll)
                .take(rem)
                .enumerate()
            {
                let rect = Rect::new(x, y + index as f32 * row_step, content_w, row_h);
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
                let y = y + (i - self.scroll) as f32 * row_step;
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
                let y = y + (i - self.scroll) as f32 * row_step;
                let title = value
                    .get("id")
                    .and_then(Value::as_str)
                    .or_else(|| value.as_str());
                let side_btn = 46.0;
                ui.button(
                    Rect::new(x, y, side_btn, row_h),
                    format!("settings:reorder:{i}"),
                    "=",
                    false,
                );
                ui.button(
                    Rect::new(
                        x + side_btn + gap,
                        y,
                        (content_w - (side_btn + gap) * 2.0).max(40.0),
                        row_h,
                    ),
                    format!("settings:item:{i}"),
                    title.map_or_else(|| value.to_string(), ToString::to_string),
                    false,
                );
                ui.button(
                    Rect::new(x + content_w - side_btn, y, side_btn, row_h),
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
                    Rect::new(x, y + line as f32 * row_step, content_w, row_h),
                    index,
                    field,
                    value,
                    searching,
                );
            }
            if self.count() == 0 {
                ui.text(
                    Rect::new(x, y, content_w, ctrl_h),
                    t(SettingsNoMatches),
                    ui.muted,
                    TypeRole::LabelMd,
                    TextAlign::Left,
                );
            }
        }
        ui.text(
            Rect::new(x, footer_y, content_w, footer_h),
            t(SettingsStorageHint),
            ui.muted,
            TypeRole::Caption,
            TextAlign::Left,
        );
        ui.hit(
            Rect::new(x, scroll_top, content_w, (h - scroll_top).max(1.0)),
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
