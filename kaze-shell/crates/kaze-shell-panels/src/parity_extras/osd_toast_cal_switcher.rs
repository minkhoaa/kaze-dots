use super::*;
use kaze_render::core::styles::{ImageFitMode, ImageStyle};
use kaze_render::core::Texture;
use kaze_render::scene::graph::TextWrap;
use kaze_ui::kit_controls::{Progress, ProgressBar, ProgressOrientation};

#[path = "switcher.rs"]
mod switcher;
pub use switcher::{render_switcher_parity, SwitcherItem, SwitcherMode, SwitcherState};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LockKey {
    #[default]
    Caps,
    Num,
    Scroll,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PrivacyDevice {
    #[default]
    Microphone,
    Camera,
    Screen,
}

#[derive(Clone, Copy, Debug)]
pub enum OsdKind<'a> {
    Audio {
        level: f32,
        muted: bool,
        input: bool,
        device: Option<&'a str>,
    },
    Brightness(f32),
    KeyboardBacklight(f32),
    KeyboardLayout(&'a str),
    LockKeys {
        key: LockKey,
        enabled: bool,
    },
    Media {
        label: &'a str,
        level: Option<f32>,
    },
    Privacy {
        device: PrivacyDevice,
        active: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct OsdState<'a> {
    pub kind: OsdKind<'a>,
    pub vertical: bool,
    pub opacity: f32,
}

impl Default for OsdState<'_> {
    fn default() -> Self {
        Self {
            kind: OsdKind::Audio {
                level: 0.5,
                muted: false,
                input: false,
                device: None,
            },
            vertical: false,
            opacity: 0.97,
        }
    }
}

fn level_percent(level: f32) -> u32 {
    (level.max(0.0) * 100.0).round() as u32
}

fn osd_content(kind: OsdKind<'_>) -> (&'static str, String, Option<f32>, bool, bool) {
    match kind {
        OsdKind::Audio {
            level,
            muted,
            input,
            device,
        } => {
            let glyph = match (input, muted, level <= 0.0, level < 0.5) {
                (true, true, _, _) => "microphone-off",
                (true, false, _, _) => "microphone",
                (false, true, _, _) | (false, _, true, _) => "volume-off",
                (false, false, false, true) => "volume-2",
                _ => "volume",
            };
            let percent = level_percent(level);
            let text = device.map_or_else(|| format!("{percent}%"), str::to_owned);
            (
                glyph,
                text,
                device.is_none().then_some(level),
                muted,
                device.is_none() && percent > 100,
            )
        }
        OsdKind::Brightness(level) | OsdKind::KeyboardBacklight(level) => {
            let glyph = if matches!(kind, OsdKind::Brightness(_)) {
                if level < 0.5 {
                    "brightness-low"
                } else {
                    "brightness-high"
                }
            } else if level <= 0.0 {
                "keyboard-off"
            } else {
                "keyboard"
            };
            (
                glyph,
                format!("{}%", level_percent(unit(level))),
                Some(level),
                false,
                false,
            )
        }
        OsdKind::KeyboardLayout(label) => ("keyboard", label.to_owned(), None, false, false),
        OsdKind::LockKeys { key, enabled } => {
            let (glyph, name) = match key {
                LockKey::Caps => ("capslock", "Caps Lock"),
                LockKey::Num => ("numlock", "Num Lock"),
                LockKey::Scroll => ("scrolllock", "Scroll Lock"),
            };
            (
                glyph,
                format!("{name} {}", if enabled { "On" } else { "Off" }),
                None,
                !enabled,
                false,
            )
        }
        OsdKind::Media { label, level } => {
            let percent = level.map(level_percent);
            (
                "disc",
                percent.map_or_else(|| label.to_owned(), |p| format!("{label} - {p}%")),
                None,
                false,
                percent.is_some_and(|p| p > 100),
            )
        }
        OsdKind::Privacy { device, active } => {
            let (on, off, name) = match device {
                PrivacyDevice::Microphone => ("microphone", "microphone-off", "Microphone"),
                PrivacyDevice::Camera => ("camera", "camera-off", "Camera"),
                PrivacyDevice::Screen => ("screen-share", "screen-share-off", "Screen Sharing"),
            };
            (
                if active { on } else { off },
                format!("{name} {}", if active { "On" } else { "Off" }),
                None,
                false,
                false,
            )
        }
    }
}

pub fn render_osd_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &OsdState<'_>,
) -> ParitySurface {
    use ColorRole::*;
    let draw = Draw {
        style,
        input: Interaction::default(),
    };
    let px = |n| draw.px(n);
    let (glyph, label, level, inactive, over) = osd_content(state.kind);
    let vertical = state.vertical && level.is_some();
    let width = if vertical { 48.0 } else { 224.0 };
    let height = if vertical { 224.0 } else { 48.0 };
    let frame = PopupFrame {
        radius: Style::RADIUS_LG,
        opacity: state.opacity,
        ..panel_frame(style)
    };
    render_popup(
        palette,
        style,
        px(width).round(),
        px(height).round(),
        frame,
        |canvas, bounds| {
            let accent = if inactive {
                OnSurfaceVariant
            } else if over {
                Error
            } else {
                Primary
            };
            let value_role = if inactive {
                OnSurfaceVariant
            } else if over {
                Error
            } else {
                OnSurface
            };
            let pad = px(Style::SPACE_MD);
            let icon = px(20.0);
            let gap = px(Style::SPACE_SM);
            let bar_h = px(4.0);
            let value = Label {
                family: kaze_ui::TABULAR_FONT_FAMILY,
                size: px(Style::FONT_SIZE_CAPTION),
                weight: 500,
                color: Some(canvas.color(value_role)),
                ellipsis: true,
                ..Label::new(&label)
            };
            let inner = inset(bounds, pad, if vertical { pad } else { 0.0 });
            let fill = Some(canvas.color(accent));
            let radius = Some(canvas.theme.radius(Style::RADIUS_SM).min(bar_h * 0.5));
            let bar = |level, orientation| ProgressBar {
                progress: Progress::Determinate(unit(level)),
                orientation,
                fill,
                radius,
                ..ProgressBar::default()
            };
            if vertical {
                let value_h = value.measure(canvas, Some(inner.width)).height;
                let value_box = rect(inner.x, bottom(inner) - value_h, inner.width, value_h);
                let bar_area = rect(
                    inner.x,
                    inner.y + icon + gap,
                    inner.width,
                    value_box.y - inner.y - icon - gap * 2.0,
                );
                let progress = bar(level.unwrap_or_default(), ProgressOrientation::Vertical);
                canvas.glyph(
                    rect(inner.x, inner.y, inner.width, icon),
                    glyph,
                    icon,
                    canvas.color(accent),
                );
                progress.draw(canvas, center(bar_area, bar_h * 1.75, bar_area.height));
                centered(value).draw(canvas, value_box);
            } else if let Some(level) = level {
                let progress = bar(level, ProgressOrientation::Horizontal);
                let reserve = draw
                    .label(canvas, "100%", Style::FONT_SIZE_BODY, 700, value_role)
                    .measure(canvas, None)
                    .width;
                let value_w = reserve.max(value.measure(canvas, None).width);
                let bar_area = rect(
                    inner.x + icon + gap,
                    inner.y,
                    inner.width - icon - 2.0 * gap - value_w,
                    inner.height,
                );
                canvas.glyph(
                    rect(inner.x, inner.y, icon, inner.height),
                    glyph,
                    icon,
                    canvas.color(accent),
                );
                progress.draw(canvas, center(bar_area, bar_area.width, bar_h));
                Label {
                    align: TextAlign::End,
                    ..value
                }
                .draw(
                    canvas,
                    rect(right(inner) - value_w, inner.y, value_w, inner.height),
                );
            } else {
                let w = value
                    .measure(canvas, None)
                    .width
                    .min((inner.width - icon - gap).max(0.0));
                let row = center(inner, icon + gap + w, inner.height);
                canvas.glyph(
                    rect(row.x, row.y, icon, row.height),
                    glyph,
                    icon,
                    canvas.color(accent),
                );
                value.draw(canvas, rect(row.x + icon + gap, row.y, w, row.height));
            }
        },
    )
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ToastUrgency {
    Low,
    #[default]
    Normal,
    Critical,
}

#[derive(Clone, Copy, Debug)]
pub struct ToastAction<'a> {
    pub key: &'a str,
    pub label: &'a str,
}

