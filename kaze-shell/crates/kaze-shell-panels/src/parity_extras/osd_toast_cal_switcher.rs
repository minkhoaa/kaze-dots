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
    Custom {
        icon: &'a str,
        text: &'a str,
        progress: Option<f32>,
        inactive: bool,
    },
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
    Toggle {
        glyph: &'a str,
        label: &'a str,
        enabled: bool,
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

fn osd_content(kind: OsdKind<'_>) -> (&str, String, Option<f32>, bool, bool) {
    match kind {
        OsdKind::Custom {
            icon,
            text,
            progress,
            inactive,
        } => (icon, text.to_owned(), progress, inactive, false),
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
        OsdKind::Toggle {
            glyph,
            label,
            enabled,
        } => {
            let g = match glyph {
                "wifi" => "wifi",
                "wifi-off" => "wifi-off",
                "bluetooth" => "bluetooth",
                "bluetooth-off" => "bluetooth-off",
                "coffee" => "coffee",
                "coffee-off" => "coffee-off",
                "moon" => "moon",
                "sun" => "sun",
                "bell" => "bell",
                "bell-off" => "bell-off",
                _ => "info-circle",
            };
            (g, label.to_owned(), None, !enabled, false)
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
    let expressive = draw.expressive();
    let (glyph, label, level, inactive, over) = osd_content(state.kind);
    let vertical = state.vertical && level.is_some();
    let width = if expressive {
        if vertical {
            62.0
        } else if level.is_some() {
            276.0
        } else {
            let measured = with_exact_text(|engine| {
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
                draw.label(&canvas, &label, Style::FONT_SIZE_BODY, 700, OnSurface)
                    .measure(&mut canvas, None)
                    .width
                    / positive(scaled_style.ui_scale)
            });
            (34.0 + 10.0 + measured + 32.0).clamp(168.0, 320.0)
        }
    } else if vertical {
        Style::CONTROL_HEIGHT + Style::SPACE_LG + Style::SPACE_MD
    } else {
        6.0 * Style::CONTROL_HEIGHT + Style::SPACE_MD + Style::SPACE_SM + Style::SPACE_XS
    };
    let height = if expressive {
        if vertical {
            244.0
        } else if level.is_some() {
            56.0
        } else {
            52.0
        }
    } else if vertical {
        6.0 * Style::CONTROL_HEIGHT + Style::SPACE_LG + Style::SPACE_SM
    } else {
        Style::CONTROL_HEIGHT + Style::SPACE_SM
    };
    let base_frame = panel_frame(&scaled_style);
    let fill_role = if expressive {
        SurfaceContainer
    } else {
        Surface
    };
    let border = if !osd_config.border || (expressive && !scaled_style.runtime.popup_borders) {
        None
    } else if let Some(col) = osd_config.border_color {
        let bw = osd_config
            .border_width
            .unwrap_or_else(|| px(Style::BORDER_WIDTH));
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
                let r = if expressive {
                    bounds.height.min(bounds.width) * 0.5
                } else {
                    canvas
                        .theme
                        .radius(base_frame.radius)
                        .min(bounds.height.min(bounds.width) * 0.5)
                };
                if popup.bleed().left > 0 {
                    shadow(canvas, &scaled_style, bounds, r, state.opacity);
                }
                canvas.frame(
                    bounds,
                    Radii::uniform(r),
                    canvas.color(fill_role).multiply_alpha(state.opacity),
                    (bw > 0.0).then_some((col, bw)),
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
        fill: fill_role,
        border,
        pill: expressive,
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

fn horizontal_osd_widths(available: f32, label_width: f32, min_track: f32) -> (f32, f32) {
    let available = available.max(0.0);
    let label_width = label_width.min((available - min_track).max(0.0));
    (available - label_width, label_width)
}

#[allow(clippy::too_many_arguments)]
fn paint_osd_expressive(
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
    let (badge_bg, badge_fg, fill_role, handle_fg, value_role) = if inactive {
        (
            SurfaceContainerHigh,
            OnSurfaceVariant,
            OnSurfaceVariant,
            SurfaceContainer,
            OnSurfaceVariant,
        )
    } else if over {
        (ErrorContainer, OnErrorContainer, Error, OnError, Error)
    } else {
        (
            PrimaryContainer,
            OnPrimaryContainer,
            Primary,
            OnPrimary,
            OnSurface,
        )
    };
    let fill_color = if inactive {
        canvas.color(fill_role).multiply_alpha(0.35)
    } else {
        canvas.color(fill_role)
    };
    if vertical {
        let inner = inset(bounds, px(Style::SPACE_SM), px(10.0));
        let badge_d = px(38.0).min(inner.width);
        let badge = rect(
            inner.x + (inner.width - badge_d) * 0.5,
            inner.y,
            badge_d,
            badge_d,
        );
        canvas.rect(badge, badge_d * 0.5, canvas.color(badge_bg));
        canvas.glyph(badge, glyph, px(18.0), canvas.color(badge_fg));

        let value = draw.label(canvas, label, Style::FONT_SIZE_CAPTION, 700, value_role);
        let value_h = value.measure(canvas, Some(inner.width)).height;
        let value_box = rect(inner.x, bottom(inner) - value_h, inner.width, value_h);
        centered(value).draw(canvas, value_box);

        let gap = px(10.0);
        let track_w = px(30.0).min(inner.width);
        let track_top = bottom(badge) + gap;
        let track_h = (value_box.y - gap - track_top).max(px(24.0));
        let track = rect(
            inner.x + (inner.width - track_w) * 0.5,
            track_top,
            track_w,
            track_h,
        );
        let track_r = track_w * 0.5;
        canvas.rect(track, track_r, canvas.color(SurfaceContainerHighest));
        let t = unit(level.unwrap_or_default());
        if t > 0.001 {
            let fill_h = (track.height * t).max(track_w * 0.45).min(track.height);
            let fill_rect = rect(track.x, bottom(track) - fill_h, track.width, fill_h);
            canvas.clipped(track, track_r, |canvas| {
                canvas.rect(fill_rect, track_r, fill_color);
            });
            if !inactive && fill_h >= track_w {
                let ind_w = px(12.0).min(track.width * 0.45);
                let ind_h = px(3.0);
                let ind = rect(
                    fill_rect.x + (fill_rect.width - ind_w) * 0.5,
                    fill_rect.y + px(7.0),
                    ind_w,
                    ind_h,
                );
                canvas.rect(
                    ind,
                    ind_h * 0.5,
                    canvas.color(handle_fg).multiply_alpha(0.85),
                );
            }
        }
    } else if let Some(level) = level {
        let inner = inset(bounds, px(10.0), px(Style::SPACE_SM));
        let badge_d = px(38.0).min(inner.height);
        let badge = rect(
            inner.x,
            inner.y + (inner.height - badge_d) * 0.5,
            badge_d,
            badge_d,
        );
        canvas.rect(badge, badge_d * 0.5, canvas.color(badge_bg));
        canvas.glyph(badge, glyph, px(19.0), canvas.color(badge_fg));

        let value = draw.label(canvas, label, Style::FONT_SIZE_BODY, 700, value_role);
        let reserve = draw
            .label(canvas, "100%", Style::FONT_SIZE_BODY, 700, value_role)
            .measure(canvas, None)
            .width;
        let gap = px(Style::SPACE_MD);
        let track_h = px(20.0).min(inner.height);
        let track_x = right(badge) + gap;
        let (track_w, value_w) = horizontal_osd_widths(
            right(inner) - gap - track_x,
            reserve.max(value.measure(canvas, None).width),
            px(48.0),
        );
        let track = rect(
            track_x,
            inner.y + (inner.height - track_h) * 0.5,
            track_w,
            track_h,
        );
        let track_r = track_h * 0.5;
        canvas.rect(track, track_r, canvas.color(SurfaceContainerHighest));
        let t = unit(level);
        if t > 0.001 {
            let fill_w = (track.width * t).max(track_h * 0.45).min(track.width);
            let fill_rect = rect(track.x, track.y, fill_w, track.height);
            canvas.clipped(track, track_r, |canvas| {
                canvas.rect(fill_rect, track_r, fill_color);
            });
            if !inactive && fill_w >= track_h {
                let ind_w = px(3.0);
                let ind_h = px(10.0).min(track.height * 0.5);
                let ind = rect(
                    right(fill_rect) - px(7.0) - ind_w,
                    fill_rect.y + (fill_rect.height - ind_h) * 0.5,
                    ind_w,
                    ind_h,
                );
                canvas.rect(
                    ind,
                    ind_w * 0.5,
                    canvas.color(handle_fg).multiply_alpha(0.85),
                );
            }
        }
        Label {
            align: TextAlign::End,
            ..value
        }
        .draw(
            canvas,
            rect(right(inner) - value_w, inner.y, value_w, inner.height),
        );
    } else {
        let inner = inset(bounds, px(Style::SPACE_MD), px(Style::SPACE_SM));
        let badge_d = px(34.0).min(inner.height);
        let gap = px(10.0);
        let value = draw.label(canvas, label, Style::FONT_SIZE_BODY, 700, value_role);
        let w = value
            .measure(canvas, None)
            .width
            .min((inner.width - badge_d - gap).max(0.0));
        let row = center(inner, badge_d + gap + w, inner.height);
        let badge = rect(
            row.x,
            row.y + (row.height - badge_d) * 0.5,
            badge_d,
            badge_d,
        );
        canvas.rect(badge, badge_d * 0.5, canvas.color(badge_bg));
        canvas.glyph(badge, glyph, px(17.0), canvas.color(badge_fg));
        value.draw(canvas, rect(right(badge) + gap, row.y, w, row.height));
    }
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
    if draw.expressive() {
        paint_osd_expressive(
            canvas, draw, px, bounds, glyph, label, level, inactive, over, vertical,
        );
        return;
    }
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
        let track_x = inner.x + icon + gap;
        let (track_w, value_w) = horizontal_osd_widths(
            right(inner) - gap - track_x,
            reserve.max(value.measure(canvas, None).width),
            px(48.0),
        );
        let bar_area = rect(track_x, inner.y, track_w, inner.height);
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
    pub expanded: bool,
    pub can_mute_app: bool,
    pub group_expanded: bool,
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
            expanded: false,
            can_mute_app: false,
            group_expanded: false,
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
    let expressive = draw.expressive();
    let w = px(if state.width.is_finite() && state.width > 0.0 {
        state.width.max(160.0)
    } else {
        340.0
    });
    let pad = px(if expressive {
        Style::SPACE_LG
    } else {
        Style::SPACE_MD
    });
    let gap = px(if expressive { 10.0 } else { Style::SPACE_SM });
    let xs = px(Style::SPACE_XS);
    let close = px(if expressive { 28.0 } else { 26.0 });
    let inner_w = w - 2.0 * pad;
    let action_h = px(Style::CONTROL_HEIGHT_SM);
    let has_actions = state
        .actions
        .iter()
        .any(|a| !a.key.is_empty() && a.key != "default");
    let icon = px(if expressive {
        44.0
    } else if has_actions {
        45.0
    } else {
        38.0
    });
    let text_w = (inner_w - icon - gap).max(1.0);
    let title_w = (text_w - close - gap).max(1.0);
    let base_frame = panel_frame(&scaled_style);
    let toast_fill = if expressive {
        if state.urgency == ToastUrgency::Critical {
            ErrorContainer
        } else {
            SurfaceContainer
        }
    } else {
        Surface
    };
    let border_spec = if !state.border || (expressive && !scaled_style.runtime.popup_borders) {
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
        fill: toast_fill,
        border: border_spec,
        ..base_frame
    };
    let reply_h = if state.reply_active {
        px(Style::CONTROL_HEIGHT)
    } else {
        0.0
    };
    let progress = state
        .timeout_fraction
        .or((state.urgency == ToastUrgency::Critical).then_some(1.0));
    let progress_block = if expressive && progress.is_some() {
        px(Style::SPACE_SM + 4.0)
    } else {
        0.0
    };
    let ((title_h, body_h, app_h, body_truncatable), actions, height) = with_exact_text(|engine| {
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
        canvas.theme.content_scale = positive(scaled_style.ui_scale);
        canvas.theme.font_scale = positive(scaled_style.font_scale);
        canvas.font_family.clone_from(&scaled_style.font_family);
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
        let body_clamped_h = measure(
            &mut canvas,
            state.body,
            Style::FONT_SIZE_BODY,
            400,
            3,
            text_w,
        );
        let body_full_h = measure(
            &mut canvas,
            state.body,
            Style::FONT_SIZE_BODY,
            400,
            12,
            text_w,
        );
        let body_truncatable = !state.body.is_empty() && body_full_h > body_clamped_h + 1.0;
        let body_h = if state.expanded {
            body_full_h
        } else {
            body_clamped_h
        };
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
            let width = if expressive {
                draw.label(&canvas, label, Style::FONT_SIZE_CAPTION, 700, OnSurface)
                    .measure(&mut canvas, None)
                    .width
                    + 2.0 * pad
            } else {
                Button {
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                    ..Button::new(action.key, label, ButtonVariant::Tonal)
                }
                .measure(&mut canvas)
                .width
            }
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
            x += width + if expressive { px(6.0) } else { xs };
        }
        let reply_block = if state.reply_active {
            gap + reply_h
        } else {
            0.0
        };
        let has_group_badge = state.group_count.is_some_and(|c| c > 1);
        let has_footer_controls =
            has_group_badge || body_truncatable || state.expanded || state.can_mute_app;
        let footer_h = if has_footer_controls {
            app_h.max(px(22.0))
        } else {
            app_h
        };
        let footer_block = if footer_h > 0.0 { gap + footer_h } else { 0.0 };
        let max_h = px(if state.expanded { 520.0 } else { 380.0 });
        let base_h = 2.0 * pad + icon.max(block) + reply_block + footer_block + progress_block;
        let max_action_block = (max_h - base_h).max(0.0);
        actions.retain(|(_, _, area)| gap + bottom(*area) <= max_action_block + 0.5);
        let action_block = actions
            .last()
            .map_or(0.0, |(_, _, bounds)| gap + bottom(*bounds));
        let height = (base_h + action_block).min(max_h).ceil();
        ((title_h, body_h, app_h, body_truncatable), actions, height)
    });
    let paint_toast = |canvas: &mut ControlCanvas<'_>, bounds: Rect| {
        canvas.hit("toast", bounds, draw.input.control("toast"));
        let row = inset(bounds, pad, pad);
        let critical_tonal = expressive && state.urgency == ToastUrgency::Critical;
        let (title_role, body_role, meta_role) = if critical_tonal {
            (OnErrorContainer, OnErrorContainer, OnErrorContainer)
        } else {
            (OnSurface, OnSurfaceVariant, OnSurfaceVariant)
        };
        if !expressive {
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
        }
        let icon_bounds = rect(row.x, row.y, icon, icon);
        if let Some(texture) = state.app_icon {
            let img_radius = if expressive {
                px(14.0).min(icon * 0.45)
            } else {
                canvas.theme.radius(
                    Style::RADIUS_MD
                        * if has_actions {
                            45.0 / 36.0
                        } else {
                            38.0 / 36.0
                        },
                )
            };
            if expressive {
                canvas.rect(
                    icon_bounds,
                    img_radius,
                    if critical_tonal {
                        canvas.color(OnErrorContainer).multiply_alpha(0.14)
                    } else {
                        canvas.color(SurfaceContainerHigh)
                    },
                );
            }
            canvas.image(
                icon_bounds,
                texture,
                ImageStyle {
                    fit_mode: ImageFitMode::Cover,
                    radius: img_radius,
                    ..ImageStyle::default()
                },
            );
        } else if expressive {
            let (badge_bg, badge_fg) = match state.urgency {
                ToastUrgency::Critical => (Error, OnError),
                ToastUrgency::Low => (SurfaceContainerHigh, OnSurfaceVariant),
                ToastUrgency::Normal => (PrimaryContainer, OnPrimaryContainer),
            };
            canvas.rect(icon_bounds, icon * 0.5, canvas.color(badge_bg));
            canvas.glyph(icon_bounds, "bell", px(20.0), canvas.color(badge_fg));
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
            title_role,
        )
        .multiline(TextWrap::Word, 2, true)
        .draw(canvas, rect(x, row.y, title_w, title_h));
        let close_rect = rect(right(row) - close, row.y, close, close);
        if expressive {
            let close_ctrl = draw.input.control("close");
            let close_bg = if critical_tonal {
                canvas
                    .color(OnErrorContainer)
                    .multiply_alpha(if close_ctrl.hovered { 0.2 } else { 0.1 })
            } else if close_ctrl.hovered || close_ctrl.pressed {
                canvas.color(Hover)
            } else {
                canvas.color(SurfaceContainerHigh)
            };
            canvas.rect(close_rect, close * 0.5, close_bg);
            canvas.glyph(
                close_rect,
                "close",
                px(12.0),
                canvas.color(if critical_tonal {
                    OnErrorContainer
                } else if close_ctrl.hovered || close_ctrl.pressed {
                    OnHover
                } else {
                    OnSurfaceVariant
                }),
            );
            canvas.hit("close", close_rect, close_ctrl);
        } else {
            draw.icon(
                canvas,
                "close",
                "close",
                close_rect,
                ButtonVariant::Ghost,
                12.0,
            );
        }
        let mut body_label = draw
            .label(canvas, state.body, Style::FONT_SIZE_BODY, 400, body_role)
            .multiline(TextWrap::Word, if state.expanded { 12 } else { 3 }, true);
        if critical_tonal {
            body_label.color = body_label.color.map(|c| c.multiply_alpha(0.88));
        }
        body_label.draw(canvas, rect(x, row.y + title_h + xs, text_w, body_h));
        let mut y = row.y + icon.max(title_h + if body_h > 0.0 { xs + body_h } else { 0.0 });
        let mut action_end = y;
        for (key, label, area) in actions {
            let id = format!("action:{key}");
            let button = rect(row.x + area.x, y + gap + area.y, area.width, area.height);
            if expressive {
                let ctrl = draw.input.control(&id);
                let (bg, fg) = if ctrl.pressed {
                    if critical_tonal {
                        let c = canvas.color(Error);
                        let f = canvas.color(OnError);
                        (c.lerp_srgb(f, 0.12), f)
                    } else {
                        (canvas.color(Primary), canvas.color(OnPrimary))
                    }
                } else if ctrl.hovered || ctrl.focused {
                    (
                        canvas.color(if critical_tonal {
                            Error
                        } else {
                            PrimaryContainer
                        }),
                        canvas.color(if critical_tonal {
                            OnError
                        } else {
                            OnPrimaryContainer
                        }),
                    )
                } else if critical_tonal {
                    (
                        canvas.color(OnErrorContainer).multiply_alpha(0.16),
                        canvas.color(OnErrorContainer),
                    )
                } else {
                    (canvas.color(SurfaceContainerHigh), canvas.color(OnSurface))
                };
                canvas.rect(button, button.height * 0.5, bg);
                let mut text =
                    centered(draw.label(canvas, label, Style::FONT_SIZE_CAPTION, 700, OnSurface));
                text.color = Some(fg);
                text.draw(canvas, inset(button, px(Style::SPACE_SM), 0.0));
                canvas.hit(&id, button, ctrl);
            } else {
                draw.button(
                    canvas,
                    Button {
                        font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                        ..Button::new(&id, label, ButtonVariant::Tonal)
                    },
                    button,
                );
            }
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
            let input_rect = rect(row.x, y, input_w, reply_h);
            if expressive {
                canvas.rect(
                    input_rect,
                    reply_h * 0.5,
                    canvas
                        .color(SurfaceContainerHighest)
                        .multiply_alpha(scaled_style.card_opacity),
                );
            }
            input.draw(
                canvas,
                "reply-input",
                input_rect,
                TextInputStyle {
                    font_family: &scaled_style.font_family,
                    frame_visible: !expressive,
                    surface_opacity: scaled_style.card_opacity,
                    ..TextInputStyle::default()
                },
                rstate,
                state.now_ms,
            );
            let send_rect = rect(row.x + input_w + xs, y, btn_w, reply_h);
            if critical_tonal {
                let send_ctrl = draw.input.control("reply-send");
                let bg = canvas.color(Error);
                let fg = canvas.color(OnError);
                let fill = if send_ctrl.pressed {
                    bg.lerp_srgb(fg, 0.16)
                } else if send_ctrl.hovered {
                    bg.lerp_srgb(fg, 0.08)
                } else {
                    bg
                };
                canvas.rect(send_rect, send_rect.height * 0.5, fill);
                canvas.glyph(send_rect, "arrow-up", px(Style::FONT_SIZE_BODY), fg);
                canvas.hit("reply-send", send_rect, send_ctrl);
            } else {
                draw.icon(
                    canvas,
                    "reply-send",
                    "arrow-up",
                    send_rect,
                    ButtonVariant::Primary,
                    Style::FONT_SIZE_BODY,
                );
            }
            let cancel_rect = rect(right(row) - btn_w, y, btn_w, reply_h);
            if expressive {
                let cancel_ctrl = draw.input.control("reply-cancel");
                let (cancel_bg, cancel_fg) = if critical_tonal {
                    (
                        canvas.color(OnErrorContainer).multiply_alpha(
                            if cancel_ctrl.hovered || cancel_ctrl.pressed {
                                0.24
                            } else {
                                0.16
                            },
                        ),
                        canvas.color(OnErrorContainer),
                    )
                } else if cancel_ctrl.hovered || cancel_ctrl.pressed {
                    (
                        canvas.color(SurfaceContainerHighest),
                        canvas.color(OnSurface),
                    )
                } else {
                    (canvas.color(SurfaceContainerHigh), canvas.color(OnSurface))
                };
                canvas.rect(cancel_rect, cancel_rect.height * 0.5, cancel_bg);
                canvas.glyph(cancel_rect, "x", px(Style::FONT_SIZE_BODY), cancel_fg);
                canvas.hit("reply-cancel", cancel_rect, cancel_ctrl);
            } else {
                draw.icon(
                    canvas,
                    "reply-cancel",
                    "x",
                    cancel_rect,
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
            }
            y += reply_h;
        }
        let has_group_badge = state.group_count.is_some_and(|c| c > 1);
        let show_expand = body_truncatable || state.expanded;
        let show_mute = state.can_mute_app && state.interaction.hovered.is_some();
        let has_footer_controls = has_group_badge || show_expand || state.can_mute_app;
        let footer_h = if has_footer_controls {
            app_h.max(px(22.0))
        } else {
            app_h
        };
        if footer_h > 0.0 {
            y += gap;
            let mut badge_offset = 0.0;
            let badge_h = app_h.max(px(22.0));
            if let Some(count) = state.group_count.filter(|&c| c > 1) {
                let group_ctrl = draw.input.control("group");
                let badge_text = if state.group_expanded {
                    format!("{count}")
                } else {
                    format!("+{count}")
                };
                let bw = px(36.0);
                let badge = rect(row.x, y, bw, badge_h);
                let (b_fill, b_fg) = if critical_tonal {
                    if group_ctrl.hovered || group_ctrl.pressed || state.group_expanded {
                        (OnErrorContainer, ErrorContainer)
                    } else {
                        (Error, OnError)
                    }
                } else if group_ctrl.pressed || state.group_expanded {
                    (Primary, OnPrimary)
                } else if group_ctrl.hovered {
                    (Hover, OnHover)
                } else {
                    (PrimaryContainer, OnPrimaryContainer)
                };
                canvas.rect(badge, badge.height * 0.5, canvas.color(b_fill));
                centered(draw.label(canvas, &badge_text, Style::FONT_SIZE_MINI, 700, b_fg))
                    .draw(canvas, badge);
                canvas.hit("group", badge, group_ctrl);
                badge_offset = bw + xs;
            }
            if show_expand {
                let expand_ctrl = draw.input.control("expand");
                let btn = rect(row.x + badge_offset, y, badge_h, badge_h);
                let bg = if critical_tonal {
                    canvas.color(OnErrorContainer).multiply_alpha(
                        if expand_ctrl.hovered || expand_ctrl.pressed {
                            0.24
                        } else {
                            0.12
                        },
                    )
                } else if expand_ctrl.hovered || expand_ctrl.pressed {
                    canvas.color(Hover)
                } else {
                    canvas.color(SurfaceContainerHigh)
                };
                let fg = canvas.color(if critical_tonal {
                    OnErrorContainer
                } else if expand_ctrl.hovered || expand_ctrl.pressed {
                    OnHover
                } else {
                    OnSurfaceVariant
                });
                canvas.rect(btn, btn.height * 0.5, bg);
                canvas.glyph(
                    btn,
                    if state.expanded {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    },
                    px(12.0),
                    fg,
                );
                canvas.hit("expand", btn, expand_ctrl);
                badge_offset += badge_h + xs;
            }
            if show_mute {
                let mute_ctrl = draw.input.control("mute-app");
                let btn = rect(row.x + badge_offset, y, badge_h, badge_h);
                let bg = if critical_tonal {
                    canvas.color(OnErrorContainer).multiply_alpha(
                        if mute_ctrl.hovered || mute_ctrl.pressed {
                            0.24
                        } else {
                            0.12
                        },
                    )
                } else if mute_ctrl.hovered || mute_ctrl.pressed {
                    canvas.color(Hover)
                } else {
                    canvas.color(SurfaceContainerHigh)
                };
                let fg = canvas.color(if critical_tonal {
                    OnErrorContainer
                } else if mute_ctrl.hovered || mute_ctrl.pressed {
                    OnHover
                } else {
                    OnSurfaceVariant
                });
                canvas.rect(btn, btn.height * 0.5, bg);
                canvas.glyph(btn, "bell-off", px(12.0), fg);
                canvas.hit("mute-app", btn, mute_ctrl);
                badge_offset += badge_h + xs;
            }
            let reserved_offset = badge_offset
                + if state.can_mute_app && !show_mute {
                    badge_h + xs
                } else {
                    0.0
                };
            let mut app_label = Label {
                align: TextAlign::End,
                ..draw.label(canvas, state.app, Style::FONT_SIZE_MINI, 500, meta_role)
            };
            if critical_tonal {
                app_label.color = app_label.color.map(|c| c.multiply_alpha(0.78));
            }
            app_label.draw(
                canvas,
                rect(
                    row.x + reserved_offset,
                    y,
                    (row.width - reserved_offset).max(1.0),
                    footer_h,
                ),
            );
        }
        if expressive {
            if let Some(progress) = progress {
                let track_h = px(4.0);
                let track_y = (bottom(bounds) - pad * 0.65 - track_h).max(row.y);
                let track = rect(row.x, track_y, row.width, track_h);
                let track_color = if critical_tonal {
                    canvas.color(OnErrorContainer).multiply_alpha(0.22)
                } else {
                    canvas.color(SurfaceContainerHighest)
                };
                let fill_color = match state.urgency {
                    ToastUrgency::Low => canvas.color(Secondary),
                    ToastUrgency::Normal => canvas.color(Primary),
                    ToastUrgency::Critical => canvas.color(Error),
                };
                canvas.rect(track, track_h * 0.5, track_color);
                let fill_w = track.width * unit(progress);
                if fill_w > 0.5 {
                    canvas.rect(
                        rect(
                            track.x,
                            track.y,
                            fill_w.max(track_h).min(track.width),
                            track_h,
                        ),
                        track_h * 0.5,
                        fill_color,
                    );
                }
            }
        }
    };
    if state.border && !(expressive && !scaled_style.runtime.popup_borders) {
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
                        .radius(frame.radius)
                        .min(bounds.height.min(bounds.width) * 0.5);
                    if popup.bleed().left > 0 {
                        shadow(canvas, &scaled_style, bounds, r, state.opacity);
                    }
                    canvas.frame(
                        bounds,
                        Radii::uniform(r),
                        canvas.color(toast_fill).multiply_alpha(state.opacity),
                        (bw > 0.0).then_some((custom_col, bw)),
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
    render_calendar_measured(palette, style, state).0
}

pub fn render_calendar_measured(
    palette: &Palette,
    style: &ExtraStyle,
    state: &CalendarState<'_>,
) -> (ParitySurface, f32) {
    use ColorRole::*;
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    let gap = px(if expressive { 10.0 } else { Style::SPACE_SM });
    let xs = px(Style::SPACE_XS);
    let day_size = px(if expressive { 34.0 } else { 32.0 });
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
    let panel_w = px(if expressive { 384.0 } else { 360.0 });
    let panel_h = px(if expressive { 496.0 } else { 424.0 });
    let mut agenda_max = 0.0;
    let surface = render_popup(
        palette,
        style,
        panel_w,
        panel_h,
        panel_frame(style),
        |canvas, bounds| {
            let pad = px(if expressive {
                Style::PANEL_PADDING + Style::SPACE_XS
            } else {
                Style::PANEL_PADDING
            });
            let inner = inset(bounds, pad, pad);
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
            let today_button = Button {
                font_size: Some(px(Style::FONT_SIZE_MINI)),
                padding_x: Some(px(Style::SPACE_SM)),
                ..Button::new("today", "Today", ButtonVariant::Tonal)
            };
            let today_w = if is_off_today {
                today_button.measure(canvas).width.max(px(52.0))
            } else {
                0.0
            };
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
                let today_h = px(if expressive { 26.0 } else { 24.0 }).min(day_size);
                let today_rect = rect(
                    right(bar) - day_size - gap - today_w,
                    bar.y + (day_size - today_h) * 0.5,
                    today_w,
                    today_h,
                );
                draw.button(canvas, today_button, today_rect);
            }
            let card_pad = if expressive { px(10.0) } else { 0.0 };
            let card_top = bottom(bar) + gap;
            let weekday_h = px(24.0);
            let card_h = 2.0 * card_pad + weekday_h + xs + 6.0 * day_stride;
            if expressive {
                color_frame(
                    canvas,
                    rect(inner.x, card_top, inner.width, card_h),
                    Style::RADIUS_XL,
                    SurfaceContainer,
                    style.card_opacity,
                    None,
                );
            }
            let grid_outer_x = inner.x + card_pad;
            let grid_outer_w = (inner.width - 2.0 * card_pad).max(1.0);
            static CALENDAR_NUMBERS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
                (1..=53)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            let number_width = |canvas: &mut ControlCanvas<'_>, font, weight| {
                draw.label(canvas, &CALENDAR_NUMBERS, font, weight, OnSurface)
                    .multiline(TextWrap::None, 0, false)
                    .measure(canvas, None)
                    .width
            };
            let wk_w = if state.show_week_numbers {
                number_width(canvas, Style::FONT_SIZE_MINI, 400)
                    .max(px(24.0))
                    .min(grid_outer_w - day_size * 7.0)
            } else {
                0.0
            };
            let grid_x = grid_outer_x + wk_w;
            let col_width = (grid_outer_w - wk_w) / 7.0;
            let digits = number_width(canvas, Style::FONT_SIZE_BODY, 400).max(number_width(
                canvas,
                Style::FONT_SIZE_BODY,
                700,
            ));
            let button_w = if digits + xs > day_size {
                (digits + 2.0 * xs).min(col_width - px(2.0)).max(day_size)
            } else {
                day_size
            };
            let weekdays_y = card_top + card_pad;
            let date_y = weekdays_y + weekday_h + xs;
            for col in 0..7 {
                let weekday = (start + col) % 7;
                let x = grid_x + col as f32 * col_width;
                centered(draw.label(
                    canvas,
                    state.weekday_names[weekday],
                    Style::FONT_SIZE_CAPTION,
                    if expressive { 600 } else { 500 },
                    if weekday >= 5 {
                        if expressive {
                            Tertiary
                        } else {
                            Secondary
                        }
                    } else {
                        OnSurfaceVariant
                    },
                ))
                .draw(canvas, rect(x, weekdays_y, col_width, weekday_h));
            }
            let month_opacity = (1.0 - state.month_fade.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let grid_clip = rect(grid_outer_x, date_y, grid_outer_w, 6.0 * day_stride);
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
                                grid_outer_x,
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
                    let button = center(cell, button_w, day_size);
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
                            if expressive {
                                button.height * 0.5
                            } else {
                                canvas.theme.radius(Style::RADIUS_MD)
                            },
                            canvas.color(if expressive {
                                SurfaceContainerHighest
                            } else {
                                Hover
                            }),
                        );
                        if expressive {
                            OnSurface
                        } else {
                            OnHover
                        }
                    } else if today && expressive {
                        canvas.rect(button, button.height * 0.5, canvas.color(PrimaryContainer));
                        OnPrimaryContainer
                    } else if today {
                        Primary
                    } else if shift == 0 {
                        OnSurface
                    } else {
                        OnSurfaceVariant
                    };
                    let day_events: Vec<_> = if shift == 0 {
                        state
                            .events
                            .iter()
                            .filter(|ev| (ev.days.0..=ev.days.1).contains(&(day as u8)))
                            .take(3)
                            .collect()
                    } else {
                        Vec::new()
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
                        label.color = label
                            .color
                            .map(|color| color.multiply_alpha(if expressive { 0.5 } else { 0.75 }));
                    }
                    let label_box = if expressive && !day_events.is_empty() {
                        rect(
                            button.x,
                            button.y - px(2.0),
                            button.width,
                            button.height - px(2.0),
                        )
                    } else {
                        button
                    };
                    label.draw(canvas, label_box);
                    if !day_events.is_empty() {
                        let d = px(if expressive { 3.5 } else { 3.0 });
                        let spacing = px(2.0);
                        let width = (d + spacing) * day_events.len() as f32 - spacing;
                        let dot_bottom_pad = if expressive { px(3.0) } else { xs };
                        for (i, ev) in day_events.into_iter().enumerate() {
                            let x =
                                button.x + (button.width - width) * 0.5 + i as f32 * (d + spacing);
                            let color = ev
                                .color
                                .unwrap_or_else(|| {
                                    canvas.color(if selected {
                                        OnPrimary
                                    } else if today && expressive {
                                        OnPrimaryContainer
                                    } else {
                                        Primary
                                    })
                                })
                                .multiply_alpha(if ev.passed { 0.55 } else { 1.0 });
                            canvas.rect(
                                rect(x, bottom(button) - dot_bottom_pad - d, d, d),
                                d * 0.5,
                                color,
                            );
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
            let agenda_y = card_top + card_h + gap;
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
                    if expressive {
                        OnPrimaryContainer
                    } else {
                        OnSurfaceVariant
                    },
                ));
                let pill_h = px(if expressive { 20.0 } else { 18.0 }).min(agenda_h);
                let pill_w = (count_label.measure(canvas, None).width + px(12.0)).max(px(22.0));
                let pill_rect = rect(
                    right(inner) - pill_w,
                    agenda_y + (agenda_h - pill_h) * 0.5,
                    pill_w,
                    pill_h,
                );
                canvas.rect(
                    pill_rect,
                    pill_h * 0.5,
                    canvas.color(if expressive {
                        PrimaryContainer
                    } else {
                        SurfaceContainerHigh
                    }),
                );
                count_label.draw(canvas, pill_rect);
                agenda_title_w = (inner.width - pill_w - xs).max(1.0);
            }
            draw.label(canvas, "Agenda", Style::FONT_SIZE_TITLE, 700, Primary)
                .draw(canvas, rect(inner.x, agenda_y, agenda_title_w, agenda_h));
            let top = agenda_y + agenda_h + if expressive { px(Style::SPACE_SM) } else { xs };
            agenda_max = paint_agenda(
                canvas,
                draw,
                rect(inner.x, top, inner.width, bottom(inner) - top),
                state,
            );
        },
    );
    (surface, agenda_max)
}

fn paint_agenda(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    view: Rect,
    state: &CalendarState<'_>,
) -> f32 {
    use ColorRole::*;
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    let gap = px(Style::SPACE_SM);
    let dot = px(if expressive { 3.5 } else { Style::SPACE_XS });
    let row_pad_x = if expressive { px(10.0) } else { 0.0 };
    let row_pad_y = if expressive { px(7.0) } else { 0.0 };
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
        let w = (view.width - 2.0 * row_pad_x - gap - dot - link).max(1.0);
        let title = draw
            .label(
                canvas,
                event.title,
                Style::FONT_SIZE_BODY,
                if expressive { 600 } else { 400 },
                OnSurface,
            )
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
        let h = (title_h + detail_h).max(link).max(dot) + 2.0 * row_pad_y;
        rows.push((i, event, title, detail, title_h, detail_h, w, h, extent));
        extent += h + gap;
    }
    if rows.is_empty() {
        if expressive {
            let empty_h = px(40.0).min(view.height);
            let empty_card = rect(view.x, view.y, view.width, empty_h);
            color_frame(
                canvas,
                empty_card,
                Style::RADIUS_LG,
                SurfaceContainer,
                draw.style.card_opacity,
                None,
            );
            centered(draw.label(
                canvas,
                "No events",
                Style::FONT_SIZE_BODY,
                400,
                OnSurfaceVariant,
            ))
            .draw(canvas, empty_card);
        } else {
            draw.label(
                canvas,
                "No events",
                Style::FONT_SIZE_BODY,
                400,
                OnSurfaceVariant,
            )
            .draw(canvas, rect(view.x, view.y, view.width, px(20.0)));
        }
        return 0.0;
    }
    let content_height = extent - gap;
    draw.scroll(
        canvas,
        "agenda-scrollbar",
        view,
        content_height,
        state.agenda_offset,
        |canvas, offset| {
            canvas.hit("agenda", view, ControlState::default());
            for (i, event, title, detail, title_h, detail_h, w, h, y) in rows {
                let y = view.y + y - offset;
                if y + h <= view.y || y >= bottom(view) {
                    continue;
                }
                let card = rect(view.x, y, view.width, h);
                if expressive {
                    color_frame(
                        canvas,
                        card,
                        Style::RADIUS_LG,
                        SurfaceContainer,
                        draw.style.card_opacity,
                        None,
                    );
                }
                let inner_y = y + row_pad_y;
                let inner_x = view.x + row_pad_x;
                let x = inner_x + gap + dot;
                canvas.opacity(if event.passed { 0.55 } else { 1.0 }, |canvas| {
                    let accent = event.color.unwrap_or_else(|| canvas.color(Primary));
                    if expressive {
                        let bar_h = (title_h + detail_h).max(px(16.0));
                        canvas.rect(rect(inner_x, inner_y, dot, bar_h), dot * 0.5, accent);
                    } else {
                        canvas.rect(
                            rect(
                                inner_x,
                                inner_y + ((title_h - dot) * 0.5).max(0.0),
                                dot,
                                dot,
                            ),
                            dot * 0.5,
                            accent,
                        );
                    }
                    title.draw(canvas, rect(x, inner_y, w, title_h));
                    detail.draw(canvas, rect(x, inner_y + title_h, w, detail_h));
                    if event.link {
                        let side = px(Style::CONTROL_HEIGHT_SM);
                        draw.icon(
                            canvas,
                            &format!("event-link:{i}"),
                            "external-link",
                            rect(
                                right(view) - row_pad_x - side,
                                y + (h - side) * 0.5,
                                side,
                                side,
                            ),
                            ButtonVariant::Ghost,
                            Style::FONT_SIZE_CAPTION,
                        );
                    }
                });
            }
        },
    );
    (content_height - view.height).max(0.0)
}

#[cfg(test)]
mod calendar_tests {
    use super::*;

    #[test]
    fn calendar_large_font_keeps_day_and_week_numbers_across_months() {
        let style = ExtraStyle {
            font_scale: 2.0,
            font_family: "sans-serif".to_owned(),
            ..ExtraStyle::default()
        };
        let mut first_cell = None;
        for (month, weeks) in [
            (1, [1, 2, 3, 4, 5, 6]),
            (9, [36, 37, 38, 39, 40, 41]),
            (12, [49, 50, 51, 52, 53, 1]),
        ] {
            let (scene, hits) = render_calendar_parity(
                &Palette::dark_default(),
                &style,
                &CalendarState {
                    year: 2026,
                    month,
                    selected: Some(20),
                    show_week_numbers: true,
                    ..CalendarState::default()
                },
            );
            let cells: Vec<_> = hits.iter().filter(|h| h.id.starts_with("day:")).collect();
            assert_eq!(cells.len(), 42);
            let first = cells[0].rect;
            assert_eq!(*first_cell.get_or_insert(first), first);
            let mut rail = Vec::new();
            let mut dates = 0;
            for op in &scene.paint_scene.as_ref().expect("calendar").ops {
                if let kaze_render::PaintOp::Text {
                    rect,
                    payload,
                    transform,
                } = op
                {
                    let (x, y) = transform
                        .transform_point(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
                    if let Some(cell) = cells.iter().find(|h| h.rect.contains(Point { x, y })) {
                        assert_eq!(cell.id.rsplit(':').next(), Some(payload.text.as_str()));
                        dates += 1;
                    } else if x < first.x && (first.y..first.y + 6.0 * first.height).contains(&y) {
                        rail.push(payload.text.parse::<u8>().expect("week number"));
                    }
                }
            }
            assert_eq!(dates, 42);
            assert_eq!(rail, weeks);
        }
    }

    #[test]
    fn calendar_agenda_measurement_tracks_scale_and_filtered_rows() {
        let palette = Palette::dark_default();
        let mut events = [CalendarEvent {
            title: "Event",
            detail: "Calendar fixture",
            days: (14, 14),
            link: true,
            passed: true,
            ..CalendarEvent::default()
        }; 40];
        events[0].passed = false;
        for expressive in [false, true] {
            for ui_scale in [1.0, 1.25, 1.5] {
                let mut style = ExtraStyle {
                    ui_scale,
                    ..ExtraStyle::default()
                };
                if expressive {
                    style.runtime.popup_borders = false;
                    style.runtime.button_borders = false;
                    style.runtime.card_borders = false;
                    style.runtime.set_corner_radius_scale(1.2);
                }
                let render = |day, hide_passed, agenda_offset| {
                    render_calendar_measured(
                        &palette,
                        &style,
                        &CalendarState {
                            events: &events,
                            selected: Some(day),
                            hide_passed,
                            agenda_offset,
                            ..CalendarState::default()
                        },
                    )
                };
                let (_, limit) = render(14, false, 0.0);
                assert!(limit > 1200.0);
                let ((_, hits), at_end) = render(14, false, limit);
                assert_eq!(at_end, limit);
                let hit = |id: &str| hits.iter().find(|h| h.id == id).expect("agenda hit").rect;
                let link = hit("event-link:39");
                let view = hit("agenda");
                assert!(link.y >= view.y && bottom(link) <= bottom(view) + 0.01);
                assert!(
                    (bottom(hit("agenda-scrollbar")) - bottom(hit("agenda-scrollbar:track"))).abs()
                        < 0.01
                );
                let ((_, filtered), short) = render(14, true, limit);
                assert_eq!(short, 0.0);
                assert!(filtered.iter().any(|h| h.id == "event-link:0"));
                assert!(!filtered.iter().any(|h| h.id == "agenda-scrollbar"));
                assert_eq!(render(15, false, limit).1, 0.0);
            }
        }
    }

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
        let button = today_hits.last().expect("Today button").rect;
        assert!(scene.paint_scene.as_ref().expect("calendar").ops.iter().any(|op|
            matches!(op, kaze_render::PaintOp::Text { rect, payload, .. }
                if payload.text == "Today" && rect.x >= button.x && rect.x + rect.width <= button.x + button.width)
        ));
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
