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
    PowerProfile {
        label: &'a str,
        glyph: &'a str,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct OsdConfig {
    pub scale: f32,
    pub border: bool,
    pub border_color: Option<ColorF>,
    pub border_width: Option<f32>,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            scale: 1.0,
            border: true,
            border_color: None,
            border_width: None,
        }
    }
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
        OsdKind::PowerProfile { label, glyph } => {
            let g = match glyph {
                "leaf" => "leaf",
                "flame" => "flame",
                _ => "scale",
            };
            (g, label.to_owned(), None, false, false)
        }
    }
}

pub fn render_osd_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &OsdState<'_>,
) -> ParitySurface {
    render_osd_parity_configured(palette, style, state, &OsdConfig::default())
}

pub fn render_osd_parity_configured(
    palette: &Palette,
    style: &ExtraStyle,
    state: &OsdState<'_>,
    osd_config: &OsdConfig,
) -> ParitySurface {
    use ColorRole::*;
    let scaled_style = ExtraStyle {
        ui_scale: positive(style.ui_scale) * positive(osd_config.scale),
        ..style.clone()
    };
    let draw = Draw {
        style: &scaled_style,
        input: Interaction::default(),
    };
    let px = |n| draw.px(n);
    let (glyph, label, level, inactive, over) = osd_content(state.kind);
    let vertical = state.vertical && level.is_some();
    let width = if vertical {
        Style::CONTROL_HEIGHT + Style::SPACE_LG + Style::SPACE_MD
    } else {
        6.0 * Style::CONTROL_HEIGHT + Style::SPACE_MD + Style::SPACE_SM + Style::SPACE_XS
    };
    let height = if vertical {
        6.0 * Style::CONTROL_HEIGHT + Style::SPACE_LG + Style::SPACE_SM
    } else {
        Style::CONTROL_HEIGHT + Style::SPACE_SM
    };
    let base_frame = panel_frame(&scaled_style);
    let border = if !osd_config.border {
        None
    } else if let Some(col) = osd_config.border_color {
        let bw = osd_config
            .border_width
            .unwrap_or_else(|| px(Style::BORDER_WIDTH));
        let radius = px(Style::RADIUS_XL);
        let popup = PopupChrome::new(
            Size {
                width: px(width).round(),
                height: px(height).round(),
            },
            scaled_style.shadow,
            true,
            &scaled_style.runtime,
        );
        let (w, h) = popup.surface_size();
        let bounds = popup.content_rect();
        return render_surface(
            palette,
            &scaled_style,
            Size {
                width: w as f32,
                height: h as f32,
            },
            |canvas| {
                let r = canvas
                    .theme
                    .radius(radius)
                    .min(bounds.height.min(bounds.width) * 0.5);
                if popup.bleed().left > 0 {
                    shadow(canvas, &scaled_style, bounds, r, state.opacity);
                }
                canvas.frame(
                    bounds,
                    Radii::uniform(r),
                    canvas.color(Surface).multiply_alpha(state.opacity),
                    Some((col, bw)),
                );
                canvas.clipped(bounds, r, |canvas| {
                    paint_osd_inner(
                        canvas, draw, px, bounds, glyph, &label, level, inactive, over, vertical,
                    );
                });
            },
        );
    } else {
        base_frame
            .border
            .map(|(role, default_w)| (role, osd_config.border_width.unwrap_or(default_w)))
    };
    let frame = PopupFrame {
        opacity: state.opacity,
        border,
        ..base_frame
    };
    render_popup(
        palette,
        &scaled_style,
        px(width).round(),
        px(height).round(),
        frame,
        |canvas, bounds| {
            paint_osd_inner(
                canvas, draw, px, bounds, glyph, &label, level, inactive, over, vertical,
            );
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_osd_inner(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    px: impl Fn(f32) -> f32,
    bounds: Rect,
    glyph: &str,
    label: &str,
    level: Option<f32>,
    inactive: bool,
    over: bool,
    vertical: bool,
) {
    use ColorRole::*;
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
    let icon = px(Style::FONT_SIZE_TITLE + Style::BORDER_WIDTH * 4.0);
    let gap = px(Style::SPACE_SM + Style::SPACE_XS * 0.5);
    let bar_h = px(Style::SPACE_XS + 2.0 * Style::BORDER_WIDTH);
    let value = draw.label(canvas, label, Style::FONT_SIZE_BODY, 700, value_role);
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
    pub width: f32,
    pub scale: f32,
    pub border: bool,
    pub border_color: Option<ColorF>,
    pub border_width: Option<f32>,
    pub reply_active: bool,
    pub reply_input: Option<&'a TextInput>,
    pub reply_text: &'a str,
    pub reply_placeholder: &'a str,
    pub now_ms: u64,
    pub group_count: Option<u32>,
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
            width: 340.0,
            scale: 1.0,
            border: true,
            border_color: None,
            border_width: None,
            reply_active: false,
            reply_input: None,
            reply_text: "",
            reply_placeholder: "Reply...",
            now_ms: 0,
            group_count: None,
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
    let scaled_style = ExtraStyle {
        ui_scale: positive(style.ui_scale) * positive(state.scale),
        ..style.clone()
    };
    let draw = Draw {
        style: &scaled_style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let w = px(if state.width.is_finite() && state.width > 0.0 {
        state.width.max(160.0)
    } else {
        340.0
    });
    let pad = px(Style::SPACE_MD);
    let gap = px(Style::SPACE_SM);
    let xs = px(Style::SPACE_XS);
    let close = px(26.0);
    let inner_w = w - 2.0 * pad;
    let action_h = px(Style::CONTROL_HEIGHT_SM);
    let has_actions = state
        .actions
        .iter()
        .any(|a| !a.key.is_empty() && a.key != "default");
    let icon = px(if has_actions { 45.0 } else { 38.0 });
    let text_w = inner_w - icon - gap;
    let title_w = text_w - close - gap;
    let base_frame = panel_frame(&scaled_style);
    let border_spec = if !state.border {
        None
    } else if state.urgency == ToastUrgency::Critical {
        Some((Error, px(Style::EMPHASIZED_BORDER_WIDTH)))
    } else {
        base_frame
            .border
            .map(|(role, default_w)| (role, state.border_width.unwrap_or(default_w)))
    };
    let frame = PopupFrame {
        opacity: state.opacity,
        border: border_spec,
        ..base_frame
    };
    let reply_h = if state.reply_active {
        px(Style::CONTROL_HEIGHT)
    } else {
        0.0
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
        canvas.text_scale = positive(scaled_style.buffer_scale);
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
        let reply_block = if state.reply_active {
            gap + reply_h
        } else {
            0.0
        };
        let has_group_badge = state.group_count.is_some_and(|c| c > 1);
        let footer_h = if has_group_badge {
            app_h.max(px(22.0))
        } else {
            app_h
        };
        let height = (2.0 * pad
            + icon.max(block)
            + action_block
            + reply_block
            + if footer_h > 0.0 { gap + footer_h } else { 0.0 })
        .min(px(360.0))
        .ceil();
        ((title_h, body_h, app_h), actions, height)
    });
    let paint_toast = |canvas: &mut ControlCanvas<'_>, bounds: Rect| {
        canvas.hit("toast", bounds, draw.input.control("toast"));
        let row = inset(bounds, pad, pad);
        let progress = state
            .timeout_fraction
            .or((state.urgency == ToastUrgency::Critical).then_some(1.0));
        if let Some(progress) = progress {
            let color = match state.urgency {
                ToastUrgency::Low => canvas.color(OnSurface).multiply_alpha(0.9),
                ToastUrgency::Normal => canvas.color(Primary),
                ToastUrgency::Critical => canvas.color(Error),
            };
            let h = px(3.0);
            canvas.rect(
                rect(row.x, bounds.y, row.width * unit(progress), h),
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
            "close",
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
        y = action_end;
        if state.reply_active {
            y += gap;
            let btn_w = reply_h;
            let input_w = (row.width - 2.0 * btn_w - 2.0 * xs).max(1.0);
            let mut input = state.reply_input.cloned().unwrap_or_else(|| {
                let mut ti = TextInput::new(state.reply_text);
                ti.focus(true, state.now_ms);
                ti
            });
            if input.placeholder.is_empty() {
                input.placeholder = state.reply_placeholder.to_owned();
            }
            let mut rstate = draw.input.control("reply-input");
            rstate.focused = true;
            input.draw(
                canvas,
                "reply-input",
                rect(row.x, y, input_w, reply_h),
                TextInputStyle {
                    font_family: &scaled_style.font_family,
                    surface_opacity: scaled_style.card_opacity,
                    ..TextInputStyle::default()
                },
                rstate,
                state.now_ms,
            );
            draw.icon(
                canvas,
                "reply-send",
                "send",
                rect(row.x + input_w + xs, y, btn_w, reply_h),
                ButtonVariant::Primary,
                Style::FONT_SIZE_BODY,
            );
            draw.icon(
                canvas,
                "reply-cancel",
                "x",
                rect(right(row) - btn_w, y, btn_w, reply_h),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            y += reply_h;
        }
        y += gap;
        let mut badge_offset = 0.0;
        let badge_h = app_h.max(px(22.0));
        if let Some(count) = state.group_count.filter(|&c| c > 1) {
            let badge_text = format!("+{count}");
            let bw = px(34.0);
            let badge = rect(row.x, y, bw, badge_h);
            canvas.rect(badge, badge.height * 0.5, canvas.color(PrimaryContainer));
            centered(draw.label(
                canvas,
                &badge_text,
                Style::FONT_SIZE_MINI,
                700,
                OnPrimaryContainer,
            ))
            .draw(canvas, badge);
            badge_offset = bw + gap;
        }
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
        .draw(
            canvas,
            rect(
                row.x + badge_offset,
                y,
                (row.width - badge_offset).max(1.0),
                if badge_offset > 0.0 { badge_h } else { app_h },
            ),
        );
    };
    if state.border {
        if let Some(custom_col) = state
            .border_color
            .filter(|_| state.urgency != ToastUrgency::Critical)
        {
            let bw = state
                .border_width
                .unwrap_or_else(|| px(Style::BORDER_WIDTH));
            let popup = PopupChrome::new(
                Size { width: w, height },
                scaled_style.shadow,
                true,
                &scaled_style.runtime,
            );
            let (sw, sh) = popup.surface_size();
            let bounds = popup.content_rect();
            return render_surface(
                palette,
                &scaled_style,
                Size {
                    width: sw as f32,
                    height: sh as f32,
                },
                |canvas| {
                    let r = canvas
                        .theme
                        .radius(Style::RADIUS_XL)
                        .min(bounds.height.min(bounds.width) * 0.5);
                    if popup.bleed().left > 0 {
                        shadow(canvas, &scaled_style, bounds, r, state.opacity);
                    }
                    canvas.frame(
                        bounds,
                        Radii::uniform(r),
                        canvas.color(Surface).multiply_alpha(state.opacity),
                        Some((custom_col, bw)),
                    );
                    canvas.clipped(bounds, r, |canvas| paint_toast(canvas, bounds));
                },
            );
        }
    }
    render_popup(palette, &scaled_style, w, height, frame, paint_toast)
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
    pub show_week_numbers: bool,
    pub show_today_button: bool,
    pub agenda_offset: f32,
    pub month_offset_x: f32,
    pub month_fade: f32,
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
            show_week_numbers: false,
            show_today_button: true,
            agenda_offset: 0.0,
            month_offset_x: 0.0,
            month_fade: 0.0,
            interaction: Interaction::default(),
        }
    }
}

fn cal_days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month = i32::from(month);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i32::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    i64::from(era * 146097 + day_of_era - 719468)
}

fn cal_iso_week(year: i32, month: u8, day: u8) -> u8 {
    let ordinal_days = cal_days_from_civil(year, month, day);
    let jan1 = cal_days_from_civil(year, 1, 1);
    let doy = (ordinal_days - jan1) as i32 + 1;
    let dow = ((ordinal_days + 3).rem_euclid(7) + 1) as i32;
    let week = (doy - dow + 10) / 7;
    if week < 1 {
        let prev_dec31 = cal_days_from_civil(year - 1, 12, 31);
        let prev_jan1 = cal_days_from_civil(year - 1, 1, 1);
        let prev_doy = (prev_dec31 - prev_jan1) as i32 + 1;
        let prev_dow = ((prev_dec31 + 3).rem_euclid(7) + 1) as i32;
        ((prev_doy - prev_dow + 10) / 7).clamp(1, 53) as u8
    } else if week > 52 {
        let dec31 = cal_days_from_civil(year, 12, 31);
        let dec31_dow = ((dec31 + 3).rem_euclid(7) + 1) as i32;
        if dec31_dow < 4 {
            1
        } else {
            53
        }
    } else {
        week as u8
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
            let is_off_today =
                state.show_today_button && (state.today.is_none() || state.selected != state.today);
            let today_w = if is_off_today { px(52.0) } else { 0.0 };
            let title_x = bar.x + day_size + gap;
            let title_right =
                right(bar) - day_size - gap - if is_off_today { today_w + xs } else { 0.0 };
            let title_box = rect(title_x, bar.y, (title_right - title_x).max(1.0), bar.height);
            centered(draw.label(canvas, &heading, Style::FONT_SIZE_TITLE, 700, Primary))
                .draw(canvas, title_box);
            if state.show_today_button {
                canvas.hit("today", title_box, draw.input.control("today"));
            }
            if is_off_today {
                let today_h = px(24.0).min(day_size);
                let today_rect = rect(
                    right(bar) - day_size - gap - today_w,
                    bar.y + (day_size - today_h) * 0.5,
                    today_w,
                    today_h,
                );
                draw.button(
                    canvas,
                    Button {
                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                        ..Button::new("today", "Today", ButtonVariant::Tonal)
                    },
                    today_rect,
                );
            }
            let wk_w = if state.show_week_numbers {
                px(24.0)
            } else {
                0.0
            };
            let grid_x = inner.x + wk_w;
            let col_width = (inner.width - wk_w) / 7.0;
            let weekdays_y = bottom(bar) + gap;
            let date_y = weekdays_y + px(24.0) + xs;
            for col in 0..7 {
                let weekday = (start + col) % 7;
                let x = grid_x + col as f32 * col_width;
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
            let month_opacity = (1.0 - state.month_fade.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let grid_clip = rect(inner.x, date_y, inner.width, 6.0 * day_stride);
            let draw_days = |canvas: &mut ControlCanvas<'_>| {
                for slot in 0..42 {
                    let (shift, day) = if slot < offset {
                        (-1, usize::from(prev) + slot + 1 - offset)
                    } else if slot >= offset + usize::from(last) {
                        (1, slot + 1 - offset - usize::from(last))
                    } else {
                        (0, slot + 1 - offset)
                    };
                    if slot % 7 == 0 && state.show_week_numbers {
                        let (wy, wm, wd) = if shift < 0 {
                            if month == 1 {
                                (state.year.saturating_sub(1), 12, day as u8)
                            } else {
                                (state.year, month - 1, day as u8)
                            }
                        } else if shift > 0 {
                            if month == 12 {
                                (state.year.saturating_add(1), 1, day as u8)
                            } else {
                                (state.year, month + 1, day as u8)
                            }
                        } else {
                            (state.year, month, day as u8)
                        };
                        let wk = cal_iso_week(wy, wm, wd);
                        let wk_str = wk.to_string();
                        centered(draw.label(
                            canvas,
                            &wk_str,
                            Style::FONT_SIZE_MINI,
                            400,
                            OnSurfaceVariant,
                        ))
                        .draw(
                            canvas,
                            rect(
                                inner.x,
                                date_y + (slot / 7) as f32 * day_stride,
                                wk_w,
                                day_stride,
                            ),
                        );
                    }
                    let cell = rect(
                        grid_x + (slot % 7) as f32 * col_width,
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
                    let role = if selected {
                        canvas.rect(button, button.height * 0.5, canvas.color(Primary));
                        OnPrimary
                    } else if control.hovered || control.focused {
                        canvas.rect(
                            button,
                            canvas.theme.radius(Style::RADIUS_MD),
                            canvas.color(Hover),
                        );
                        OnHover
                    } else if today {
                        Primary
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
                        if today || selected { 700 } else { 400 },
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
                            let x =
                                button.x + (button.width - width) * 0.5 + i as f32 * (d + spacing);
                            let color = ev
                                .color
                                .unwrap_or_else(|| {
                                    canvas.color(if selected { OnPrimary } else { Primary })
                                })
                                .multiply_alpha(if ev.passed { 0.55 } else { 1.0 });
                            canvas.rect(rect(x, bottom(button) - xs - d, d, d), d * 0.5, color);
                        }
                    }
                    canvas.hit(&id, cell, control);
                }
            };
            if month_opacity < 0.999 || state.month_offset_x.abs() > 0.01 {
                canvas.clipped(grid_clip, 0.0, |canvas| {
                    canvas.opacity(month_opacity, |canvas| {
                        canvas.translated(state.month_offset_x, 0.0, draw_days);
                    });
                });
            } else {
                draw_days(canvas);
            }
            let agenda_y = date_y + 6.0 * day_stride + gap;
            let agenda_h = px(22.0);
            let active_day = state.selected.or(state.today);
            let agenda_count = state
                .events
                .iter()
                .filter(|ev| {
                    active_day.is_none_or(|d| (ev.days.0..=ev.days.1).contains(&d))
                        && !(state.hide_passed && ev.passed)
                })
                .count();
            let mut agenda_title_w = inner.width;
            if agenda_count > 0 {
                let count_text = agenda_count.to_string();
                let count_label = centered(draw.label(
                    canvas,
                    &count_text,
                    Style::FONT_SIZE_MINI,
                    700,
                    OnSurfaceVariant,
                ));
                let pill_h = px(18.0).min(agenda_h);
                let pill_w = (count_label.measure(canvas, None).width + px(10.0)).max(px(20.0));
                let pill_rect = rect(
                    right(inner) - pill_w,
                    agenda_y + (agenda_h - pill_h) * 0.5,
                    pill_w,
                    pill_h,
                );
                canvas.rect(pill_rect, pill_h * 0.5, canvas.color(SurfaceContainerHigh));
                count_label.draw(canvas, pill_rect);
                agenda_title_w = (inner.width - pill_w - xs).max(1.0);
            }
            draw.label(canvas, "Agenda", Style::FONT_SIZE_TITLE, 700, Primary)
                .draw(canvas, rect(inner.x, agenda_y, agenda_title_w, agenda_h));
            let top = agenda_y + agenda_h + xs;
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
        "agenda-scrollbar",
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

#[cfg(test)]
mod calendar_tests {
    use super::*;

    #[test]
    fn calendar_off_today_shows_today_button_and_agenda_count() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let events = [
            CalendarEvent {
                title: "Standup",
                detail: "Room A",
                days: (10, 10),
                color: None,
                passed: false,
                link: true,
            },
            CalendarEvent {
                title: "Design Review",
                detail: "Online",
                days: (10, 10),
                color: None,
                passed: false,
                link: false,
            },
        ];
        let (scene, hits) = render_calendar_parity(
            &palette,
            &style,
            &CalendarState {
                year: 2026,
                month: 5,
                today: None,
                selected: Some(10),
                events: &events,
                ..CalendarState::default()
            },
        );
        let today_hits: Vec<_> = hits.iter().filter(|h| h.id == "today").collect();
        assert!(today_hits.len() >= 2);
        let prev = hits
            .iter()
            .find(|h| h.id == "previous-month")
            .expect("prev");
        let next = hits.iter().find(|h| h.id == "next-month").expect("next");
        for hit in &today_hits {
            assert!(hit.rect.x >= prev.rect.x + prev.rect.width);
            assert!(hit.rect.x + hit.rect.width <= next.rect.x);
            assert!(hit.rect.x + hit.rect.width <= scene.width as f32 + 1.0);
        }
        assert!(hits.iter().any(|h| h.id == "event-link:0"));
    }
}