#[derive(Clone, Debug)]
pub struct ToastState<'a> {
    pub app: &'a str,
    pub app_icon: Option<&'a Texture>,
    pub summary: &'a str,
    pub body: &'a str,
    pub actions: &'a [ToastAction<'a>],
    pub urgency: ToastUrgency,
    pub timeout_fraction: Option<f32>,
    pub opacity: f32,
    pub interaction: Interaction<'a>,
}

impl Default for ToastState<'_> {
    fn default() -> Self {
        Self {
            app: "",
            app_icon: None,
            summary: "Notification",
            body: "",
            actions: &[],
            urgency: ToastUrgency::Normal,
            timeout_fraction: None,
            opacity: 0.97,
            interaction: Interaction::default(),
        }
    }
}

pub fn render_toast_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &ToastState<'_>,
) -> ParitySurface {
    use ColorRole::*;
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let w = px(340.0);
    let pad = px(Style::SPACE_MD);
    let gap = px(Style::SPACE_SM);
    let xs = px(Style::SPACE_XS);
    let close = px(20.0);
    let inner_w = w - 2.0 * pad;
    let action_h = px(Style::CONTROL_HEIGHT_SM);
    let has_actions = state
        .actions
        .iter()
        .any(|a| !a.key.is_empty() && a.key != "default");
    let icon = px(if has_actions { 45.0 } else { 38.0 });
    let text_w = inner_w - icon - gap;
    let title_w = text_w - close - gap;
    let frame = PopupFrame {
        opacity: state.opacity,
        ..panel_frame(style)
    };
    let ((title_h, body_h, app_h), actions, height) = with_exact_text(|engine| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas = ControlCanvas::new(
            &mut ops,
            &mut hits,
            palette,
            ControlTheme::default(),
            engine,
        );
        canvas.text_scale = positive(style.buffer_scale);
        let measure = |canvas: &mut ControlCanvas<'_>, text: &str, font, weight, lines, width| {
            if text.is_empty() {
                0.0
            } else {
                draw.label(canvas, text, font, weight, OnSurface)
                    .multiline(TextWrap::Word, lines, true)
                    .measure(canvas, Some(width))
                    .height
            }
        };
        let title_h = measure(
            &mut canvas,
            state.summary,
            Style::FONT_SIZE_TITLE,
            700,
            2,
            title_w,
        )
        .max(close);
        let body_h = measure(
            &mut canvas,
            state.body,
            Style::FONT_SIZE_BODY,
            400,
            3,
            text_w,
        );
        let app_h = measure(
            &mut canvas,
            state.app,
            Style::FONT_SIZE_MINI,
            400,
            1,
            inner_w,
        );
        let block = title_h + if body_h > 0.0 { xs + body_h } else { 0.0 };
        let mut actions = Vec::new();
        let mut x = 0.0;
        let mut row = 0;
        for action in state
            .actions
            .iter()
            .filter(|a| !a.key.is_empty() && a.key != "default")
            .take(8)
        {
            let label = if action.label.is_empty() {
                "Action"
            } else {
                action.label
            };
            let width = (draw
                .label(&canvas, label, Style::FONT_SIZE_CAPTION, 400, OnSurface)
                .measure(&mut canvas, None)
                .width
                + 2.0 * pad)
                .min(inner_w);
            if x > 0.0 && x + width > inner_w {
                row += 1;
                x = 0.0;
            }
            actions.push((
                action.key,
                label,
                rect(x, row as f32 * (action_h + gap), width, action_h),
            ));
            x += width + xs;
        }
        let action_block = actions
            .last()
            .map_or(0.0, |(_, _, bounds)| gap + bottom(*bounds));
        let height = (2.0 * pad
            + icon.max(block)
            + action_block
            + if app_h > 0.0 { gap + app_h } else { 0.0 })
        .min(px(320.0))
        .ceil();
        ((title_h, body_h, app_h), actions, height)
    });
    render_popup(palette, style, w, height, frame, |canvas, bounds| {
        canvas.hit("toast", bounds, draw.input.control("toast"));
        let row = inset(bounds, pad, pad);
        if state.urgency == ToastUrgency::Critical {
            let accent_h = (bounds.height - 2.0 * pad).max(16.0);
            canvas.rect(
                rect(bounds.x + px(3.0), bounds.y + pad, px(3.0), accent_h),
                px(1.5),
                canvas.color(Error),
            );
        }
        if let Some(progress) = state
            .timeout_fraction
            .filter(|_| state.urgency != ToastUrgency::Critical)
        {
            let color = match state.urgency {
                ToastUrgency::Low => canvas.color(OnSurfaceVariant),
                ToastUrgency::Normal => canvas.color(Primary),
                ToastUrgency::Critical => canvas.color(Error),
            };
            let h = px(2.0);
            canvas.rect(
                rect(row.x, bottom(bounds) - h, row.width * unit(progress), h),
                h * 0.5,
                color,
            );
        }
        let icon_bounds = rect(row.x, row.y, icon, icon);
        if let Some(texture) = state.app_icon {
            canvas.image(
                icon_bounds,
                texture,
                ImageStyle {
                    fit_mode: ImageFitMode::Cover,
                    radius: canvas.theme.radius(
                        Style::RADIUS_MD
                            * if has_actions {
                                45.0 / 36.0
                            } else {
                                38.0 / 36.0
                            },
                    ),
                    ..ImageStyle::default()
                },
            );
        } else {
            canvas.glyph(
                icon_bounds,
                "bell",
                px(if has_actions { 24.0 } else { 20.0 }),
                canvas.color(OnSurfaceVariant),
            );
        }
        let x = right(icon_bounds) + gap;
        draw.label(
            canvas,
            state.summary,
            Style::FONT_SIZE_TITLE,
            700,
            OnSurface,
        )
        .multiline(TextWrap::Word, 2, true)
        .draw(canvas, rect(x, row.y, title_w, title_h));
        draw.icon(
            canvas,
            "dismiss",
            "close",
            rect(right(row) - close, row.y, close, close),
            ButtonVariant::Ghost,
            12.0,
        );
        draw.label(
            canvas,
            state.body,
            Style::FONT_SIZE_BODY,
            400,
            OnSurfaceVariant,
        )
        .multiline(TextWrap::Word, 3, true)
        .draw(canvas, rect(x, row.y + title_h + xs, text_w, body_h));
        let mut y = row.y + icon.max(title_h + if body_h > 0.0 { xs + body_h } else { 0.0 });
        let mut action_end = y;
        for (key, label, area) in actions {
            let id = format!("action:{key}");
            let button = rect(row.x + area.x, y + gap + area.y, area.width, area.height);
            draw.button(
                canvas,
                Button {
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                    ..Button::new(&id, label, ButtonVariant::Tonal)
                },
                button,
            );
            action_end = bottom(button);
        }
        y = action_end + gap;
        Label {
            align: TextAlign::End,
            ..draw.label(
                canvas,
                state.app,
                Style::FONT_SIZE_MINI,
                400,
                OnSurfaceVariant,
            )
        }
        .draw(canvas, rect(row.x, y, row.width, app_h));
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CalendarEvent<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub days: (u8, u8),
    pub color: Option<ColorF>,
    pub passed: bool,
    pub link: bool,
}

#[derive(Clone, Debug)]
pub struct CalendarState<'a> {
    pub year: i32,
    pub month: u8,
    pub month_name: Option<&'a str>,
    pub first_weekday: usize,
    pub weekday_names: [&'a str; 7],
    pub today: Option<u8>,
    pub selected: Option<u8>,
    pub events: &'a [CalendarEvent<'a>],
    pub hide_passed: bool,
    pub agenda_offset: f32,
    pub interaction: Interaction<'a>,
}

impl Default for CalendarState<'_> {
    fn default() -> Self {
        Self {
            year: 2025,
            month: 1,
            month_name: None,
            first_weekday: 0,
            weekday_names: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            today: None,
            selected: None,
            events: &[],
            hide_passed: false,
            agenda_offset: 0.0,
            interaction: Interaction::default(),
        }
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn first_day(year: i32, month: u8) -> usize {
    let y = i64::from(year) - i64::from(month <= 2);
    let m = i64::from(month) + if month <= 2 { 9 } else { -3 };
    (365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + 2)
        .rem_euclid(7) as usize
}

pub fn render_calendar_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &CalendarState<'_>,
) -> ParitySurface {
    use ColorRole::*;
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let gap = px(Style::SPACE_SM);
    let xs = px(Style::SPACE_XS);
    let day_size = px(32.0);
    let day_stride = px(36.0);
    let month = state.month.clamp(1, 12);
    let month_names = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month_name = state
        .month_name
        .unwrap_or(month_names[usize::from(month - 1)]);
    let heading = format!("{month_name} {}", state.year);
    let start = state.first_weekday % 7;
    let offset = (first_day(state.year, month) + 7 - start) % 7;
    let last = days_in_month(state.year, month);
    let prev = if month == 1 {
        days_in_month(state.year.saturating_sub(1), 12)
    } else {
        days_in_month(state.year, month - 1)
    };
    render_popup(
        palette,
        style,
        px(360.0),
        px(424.0),
        panel_frame(style),
        |canvas, bounds| {
            let inner = inset(bounds, px(Style::PANEL_PADDING), px(Style::PANEL_PADDING));
            let bar = rect(inner.x, inner.y, inner.width, day_size);
            draw.icon(
                canvas,
                "previous-month",
                "chevron-left",
                rect(bar.x, bar.y, day_size, day_size),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            draw.icon(
                canvas,
                "next-month",
                "chevron-right",
                rect(right(bar) - day_size, bar.y, day_size, day_size),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            centered(draw.label(canvas, &heading, Style::FONT_SIZE_TITLE, 700, Primary))
                .draw(canvas, inset(bar, day_size + gap, 0.0));
            let col_width = inner.width / 7.0;
            let weekdays_y = bottom(bar) + gap;
            let date_y = weekdays_y + px(24.0) + xs;
            for col in 0..7 {
                let weekday = (start + col) % 7;
                let x = inner.x + col as f32 * col_width;
                centered(draw.label(
                    canvas,
                    state.weekday_names[weekday],
                    Style::FONT_SIZE_CAPTION,
                    500,
                    if weekday >= 5 {
                        Secondary
                    } else {
                        OnSurfaceVariant
                    },
                ))
                .draw(canvas, rect(x, weekdays_y, col_width, px(24.0)));
            }
            for slot in 0..42 {
                let (shift, day) = if slot < offset {
                    (-1, usize::from(prev) + slot + 1 - offset)
                } else if slot >= offset + usize::from(last) {
                    (1, slot + 1 - offset - usize::from(last))
                } else {
                    (0, slot + 1 - offset)
                };
                let cell = rect(
                    inner.x + (slot % 7) as f32 * col_width,
                    date_y + (slot / 7) as f32 * day_stride,
                    col_width,
                    day_stride,
                );
                let button = center(cell, day_size, day_size);
                let id = if shift == 0 {
                    format!("day:{day}")
                } else {
                    format!("day:{shift}:{day}")
                };
                let control = draw.input.control(&id);
                let today = shift == 0 && state.today == Some(day as u8);
                let selected = shift == 0 && state.selected == Some(day as u8);
                let role = if today || selected {
                    canvas.rect(button, button.height * 0.5, canvas.color(Primary));
                    OnPrimary
                } else if control.hovered || control.focused {
                    canvas.rect(
                        button,
                        canvas.theme.radius(Style::RADIUS_MD),
                        canvas.color(Hover),
                    );
                    OnHover
                } else if shift == 0 {
                    OnSurface
                } else {
                    OnSurfaceVariant
                };
                let label = day.to_string();
                let mut label = centered(draw.label(
                    canvas,
                    &label,
                    Style::FONT_SIZE_BODY,
                    if today { 700 } else { 400 },
                    role,
                ));
                if shift != 0 {
                    label.color = label.color.map(|color| color.multiply_alpha(0.75));
                }
                label.draw(canvas, button);
                if shift == 0 {
                    let events: Vec<_> = state
                        .events
                        .iter()
                        .filter(|ev| (ev.days.0..=ev.days.1).contains(&(day as u8)))
                        .take(3)
                        .collect();
                    let d = px(3.0);
                    let spacing = px(2.0);
                    let width = (d + spacing) * events.len() as f32 - spacing;
                    for (i, ev) in events.into_iter().enumerate() {
                        let x = button.x + (button.width - width) * 0.5 + i as f32 * (d + spacing);
                        let color = ev
                            .color
                            .unwrap_or_else(|| {
                                canvas.color(if today || selected {
                                    OnPrimary
                                } else {
                                    Primary
                                })
                            })
                            .multiply_alpha(if ev.passed { 0.55 } else { 1.0 });
                        canvas.rect(rect(x, bottom(button) - xs - d, d, d), d * 0.5, color);
                    }
                }
                canvas.hit(&id, cell, control);
            }
            let agenda_y = date_y + 6.0 * day_stride + gap;
            draw.label(canvas, "Agenda", Style::FONT_SIZE_TITLE, 700, Primary)
                .draw(canvas, rect(inner.x, agenda_y, inner.width, px(22.0)));
            let top = agenda_y + px(22.0) + xs;
            paint_agenda(
                canvas,
                draw,
                rect(inner.x, top, inner.width, bottom(inner) - top),
                state,
            );
        },
    )
}

fn paint_agenda(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    view: Rect,
    state: &CalendarState<'_>,
) {
    use ColorRole::*;
    let px = |n| draw.px(n);
    let gap = px(Style::SPACE_SM);
    let dot = px(Style::SPACE_XS);
    let day = state.selected.or(state.today);
    let mut rows = Vec::new();
    let mut extent = 0.0;
    for (i, event) in state.events.iter().enumerate().filter(|(_, ev)| {
        day.is_none_or(|d| (ev.days.0..=ev.days.1).contains(&d))
            && !(state.hide_passed && ev.passed)
    }) {
        let link = if event.link {
            px(Style::CONTROL_HEIGHT_SM)
        } else {
            0.0
        };
        let w = (view.width - gap - dot - link).max(1.0);
        let title = draw
            .label(canvas, event.title, Style::FONT_SIZE_BODY, 400, OnSurface)
            .multiline(TextWrap::Word, 3, true);
        let detail = draw
            .label(
                canvas,
                event.detail,
                Style::FONT_SIZE_CAPTION,
                400,
                OnSurfaceVariant,
            )
            .multiline(TextWrap::Word, 2, true);
        let title_h = title.measure(canvas, Some(w)).height;
        let detail_h = detail.measure(canvas, Some(w)).height;
        let h = (title_h + detail_h).max(link).max(dot);
        rows.push((i, event, title, detail, title_h, detail_h, w, h, extent));
        extent += h + gap;
    }
    if rows.is_empty() {
        draw.label(
            canvas,
            "No events",
            Style::FONT_SIZE_BODY,
            400,
            OnSurfaceVariant,
        )
        .draw(canvas, rect(view.x, view.y, view.width, px(20.0)));
        return;
    }
    draw.scroll(
        canvas,
        "agenda-scroll",
        view,
        extent - gap,
        state.agenda_offset,
        |canvas, offset| {
            canvas.hit("agenda", view, ControlState::default());
            for (i, event, title, detail, title_h, detail_h, w, h, y) in rows {
                let y = view.y + y - offset;
                if y + h <= view.y || y >= bottom(view) {
                    continue;
                }
                let x = view.x + gap + dot;
                canvas.opacity(if event.passed { 0.55 } else { 1.0 }, |canvas| {
                    canvas.rect(
                        rect(view.x, y + ((title_h - dot) * 0.5).max(0.0), dot, dot),
                        dot * 0.5,
                        event.color.unwrap_or_else(|| canvas.color(Primary)),
                    );
                    title.draw(canvas, rect(x, y, w, title_h));
                    detail.draw(canvas, rect(x, y + title_h, w, detail_h));
                    if event.link {
                        let side = px(Style::CONTROL_HEIGHT_SM);
                        draw.icon(
                            canvas,
                            &format!("event-link:{i}"),
                            "external-link",
                            rect(right(view) - side, y, side, side),
                            ButtonVariant::Ghost,
                            Style::FONT_SIZE_CAPTION,
                        );
                    }
                });
            }
        },
    );
}
