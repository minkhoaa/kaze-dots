use std::f32::consts::FRAC_PI_2;

use kaze_render::core::styles::{
    ColorF, FillStyle, Gradient4, GradientStop, ImageFitMode, Radii, RectStyle, ShadowStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_ui::input::InputEvent;
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ColorSwatchPreview, ControlCanvas, ControlPalette, ControlState,
    ControlTheme, Image, Slider, SliderMetrics, Spinner, TextInput, TextInputStyle, Toggle,
    ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::{OverlayScrollbar, PopupChrome};
use kaze_ui::{Axis, ColorRole, Palette, Point, Rect, Size};

use crate::dialogs::TextFieldBuffer;
use crate::setup_wizard::SetupStep;

use super::{
    card_frame, centered, is_m3_expressive, label, m3_disabled_colors, m3_input_frame,
    m3_shadow_opacity, pill_radius, popup_frame, rect, render_rect, runtime_style_from_theme,
    safe_radius_scale, scaled_radius, shadow, surface_with_theme, Surface, ORACLE_FONT,
};

#[derive(Clone, Debug)]
pub struct GreeterParity<'a> {
    pub width: u32,
    pub height: u32,
    pub wallpaper: Option<&'a Texture>,
    pub username: &'a str,
    pub session_name: &'a str,
    pub clock: &'a str,
    pub date: &'a str,
    pub password_chars: usize,
    pub authenticating: bool,
    pub status_error: Option<&'a str>,
    pub now_ms: u64,
}

impl Default for GreeterParity<'_> {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            wallpaper: None,
            username: "user",
            session_name: "Hyprland",
            clock: "12:00",
            date: "Kaze Shell",
            password_chars: 0,
            authenticating: false,
            status_error: None,
            now_ms: 0,
        }
    }
}

fn clock_badge_headroom(
    canvas: &mut ControlCanvas<'_>,
    label: &kaze_ui::kit_controls::Label<'_>,
    bounds: Rect,
    badge: Option<Rect>,
) -> f32 {
    let Some(badge) = badge else { return 0.0 };
    let metrics = label.metrics(canvas, None);
    if metrics.ink_width <= 0.0 || metrics.ink_height <= 0.0 {
        return 0.0;
    }
    let ink_x = bounds.x + (bounds.width - metrics.width) * 0.5 + metrics.ink_left;
    let ink_y = bounds.y
        + kaze_render::text::exact::cap_centered_baseline(
            bounds.height,
            metrics.cap_height,
            metrics.ascent,
        )
        + metrics.ink_top;
    let bleeds_into_badge = ink_x < badge.x + badge.width + 1.0
        && ink_x + metrics.ink_width + 1.0 > badge.x
        && ink_y < badge.y + badge.height + 1.0
        && ink_y + metrics.ink_height + 1.0 > badge.y;
    if bleeds_into_badge {
        (badge.y + badge.height - ink_y + 2.0).ceil().max(0.0)
    } else {
        0.0
    }
}

fn draw_expressive_clock(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    clock: &str,
    size: f32,
    badge: Option<Rect>,
) -> f32 {
    let mut parts = clock.split(':');
    let split = match (parts.next(), parts.next(), parts.next()) {
        (Some(hour), Some(minute), None) if !hour.is_empty() && !minute.is_empty() => {
            Some((hour, minute))
        }
        _ => None,
    };
    if let Some((hour, minute)) = split {
        let h_lbl = label(
            hour,
            size,
            canvas.color(ColorRole::Primary),
            800,
            TextAlign::Center,
        );
        let m_lbl = label(
            minute,
            size,
            canvas.color(ColorRole::Secondary),
            800,
            TextAlign::Center,
        );
        let hw = h_lbl.measure(canvas, None).width.ceil() + 4.0;
        let dot_d = (size * 0.11).clamp(4.0, 8.0).round();
        let sw = (size * 0.28).clamp(14.0, 24.0).round();
        let mw = m_lbl.measure(canvas, None).width.ceil() + 4.0;
        let total = hw + sw + mw;
        if total <= bounds.width {
            let start_x = bounds.x + ((bounds.width - total) * 0.5).floor();
            let hour_bounds = rect(start_x, bounds.y, hw, bounds.height);
            h_lbl.draw(canvas, hour_bounds);
            let dot_x = start_x + hw + ((sw - dot_d) * 0.5).floor();
            let mid_y = bounds.y + bounds.height * 0.5;
            let dot_offset = (size * 0.15).clamp(6.0, 12.0).round();
            let dot_color = canvas
                .color(ColorRole::OnSurfaceVariant)
                .multiply_alpha(0.45);
            canvas.rect(
                rect(dot_x, mid_y - dot_offset - dot_d * 0.5, dot_d, dot_d),
                dot_d * 0.5,
                dot_color,
            );
            canvas.rect(
                rect(dot_x, mid_y + dot_offset - dot_d * 0.5, dot_d, dot_d),
                dot_d * 0.5,
                dot_color,
            );
            let minute_bounds = rect(start_x + hw + sw, bounds.y, mw, bounds.height);
            m_lbl.draw(canvas, minute_bounds);
            return clock_badge_headroom(canvas, &h_lbl, hour_bounds, badge)
                .max(clock_badge_headroom(canvas, &m_lbl, minute_bounds, badge));
        }
    }
    let clock_label = label(
        clock,
        size,
        canvas.color(ColorRole::Primary),
        800,
        TextAlign::Center,
    );
    clock_label.draw(canvas, bounds);
    clock_badge_headroom(canvas, &clock_label, bounds, badge)
}

#[allow(clippy::too_many_arguments)]
fn m3_tonal_pill_button(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    text: &str,
    icon: Option<&str>,
    fill_role: ColorRole,
    ink_role: ColorRole,
    enabled: bool,
) {
    let state = ControlState {
        disabled: !enabled,
        ..ControlState::default()
    };
    let (fill, ink) = if enabled {
        (canvas.color(fill_role), canvas.color(ink_role))
    } else {
        m3_disabled_colors(canvas)
    };
    canvas.rect(bounds, (bounds.height * 0.5).max(0.0), fill);
    canvas.hit(id, bounds, state);
    canvas.clipped(bounds, (bounds.height * 0.5).max(0.0), |canvas| {
        if text.is_empty() {
            if let Some(glyph) = icon {
                canvas.glyph(bounds, glyph, 18.0, ink);
            }
        } else if let Some(glyph) = icon {
            let mut lbl = label(text, 13.0, ink, 600, TextAlign::Start);
            lbl.ellipsis = true;
            let measured = lbl.measure(canvas, None).width.ceil();
            let icon_w = 16.0;
            let gap = 6.0;
            let max_text_w = (bounds.width - icon_w - gap - 20.0).max(12.0);
            let draw_text_w = measured.min(max_text_w);
            let total = icon_w + gap + draw_text_w;
            let sx = bounds.x + ((bounds.width - total) * 0.5).floor();
            canvas.glyph(rect(sx, bounds.y, icon_w, bounds.height), glyph, 16.0, ink);
            lbl.draw(
                canvas,
                rect(sx + icon_w + gap, bounds.y, draw_text_w, bounds.height),
            );
        } else {
            let mut lbl = label(text, 13.0, ink, 600, TextAlign::Center);
            lbl.ellipsis = true;
            lbl.draw(
                canvas,
                rect(
                    bounds.x + 12.0,
                    bounds.y,
                    (bounds.width - 24.0).max(8.0),
                    bounds.height,
                ),
            );
        }
    });
}

pub fn render_greeter_parity(state: &GreeterParity<'_>, palette: &Palette) -> Surface {
    render_greeter_parity_with_theme(state, palette, ControlTheme::default())
}

pub fn render_greeter_parity_with_theme(
    state: &GreeterParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    use ColorRole::*;
    let (width, height) = (state.width.max(1), state.height.max(1));
    let screen = rect(0.0, 0.0, width as f32, height as f32);
    let m3 = is_m3_expressive(theme);
    let has_error = state.status_error.is_some_and(|text| !text.is_empty());
    let card_w = if m3 {
        (screen.width - 32.0).clamp(1.0, 500.0)
    } else {
        (screen.width - 32.0).clamp(320.0, 480.0)
    };
    let card_h: f32 = if m3 {
        354.0 + if has_error { 44.0 } else { 0.0 }
    } else {
        376.0 + if has_error { 44.0 } else { 0.0 }
    };
    let card = centered(screen, card_w, card_h.min((screen.height - 16.0).max(1.0)));
    surface_with_theme((width, height), palette, theme, Vec::new(), |canvas| {
        canvas.rect(
            screen,
            0.0,
            canvas.color(if m3 { SurfaceContainerLow } else { Surface }),
        );
        if let Some(wallpaper) = state.wallpaper {
            image(canvas, screen, wallpaper, 0.0, ImageFitMode::Cover);
            canvas.ops.push(PaintOp::BlurRegion {
                rect: render_rect(screen),
                radius: if m3 { 18.0 } else { 12.0 },
            });
            canvas.rect(
                screen,
                0.0,
                canvas.color(Scrim).with_alpha(if m3 { 0.38 } else { 0.45 }),
            );
        }
        if m3 {
            let card_r = (26.0 * safe_radius_scale(canvas.theme)).min(36.0);
            canvas.ops.extend(shadow(
                palette,
                card,
                card_r,
                ShadowStyle::default(),
                m3_shadow_opacity(palette),
            ));
            let card_fill = if state.wallpaper.is_some() {
                canvas.color(Surface).multiply_alpha(0.92)
            } else {
                canvas.color(Surface)
            };
            canvas.rect(card, card_r, card_fill);
            canvas.clipped(card, card_r, |canvas| {
                let pad_x = 28.0;
                let region = |y, h| {
                    rect(
                        card.x + pad_x,
                        card.y + y,
                        (card.width - 2.0 * pad_x).max(1.0),
                        h,
                    )
                };
                draw_expressive_clock(canvas, region(22.0, 62.0), state.clock, 56.0, None);
                let date_upper = state.date.to_uppercase();
                label(
                    &date_upper,
                    12.5,
                    canvas.color(OnSurfaceVariant),
                    600,
                    TextAlign::Center,
                )
                .draw(canvas, region(88.0, 22.0));

                let mut top = 124.0;
                for (prefix, value, prev_id, next_id) in [
                    ("User", state.username, "user:prev", "user:next"),
                    (
                        "Session",
                        state.session_name,
                        "session:prev",
                        "session:next",
                    ),
                ] {
                    let row = region(top, 38.0);
                    m3_tonal_pill_button(
                        canvas,
                        rect(row.x, row.y, 38.0, row.height),
                        prev_id,
                        "",
                        Some("chevron-left"),
                        SurfaceContainerHigh,
                        OnSurface,
                        !state.authenticating,
                    );
                    let mid = rect(row.x + 46.0, row.y, (row.width - 92.0).max(1.0), row.height);
                    canvas.rect(mid, row.height * 0.5, canvas.color(SurfaceContainer));
                    let text = format!("{prefix}: {value}");
                    label(&text, 13.0, canvas.color(OnSurface), 600, TextAlign::Center)
                        .draw(canvas, mid);
                    m3_tonal_pill_button(
                        canvas,
                        rect(row.x + row.width - 38.0, row.y, 38.0, row.height),
                        next_id,
                        "",
                        Some("chevron-right"),
                        SurfaceContainerHigh,
                        OnSurface,
                        !state.authenticating,
                    );
                    top += 48.0;
                }

                if let Some(message) = state.status_error.filter(|text| !text.is_empty()) {
                    let banner = region(top, 34.0);
                    canvas.rect(banner, 17.0, canvas.color(ErrorContainer));
                    let mut lbl = label(
                        message,
                        12.0,
                        canvas.color(OnErrorContainer),
                        600,
                        TextAlign::Center,
                    );
                    lbl.ellipsis = true;
                    lbl.draw(
                        canvas,
                        rect(
                            banner.x + 14.0,
                            banner.y,
                            (banner.width - 28.0).max(12.0),
                            banner.height,
                        ),
                    );
                    top += 44.0;
                }

                let auth_row = region(top, 44.0);
                let submit_w = (auth_row.width * 0.32).clamp(84.0, 108.0);
                let pw_pill = rect(
                    auth_row.x,
                    auth_row.y,
                    (auth_row.width - submit_w - 10.0).max(1.0),
                    auth_row.height,
                );
                m3_input_frame(canvas, pw_pill, !state.authenticating, has_error);
                password(
                    canvas,
                    pw_pill,
                    state.password_chars,
                    TextInputStyle {
                        font_family: ORACLE_FONT,
                        invalid: has_error,
                        frame_visible: false,
                        focus_role: Primary,
                        ..TextInputStyle::default()
                    },
                    ControlState {
                        focused: true,
                        disabled: state.authenticating,
                        ..ControlState::default()
                    },
                    state.now_ms,
                );
                m3_tonal_pill_button(
                    canvas,
                    rect(
                        auth_row.x + auth_row.width - submit_w,
                        auth_row.y,
                        submit_w,
                        auth_row.height,
                    ),
                    "submit",
                    if state.authenticating {
                        "..."
                    } else {
                        "Sign In"
                    },
                    None,
                    Primary,
                    OnPrimary,
                    !state.authenticating,
                );
                top += 60.0;

                let power_row = region(top, 38.0);
                let gap = 8.0;
                let btn_w = ((power_row.width - 2.0 * gap) / 3.0).floor().max(1.0);
                for (idx, (id, text, icon, fill_role, ink_role)) in [
                    (
                        "power:suspend",
                        "Suspend",
                        "moon",
                        SurfaceContainerHigh,
                        OnSurface,
                    ),
                    (
                        "power:reboot",
                        "Reboot",
                        "refresh",
                        SurfaceContainerHigh,
                        OnSurface,
                    ),
                    (
                        "power:poweroff",
                        "Power Off",
                        "power",
                        ErrorContainer,
                        OnErrorContainer,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    m3_tonal_pill_button(
                        canvas,
                        rect(
                            power_row.x + idx as f32 * (btn_w + gap),
                            power_row.y,
                            btn_w,
                            power_row.height,
                        ),
                        id,
                        text,
                        Some(icon),
                        fill_role,
                        ink_role,
                        !state.authenticating,
                    );
                }
            });
            return;
        }
        let card_r = scaled_radius(canvas.theme, 12.0);
        canvas.frame(
            card,
            Radii::uniform(card_r),
            canvas.color(SurfaceContainer).multiply_alpha(0.92),
            canvas
                .theme
                .popup_borders
                .then(|| (canvas.color(OutlineVariant).multiply_alpha(0.9), 1.0)),
        );
        let region = |y, h| rect(card.x + 24.0, card.y + y, (card.width - 48.0).max(1.0), h);
        label(
            state.clock,
            42.0,
            canvas.color(OnSurface),
            700,
            TextAlign::Center,
        )
        .draw(canvas, region(20.0, 50.0));
        label(
            state.date,
            13.0,
            canvas.color(OnSurfaceVariant),
            400,
            TextAlign::Center,
        )
        .draw(canvas, region(74.0, 22.0));

        let mut top = 112.0;
        let ctrl_r = scaled_radius(canvas.theme, 6.0);
        for (prefix, value, prev_id, next_id) in [
            ("User", state.username, "user:prev", "user:next"),
            (
                "Session",
                state.session_name,
                "session:prev",
                "session:next",
            ),
        ] {
            let row = region(top, 36.0);
            button(
                canvas,
                rect(row.x, row.y, 34.0, row.height),
                prev_id,
                "",
                Some("chevron-left"),
                ButtonVariant::Tonal,
                !state.authenticating,
            );
            let mid = rect(row.x + 42.0, row.y, (row.width - 84.0).max(1.0), row.height);
            canvas.frame(
                mid,
                Radii::uniform(ctrl_r),
                canvas.color(SurfaceContainerHigh),
                canvas
                    .theme
                    .card_borders
                    .then(|| (canvas.color(OutlineVariant), 1.0)),
            );
            let text = format!("{prefix}: {value}");
            label(&text, 13.0, canvas.color(OnSurface), 600, TextAlign::Center).draw(canvas, mid);
            button(
                canvas,
                rect(row.x + row.width - 34.0, row.y, 34.0, row.height),
                next_id,
                "",
                Some("chevron-right"),
                ButtonVariant::Tonal,
                !state.authenticating,
            );
            top += 46.0;
        }

        if let Some(message) = state.status_error.filter(|text| !text.is_empty()) {
            let banner = region(top, 34.0);
            let error = canvas.color(Error);
            canvas.frame(
                banner,
                Radii::uniform(ctrl_r),
                canvas.color(Surface).lerp_srgb(error, 0.28),
                Some((error, 1.0)),
            );
            let mut lbl = label(
                message,
                12.0,
                canvas.color(OnSurface),
                400,
                TextAlign::Center,
            );
            lbl.ellipsis = true;
            lbl.draw(
                canvas,
                rect(banner.x + 8.0, banner.y, banner.width - 16.0, banner.height),
            );
            top += 44.0;
        }

        let auth_row = region(top, 40.0);
        let submit_w = 104.0;
        password(
            canvas,
            rect(
                auth_row.x,
                auth_row.y,
                (auth_row.width - submit_w - 8.0).max(1.0),
                auth_row.height,
            ),
            state.password_chars,
            TextInputStyle {
                font_family: ORACLE_FONT,
                invalid: has_error,
                focus_role: Primary,
                ..TextInputStyle::default()
            },
            ControlState {
                focused: true,
                disabled: state.authenticating,
                ..ControlState::default()
            },
            state.now_ms,
        );
        button(
            canvas,
            rect(
                auth_row.x + auth_row.width - submit_w,
                auth_row.y,
                submit_w,
                auth_row.height,
            ),
            "submit",
            if state.authenticating {
                "..."
            } else {
                "Sign In"
            },
            None,
            ButtonVariant::Primary,
            !state.authenticating,
        );
        top += 58.0;

        let power_row = region(top, 34.0);
        let btn_w = ((power_row.width - 16.0) / 3.0).max(60.0);
        for (idx, (id, text, icon)) in [
            ("power:suspend", "Suspend", "moon"),
            ("power:reboot", "Reboot", "refresh"),
            ("power:poweroff", "Power Off", "power"),
        ]
        .into_iter()
        .enumerate()
        {
            button(
                canvas,
                rect(
                    power_row.x + idx as f32 * (btn_w + 8.0),
                    power_row.y,
                    btn_w,
                    power_row.height,
                ),
                id,
                text,
                Some(icon),
                ButtonVariant::Tonal,
                !state.authenticating,
            );
        }
    })
}

#[derive(Clone, Debug)]
pub struct LockscreenParity<'a> {
    pub width: u32,
    pub height: u32,
    pub wallpaper: Option<&'a Texture>,
    pub avatar: Option<&'a Texture>,
    pub username: &'a str,
    pub clock: &'a str,
    pub date: &'a str,
    pub password_chars: usize,
    pub password_plain: Option<&'a str>,
    pub password_revealed: bool,
    pub password_focused: bool,
    pub authenticating: bool,
    pub caps_lock: bool,
    pub pam_error: Option<&'a str>,
    pub fingerprint_status: Option<&'a str>,
    pub media_title: Option<&'a str>,
    pub media_playing: bool,
    pub keyboard_layout: Option<&'a str>,
    pub keyboard_layout_switchable: bool,
    pub keyboard_layout_hovered: bool,
    pub error_shake_offset: f32,
    pub fingerprint_error: bool,
    pub compact: bool,
    pub show_session_buttons: bool,
    pub blurred_desktop: bool,
    pub blackout: bool,
    pub now_ms: u64,
    pub theme: ControlTheme,
}

impl Default for LockscreenParity<'_> {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            wallpaper: None,
            avatar: None,
            username: "User",
            clock: "02:21",
            date: "Thursday, December 4",
            password_chars: 0,
            password_plain: None,
            password_revealed: false,
            password_focused: true,
            authenticating: false,
            caps_lock: false,
            pam_error: None,
            fingerprint_status: None,
            media_title: None,
            media_playing: false,
            keyboard_layout: None,
            keyboard_layout_switchable: false,
            keyboard_layout_hovered: false,
            error_shake_offset: 0.0,
            fingerprint_error: false,
            compact: false,
            show_session_buttons: true,
            blurred_desktop: true,
            blackout: false,
            now_ms: 0,
            theme: ControlTheme::default(),
        }
    }
}

pub fn lockscreen_can_cycle_layout(layout_count: usize) -> bool {
    layout_count > 1
}

fn button(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    text: &str,
    icon: Option<&str>,
    variant: ButtonVariant,
    enabled: bool,
) {
    Button {
        leading: icon,
        state: ControlState {
            disabled: !enabled,
            ..ControlState::default()
        },
        ..Button::new(id, text, variant)
    }
    .draw(canvas, bounds);
}

fn dialog_button(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    text: &str,
    icon: Option<&str>,
    variant: ButtonVariant,
    enabled: bool,
) {
    if is_m3_expressive(canvas.theme) {
        let m3_variant = match variant {
            ButtonVariant::Outline => ButtonVariant::Tonal,
            other => other,
        };
        Button {
            leading: icon,
            border: Some(false),
            radii: Some(Radii::uniform((bounds.height * 0.5).max(0.0))),
            state: ControlState {
                disabled: !enabled,
                ..ControlState::default()
            },
            ..Button::new(id, text, m3_variant)
        }
        .draw(canvas, bounds);
    } else {
        button(canvas, bounds, id, text, icon, variant, enabled);
    }
}

fn field(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    value: &str,
    placeholder: &str,
    state: ControlState,
) {
    let mut input = TextInput::new(value);
    input.placeholder = placeholder.to_owned();
    draw_dialog_field(canvas, bounds, id, &mut input, state, 0);
}

fn dialog_field_style(theme: ControlTheme) -> TextInputStyle<'static> {
    TextInputStyle {
        font_family: ORACLE_FONT,
        frame_visible: !is_m3_expressive(theme),
        ..TextInputStyle::default()
    }
}

fn draw_dialog_field(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    input: &mut TextInput,
    state: ControlState,
    now_ms: u64,
) {
    let style = dialog_field_style(canvas.theme);
    if !style.frame_visible {
        m3_input_frame(canvas, bounds, state.focused, false);
    }
    input.draw(canvas, id, bounds, style, state, now_ms);
}

fn password_with_placeholder(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    count: usize,
    placeholder: &str,
    style: TextInputStyle<'_>,
    state: ControlState,
    now: u64,
) {
    let mut input = TextInput::new("x".repeat(count.min(4096)));
    input.placeholder = placeholder.to_owned();
    input.set_password(true);
    input.draw(canvas, "password", bounds, style, state, now);
}

fn password(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    count: usize,
    style: TextInputStyle<'_>,
    state: ControlState,
    now: u64,
) {
    password_with_placeholder(canvas, bounds, count, "Password", style, state, now);
}

fn image(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    texture: &Texture,
    radius: f32,
    fit: ImageFitMode,
) {
    let mut image = Image::new(texture, fit);
    image.style.radius = radius;
    image.draw(canvas, bounds);
}

fn draw_m3_lockscreen_layout_badge(
    canvas: &mut ControlCanvas<'_>,
    state: &LockscreenParity<'_>,
    layout: &str,
    chip: Rect,
) {
    use ColorRole::*;
    let chip_state = ControlState {
        hovered: state.keyboard_layout_hovered,
        disabled: !state.keyboard_layout_switchable && state.authenticating,
        ..ControlState::default()
    };
    let fill = if state.keyboard_layout_switchable && state.keyboard_layout_hovered {
        canvas.color(SecondaryContainer)
    } else {
        canvas.color(SurfaceContainerHigh)
    };
    let ink = if state.keyboard_layout_switchable && state.keyboard_layout_hovered {
        canvas.color(OnSecondaryContainer)
    } else {
        canvas.color(OnSurfaceVariant)
    };
    canvas.rect(chip, 15.0, fill);
    let mut chip_lbl = label(layout, 11.0, ink, 600, TextAlign::Center);
    chip_lbl.ellipsis = true;
    chip_lbl.draw(
        canvas,
        rect(
            chip.x + 10.0,
            chip.y,
            (chip.width - 20.0).max(16.0),
            chip.height,
        ),
    );
    canvas.hit("keyboard-layout", chip, chip_state);
}

pub fn render_lockscreen_parity(state: &LockscreenParity<'_>, palette: &Palette) -> Surface {
    render_lockscreen_parity_with_theme(state, palette, state.theme)
}

pub fn render_lockscreen_parity_with_theme(
    state: &LockscreenParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    use ColorRole::*;
    let (width, height) = (state.width.max(1), state.height.max(1));
    let screen = rect(0.0, 0.0, width as f32, height as f32);
    if state.blackout {
        return surface_with_theme((width, height), palette, theme, Vec::new(), |canvas| {
            canvas.rect(screen, 0.0, ColorF::black());
        });
    }
    let m3 = is_m3_expressive(theme);
    let show_actions = state.show_session_buttons && screen.width >= 380.0;
    let has_error = state.pam_error.is_some_and(|text| !text.is_empty());
    let has_fingerprint = state
        .fingerprint_status
        .is_some_and(|text| !text.is_empty());
    let has_media = state.media_title.is_some_and(|text| !text.is_empty());
    let has_layout = state.keyboard_layout.is_some_and(|text| !text.is_empty());
    let m3_card_w = (screen.width - 48.0)
        .max(1.0)
        .min(if state.compact { 420.0 } else { 540.0 });
    let layout_top_offset = if has_layout && m3_card_w < 470.0 {
        26.0
    } else {
        0.0
    };
    let card = if m3 {
        let clock_h = if state.compact { 52.0 } else { 68.0 };
        let avatar_d = if state.compact { 58.0 } else { 76.0 };
        let raw_h = 24.0
            + layout_top_offset
            + clock_h
            + 6.0
            + 22.0
            + 16.0
            + avatar_d
            + 8.0
            + 24.0
            + 16.0
            + f32::from(u8::from(has_error)) * 44.0
            + 48.0
            + f32::from(u8::from(
                state.caps_lock || has_fingerprint || has_media || show_actions,
            )) * 12.0
            + f32::from(u8::from(state.caps_lock)) * 32.0
            + f32::from(u8::from(has_fingerprint)) * 28.0
            + f32::from(u8::from(has_media)) * 74.0
            + f32::from(u8::from(show_actions)) * 46.0
            + 24.0;
        centered(
            screen,
            m3_card_w,
            raw_h.min((screen.height - 16.0).max(1.0)),
        )
    } else {
        let box_height = 306.0
            + f32::from(u8::from(has_error)) * 44.0
            + f32::from(u8::from(has_fingerprint)) * 26.0
            + f32::from(u8::from(has_media)) * 50.0
            + f32::from(u8::from(show_actions)) * 54.0;
        centered(
            screen,
            (screen.width - 32.0)
                .max(1.0)
                .min(if state.compact { 400.0 } else { 760.0 }),
            box_height,
        )
    };
    surface_with_theme((width, height), palette, theme, Vec::new(), |canvas| {
        canvas.rect(
            screen,
            0.0,
            if m3 && state.wallpaper.is_none() {
                canvas.color(SurfaceContainerLow)
            } else {
                ColorF::black()
            },
        );
        if let Some(wallpaper) = state.wallpaper {
            image(canvas, screen, wallpaper, 0.0, ImageFitMode::Cover);
            if state.blurred_desktop {
                canvas.ops.push(PaintOp::BlurRegion {
                    rect: render_rect(screen),
                    radius: if m3 { 18.0 } else { 12.0 },
                });
            }
            canvas.rect(
                screen,
                0.0,
                canvas.color(Scrim).with_alpha(if m3 { 0.38 } else { 0.45 }),
            );
        }
        if m3 {
            let pad_x = 28.0;
            let region = |y, h| {
                rect(
                    card.x + pad_x,
                    card.y + y,
                    (card.width - 2.0 * pad_x).max(1.0),
                    h,
                )
            };
            let clock_h = if state.compact { 52.0 } else { 68.0 };
            let clock_size = if state.compact { 50.0 } else { 68.0 };
            let mut top = 24.0 + layout_top_offset;
            let layout_badge =
                state
                    .keyboard_layout
                    .filter(|text| !text.is_empty())
                    .map(|layout| {
                        let width = (layout.chars().count() as f32 * 7.5 + 28.0)
                            .clamp(62.0, (card.width - 36.0).clamp(62.0, 148.0));
                        (
                            layout,
                            rect(
                                card.x + card.width - width - 18.0,
                                card.y + 18.0,
                                width,
                                30.0,
                            ),
                        )
                    });
            let clock_start = canvas.ops.len();
            let needed_top = draw_expressive_clock(
                canvas,
                region(top, clock_h),
                state.clock,
                clock_size,
                layout_badge.map(|(_, bounds)| bounds),
            );
            let extra_top = needed_top.min((card.y - 8.0).max(0.0));
            let layout_badge_on_side = needed_top > extra_top
                && layout_badge.is_some_and(|(_, bounds)| {
                    card.x + card.width + 12.0 + bounds.width <= screen.width - 8.0
                });
            let clock_ops = canvas.ops.split_off(clock_start);
            let painted_card = rect(
                card.x,
                card.y - extra_top,
                card.width,
                card.height + extra_top,
            );
            let card_r = (28.0 * safe_radius_scale(canvas.theme)).min(40.0);
            canvas.ops.extend(shadow(
                palette,
                painted_card,
                card_r,
                ShadowStyle::default(),
                m3_shadow_opacity(palette),
            ));
            let card_fill = if state.wallpaper.is_some() {
                canvas.color(Surface).multiply_alpha(0.92)
            } else {
                canvas.color(Surface)
            };
            canvas.rect(painted_card, card_r, card_fill);
            canvas.clipped(painted_card, card_r, |canvas| {
                let avatar_d = if state.compact { 58.0 } else { 76.0 };
                canvas.ops.extend(clock_ops);
                top += clock_h + 6.0;
                let date_upper = state.date.to_uppercase();
                label(
                    &date_upper,
                    13.0,
                    canvas.color(OnSurfaceVariant),
                    600,
                    TextAlign::Center,
                )
                .draw(canvas, region(top, 22.0));
                top += 22.0 + 16.0;
                let halo = centered(region(top, avatar_d), avatar_d, avatar_d);
                canvas.rect(halo, avatar_d * 0.5, canvas.color(SurfaceContainerHighest));
                let inner_d = (avatar_d - 8.0).max(24.0);
                let avatar = centered(halo, inner_d, inner_d);
                if let Some(texture) = state.avatar {
                    image(canvas, avatar, texture, inner_d * 0.5, ImageFitMode::Cover);
                } else {
                    canvas.rect(avatar, inner_d * 0.5, canvas.color(PrimaryContainer));
                    canvas.glyph(
                        avatar,
                        "user",
                        inner_d * 0.46,
                        canvas.color(OnPrimaryContainer),
                    );
                }
                top += avatar_d + 8.0;
                label(
                    state.username,
                    16.0,
                    canvas.color(OnSurface),
                    700,
                    TextAlign::Center,
                )
                .draw(canvas, region(top, 24.0));
                top += 24.0 + 16.0;
                let shake = if state.error_shake_offset.is_finite() {
                    state.error_shake_offset
                } else {
                    0.0
                };
                let auth_width = (card.width - 2.0 * pad_x).clamp(1.0, 404.0);
                if let Some(message) = state.pam_error.filter(|text| !text.is_empty()) {
                    let mut banner = centered(region(top, 34.0), auth_width, 34.0);
                    banner.x += shake;
                    canvas.rect(banner, 17.0, canvas.color(ErrorContainer));
                    canvas.glyph(
                        rect(banner.x + 12.0, banner.y, 18.0, banner.height),
                        "alert-circle",
                        16.0,
                        canvas.color(OnErrorContainer),
                    );
                    let mut err_lbl = label(
                        message,
                        12.5,
                        canvas.color(OnErrorContainer),
                        600,
                        TextAlign::Start,
                    );
                    err_lbl.ellipsis = true;
                    err_lbl.draw(
                        canvas,
                        rect(
                            banner.x + 36.0,
                            banner.y,
                            (banner.width - 48.0).max(16.0),
                            banner.height,
                        ),
                    );
                    top += 44.0;
                }
                let mut pill = centered(region(top, 48.0), auth_width, 48.0);
                pill.x += shake;
                m3_input_frame(canvas, pill, state.password_focused, has_error);
                let btn_d = 36.0;
                let reveal_d = if pill.width >= 220.0 { btn_d } else { 0.0 };
                if reveal_d > 0.0 {
                    let reveal_btn = rect(pill.x + 6.0, pill.y + 6.0, reveal_d, reveal_d);
                    if state.authenticating {
                        canvas.rect(reveal_btn, reveal_d * 0.5, canvas.color(SurfaceContainer));
                        Spinner {
                            size: 18.0,
                            thickness: 2.5,
                            color: Some(canvas.color(Primary)),
                            track: Some(canvas.color(Primary).multiply_alpha(0.22)),
                            elapsed_ms: (state.now_ms % 1200) as f32,
                            spinning: true,
                        }
                        .draw(canvas, reveal_btn);
                    } else {
                        m3_tonal_pill_button(
                            canvas,
                            reveal_btn,
                            "reveal",
                            "",
                            Some(if state.password_revealed {
                                "eye-off"
                            } else {
                                "eye"
                            }),
                            SurfaceContainer,
                            OnSurfaceVariant,
                            true,
                        );
                    }
                }
                let unlock_btn = rect(
                    pill.x + pill.width - btn_d - 6.0,
                    pill.y + 6.0,
                    btn_d,
                    btn_d,
                );
                let can_unlock = !state.authenticating && state.password_chars > 0;
                m3_tonal_pill_button(
                    canvas,
                    unlock_btn,
                    "unlock",
                    "",
                    Some(if can_unlock {
                        "lock-open"
                    } else {
                        "chevron-right"
                    }),
                    Primary,
                    OnPrimary,
                    can_unlock,
                );
                let input_left = if reveal_d > 0.0 {
                    pill.x + reveal_d + 12.0
                } else {
                    pill.x + 14.0
                };
                let input_rect = rect(
                    input_left,
                    pill.y + 4.0,
                    (unlock_btn.x - input_left - 8.0).max(40.0),
                    pill.height - 8.0,
                );
                let input_style = TextInputStyle {
                    font_family: ORACLE_FONT,
                    invalid: has_error,
                    frame_visible: false,
                    focus_role: Primary,
                    align: TextAlign::Center,
                    ..TextInputStyle::default()
                };
                let input_state = ControlState {
                    focused: state.password_focused,
                    disabled: state.authenticating,
                    ..ControlState::default()
                };
                let placeholder = if state.authenticating {
                    "Authenticating..."
                } else {
                    "Enter your password"
                };
                if state.password_revealed {
                    let mut input = TextInput::new("");
                    input.set_password(true);
                    input.set_password(false);
                    input.set_value(state.password_plain.unwrap_or_default());
                    input.placeholder = placeholder.to_owned();
                    input.draw(
                        canvas,
                        "password",
                        input_rect,
                        input_style,
                        input_state,
                        state.now_ms,
                    );
                } else {
                    password_with_placeholder(
                        canvas,
                        input_rect,
                        state.password_chars,
                        placeholder,
                        input_style,
                        input_state,
                        state.now_ms,
                    );
                }
                top += 48.0;
                if state.caps_lock || has_fingerprint || has_media || show_actions {
                    top += 12.0;
                }
                if state.caps_lock {
                    let caps = centered(region(top, 24.0), 112.0, 24.0);
                    canvas.rect(caps, 12.0, canvas.color(SecondaryContainer));
                    label(
                        "Caps Lock ON",
                        11.0,
                        canvas.color(OnSecondaryContainer),
                        700,
                        TextAlign::Center,
                    )
                    .draw(canvas, caps);
                    top += 32.0;
                }
                if let Some(fp) = state.fingerprint_status.filter(|text| !text.is_empty()) {
                    label(
                        fp,
                        12.0,
                        canvas.color(if state.fingerprint_error {
                            Error
                        } else {
                            OnSurfaceVariant
                        }),
                        if state.fingerprint_error { 600 } else { 500 },
                        TextAlign::Center,
                    )
                    .draw(canvas, region(top, 20.0));
                    top += 28.0;
                }
                if let Some(media) = state.media_title.filter(|text| !text.is_empty()) {
                    let strip = centered(region(top, 62.0), auth_width, 62.0);
                    canvas.rect(strip, 22.0, canvas.color(SurfaceContainer));
                    let mut mlabel =
                        label(media, 13.0, canvas.color(Primary), 700, TextAlign::Start);
                    mlabel.ellipsis = true;
                    mlabel.draw(
                        canvas,
                        rect(
                            strip.x + 18.0,
                            strip.y,
                            (strip.width - 156.0).max(24.0),
                            strip.height,
                        ),
                    );
                    let controls_right = strip.x + strip.width - 12.0;
                    let next_r = rect(controls_right - 34.0, strip.y + 14.0, 34.0, 34.0);
                    let toggle_r = rect(next_r.x - 54.0, strip.y + 14.0, 48.0, 34.0);
                    let prev_r = rect(toggle_r.x - 40.0, strip.y + 14.0, 34.0, 34.0);
                    m3_tonal_pill_button(
                        canvas,
                        prev_r,
                        "media:prev",
                        "",
                        Some("player-skip-back"),
                        SecondaryContainer,
                        OnSecondaryContainer,
                        true,
                    );
                    m3_tonal_pill_button(
                        canvas,
                        toggle_r,
                        "media:toggle",
                        "",
                        Some(if state.media_playing {
                            "player-pause"
                        } else {
                            "player-play"
                        }),
                        if state.media_playing {
                            Primary
                        } else {
                            PrimaryContainer
                        },
                        if state.media_playing {
                            OnPrimary
                        } else {
                            OnPrimaryContainer
                        },
                        true,
                    );
                    m3_tonal_pill_button(
                        canvas,
                        next_r,
                        "media:next",
                        "",
                        Some("player-skip-forward"),
                        SecondaryContainer,
                        OnSecondaryContainer,
                        true,
                    );
                    top += 74.0;
                }
                if show_actions {
                    let bar_w = auth_width;
                    let gap = 10.0;
                    let btn_w = ((bar_w - 2.0 * gap) / 3.0).floor().max(1.0);
                    let bar = centered(region(top + 6.0, 40.0), btn_w * 3.0 + 2.0 * gap, 40.0);
                    for (i, (text, icon, fill_role, ink_role)) in [
                        ("Suspend", "player-pause", SurfaceContainerHigh, OnSurface),
                        ("Reboot", "refresh", SurfaceContainerHigh, OnSurface),
                        ("Shut Down", "power", ErrorContainer, OnErrorContainer),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        m3_tonal_pill_button(
                            canvas,
                            rect(bar.x + i as f32 * (btn_w + gap), bar.y, btn_w, bar.height),
                            &format!("session:{i}"),
                            text,
                            Some(icon),
                            fill_role,
                            ink_role,
                            !state.authenticating,
                        );
                    }
                }
                if !layout_badge_on_side {
                    if let Some((layout, mut chip)) = layout_badge {
                        chip.y -= extra_top;
                        draw_m3_lockscreen_layout_badge(canvas, state, layout, chip);
                    }
                }
            });
            if layout_badge_on_side {
                if let Some((layout, mut chip)) = layout_badge {
                    chip.x = card.x + card.width + 12.0;
                    chip.y -= extra_top;
                    draw_m3_lockscreen_layout_badge(canvas, state, layout, chip);
                }
            }
            return;
        }
        let card_r = scaled_radius(canvas.theme, 12.0);
        let ctrl_r = scaled_radius(canvas.theme, 6.0);
        let media_r = scaled_radius(canvas.theme, 8.0);
        canvas.frame(
            card,
            Radii::uniform(card_r),
            canvas.color(SurfaceContainer).multiply_alpha(0.88),
            canvas
                .theme
                .popup_borders
                .then(|| (canvas.color(OutlineVariant).multiply_alpha(0.88), 1.0)),
        );
        canvas.clipped(screen, 0.0, |canvas| {
            let region = |y, h| rect(card.x + 20.0, card.y + y, (card.width - 40.0).max(0.0), h);
            label(
                state.clock,
                44.0,
                canvas.color(OnSurface),
                700,
                TextAlign::Center,
            )
            .draw(canvas, region(12.0, 56.0));
            label(
                state.date,
                15.0,
                canvas.color(OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, region(66.0, 25.0));
            let avatar = centered(region(102.0, 64.0), 64.0, 64.0);
            if let Some(texture) = state.avatar {
                image(canvas, avatar, texture, 32.0, ImageFitMode::Cover);
            } else {
                canvas.rect(avatar, 32.0, canvas.color(PrimaryContainer));
                canvas.glyph(avatar, "user", 32.0, canvas.color(OnPrimaryContainer));
            }
            label(
                state.username,
                18.0,
                canvas.color(OnSurface),
                700,
                TextAlign::Center,
            )
            .draw(canvas, region(170.0, 28.0));
            let mut top = 212.0;
            let shake = if state.error_shake_offset.is_finite() {
                state.error_shake_offset
            } else {
                0.0
            };
            let auth_width = (card.width - 40.0).clamp(1.0, 454.0);
            if let Some(message) = state.pam_error.filter(|text| !text.is_empty()) {
                let mut banner = centered(region(top, 34.0), auth_width, 34.0);
                banner.x += shake;
                let error = canvas.color(Error);
                canvas.frame(
                    banner,
                    Radii::uniform(ctrl_r),
                    canvas.color(Surface).lerp_srgb(error, 0.28),
                    Some((error, 1.0)),
                );
                canvas.glyph(
                    rect(banner.x + 8.0, banner.y, 20.0, banner.height),
                    "alert-circle",
                    16.0,
                    error,
                );
                let mut label = label(
                    message,
                    13.0,
                    canvas.color(OnSurface),
                    400,
                    TextAlign::Start,
                );
                label.ellipsis = true;
                label.draw(
                    canvas,
                    rect(
                        banner.x + 34.0,
                        banner.y,
                        banner.width - 42.0,
                        banner.height,
                    ),
                );
                top += 44.0;
            }
            let mut row = centered(region(top, 38.0), auth_width, 38.0);
            row.x += shake;
            let prefix = if state.caps_lock && row.width >= 306.0 {
                78.0
            } else {
                0.0
            };
            let reveal_w = if row.width >= 260.0 { 42.0 } else { 0.0 };
            let unlock = row.width.min(100.0);
            let input_rect = rect(
                row.x,
                row.y,
                (row.width - 8.0 - unlock - prefix - reveal_w).max(60.0),
                row.height,
            );
            let input_style = TextInputStyle {
                font_family: ORACLE_FONT,
                invalid: has_error,
                focus_role: Primary,
                ..TextInputStyle::default()
            };
            let input_state = ControlState {
                focused: state.password_focused,
                disabled: state.authenticating,
                ..ControlState::default()
            };
            if state.password_revealed {
                let mut input = TextInput::new("");
                input.set_password(true);
                input.set_password(false);
                input.set_value(state.password_plain.unwrap_or_default());
                input.placeholder = "Password".to_owned();
                input.draw(
                    canvas,
                    "password",
                    input_rect,
                    input_style,
                    input_state,
                    state.now_ms,
                );
            } else {
                password(
                    canvas,
                    input_rect,
                    state.password_chars,
                    input_style,
                    input_state,
                    state.now_ms,
                );
            }
            if reveal_w > 0.0 {
                button(
                    canvas,
                    rect(
                        input_rect.x + input_rect.width + 4.0,
                        row.y,
                        34.0,
                        row.height,
                    ),
                    "reveal",
                    "",
                    Some(if state.password_revealed {
                        "eye-off"
                    } else {
                        "eye"
                    }),
                    ButtonVariant::Tonal,
                    !state.authenticating,
                );
            }
            if prefix > 0.0 {
                let caps = rect(
                    row.x + row.width - unlock - prefix - 4.0,
                    row.y + 8.0,
                    70.0,
                    22.0,
                );
                canvas.rect(caps, ctrl_r, canvas.color(SecondaryContainer));
                label(
                    "Caps Lock",
                    10.0,
                    canvas.color(OnSecondaryContainer),
                    700,
                    TextAlign::Center,
                )
                .draw(canvas, caps);
            }
            button(
                canvas,
                rect(row.x + row.width - unlock, row.y, unlock, 38.0),
                "unlock",
                if state.authenticating {
                    "Wait..."
                } else {
                    "Unlock"
                },
                Some("lock-open"),
                ButtonVariant::Primary,
                !state.authenticating && state.password_chars > 0,
            );
            let mut next_y = top + 52.0;
            if let Some(fp) = state.fingerprint_status.filter(|text| !text.is_empty()) {
                label(
                    fp,
                    12.0,
                    canvas.color(if state.fingerprint_error {
                        Error
                    } else {
                        OnSurfaceVariant
                    }),
                    if state.fingerprint_error { 600 } else { 400 },
                    TextAlign::Center,
                )
                .draw(canvas, region(next_y, 20.0));
                next_y += 26.0;
            }
            if let Some(media) = state.media_title.filter(|text| !text.is_empty()) {
                let strip = centered(region(next_y, 36.0), auth_width, 36.0);
                canvas.frame(
                    strip,
                    Radii::uniform(media_r),
                    canvas.color(SurfaceContainerHigh).multiply_alpha(0.85),
                    canvas
                        .theme
                        .card_borders
                        .then(|| (canvas.color(OutlineVariant), 1.0)),
                );
                let mut mlabel = label(media, 12.0, canvas.color(OnSurface), 600, TextAlign::Start);
                mlabel.ellipsis = true;
                mlabel.draw(
                    canvas,
                    rect(
                        strip.x + 12.0,
                        strip.y,
                        (strip.width - 124.0).max(20.0),
                        strip.height,
                    ),
                );
                for (idx, (id, glyph)) in [
                    ("media:prev", "player-skip-back"),
                    (
                        "media:toggle",
                        if state.media_playing {
                            "player-pause"
                        } else {
                            "player-play"
                        },
                    ),
                    ("media:next", "player-skip-forward"),
                ]
                .into_iter()
                .enumerate()
                {
                    button(
                        canvas,
                        rect(
                            strip.x + strip.width - 108.0 + idx as f32 * 34.0,
                            strip.y + 3.0,
                            30.0,
                            30.0,
                        ),
                        id,
                        "",
                        Some(glyph),
                        ButtonVariant::Ghost,
                        true,
                    );
                }
                next_y += 46.0;
            }
            if show_actions {
                let bar_w = (card.width - 40.0).min(404.0);
                let gap = 8.0;
                let btn_w = ((bar_w - 2.0 * gap) / 3.0).floor();
                let bar = centered(region(next_y + 12.0, 38.0), btn_w * 3.0 + 2.0 * gap, 38.0);
                for (i, (text, icon, variant)) in [
                    ("Suspend", "player-pause", ButtonVariant::Outline),
                    ("Reboot", "refresh", ButtonVariant::Outline),
                    ("Shut Down", "power", ButtonVariant::Danger),
                ]
                .into_iter()
                .enumerate()
                {
                    let id = format!("session:{i}");
                    Button {
                        leading: Some(icon),
                        padding_x: Some(10.0),
                        state: ControlState {
                            disabled: state.authenticating,
                            ..ControlState::default()
                        },
                        ..Button::new(&id, text, variant)
                    }
                    .draw(
                        canvas,
                        rect(bar.x + i as f32 * (btn_w + gap), bar.y, btn_w, bar.height),
                    );
                }
            }
            if let Some(layout) = state.keyboard_layout.filter(|text| !text.is_empty()) {
                let chip_w = (layout.chars().count() as f32 * 7.5 + 24.0).clamp(60.0, 148.0);
                let chip = rect(
                    card.x + card.width - chip_w - 14.0,
                    card.y + 14.0,
                    chip_w,
                    30.0,
                );
                let chip_state = ControlState {
                    hovered: state.keyboard_layout_hovered,
                    disabled: !state.keyboard_layout_switchable && state.authenticating,
                    ..ControlState::default()
                };
                let colors =
                    ButtonVariant::Tonal.colors(canvas.palette, canvas.theme, chip_state, None);
                canvas.frame(
                    chip,
                    Radii::uniform(ctrl_r),
                    if state.keyboard_layout_switchable {
                        colors.fill
                    } else {
                        canvas.color(SurfaceContainerHigh)
                    },
                    canvas.theme.button_borders.then(|| {
                        (
                            if state.keyboard_layout_switchable && state.keyboard_layout_hovered {
                                canvas.color(Primary)
                            } else {
                                canvas.color(OutlineVariant)
                            },
                            1.0,
                        )
                    }),
                );
                let mut chip_lbl = label(
                    layout,
                    11.0,
                    if state.keyboard_layout_switchable {
                        colors.content
                    } else {
                        canvas.color(OnSurfaceVariant)
                    },
                    600,
                    TextAlign::Center,
                );
                chip_lbl.ellipsis = true;
                chip_lbl.draw(
                    canvas,
                    rect(
                        chip.x + 8.0,
                        chip.y,
                        (chip.width - 16.0).max(16.0),
                        chip.height,
                    ),
                );
                canvas.hit("keyboard-layout", chip, chip_state);
            }
        });
    })
}

#[derive(Clone, Debug)]
pub struct PolkitParity<'a> {
    pub viewport: Option<(u32, u32)>,
    pub title: &'a str,
    pub message: &'a str,
    pub prompt: &'a str,
    pub supplementary: Option<&'a str>,
    pub error: bool,
    pub icon: Option<&'a Texture>,
    pub response_required: bool,
    pub authenticating: bool,
    pub identity: Option<&'a str>,
    pub identity_switchable: bool,
    pub password_chars: usize,
    pub password_focused: bool,
    pub now_ms: u64,
    pub theme: ControlTheme,
}

impl Default for PolkitParity<'_> {
    fn default() -> Self {
        Self {
            viewport: None,
            title: "Authentication required",
            message: "Authentication is required to perform this action.",
            prompt: "Password:",
            supplementary: None,
            error: false,
            icon: None,
            response_required: true,
            authenticating: false,
            identity: None,
            identity_switchable: false,
            password_chars: 0,
            password_focused: true,
            now_ms: 0,
            theme: ControlTheme::default(),
        }
    }
}

fn wrap_long_runs(text: &str) -> String {
    let mut result = String::new();
    let mut run = 0;
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '/' | ':' | '-') {
            run = 0;
        } else {
            if run == 48 {
                result.push('\n');
                run = 0;
            }
            run += 1;
        }
        result.push(c);
    }
    result
}

fn popup_with_theme(width: f32, height: f32, theme: ControlTheme) -> PopupChrome {
    let runtime = runtime_style_from_theme(theme);
    PopupChrome::new(
        Size { width, height },
        ShadowStyle::default(),
        true,
        &runtime,
    )
}

pub fn render_polkit_parity(state: &PolkitParity<'_>, palette: &Palette) -> Surface {
    render_polkit_parity_with_theme(state, palette, state.theme)
}

pub fn render_polkit_parity_with_theme(
    state: &PolkitParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    use ColorRole::*;
    let m3 = is_m3_expressive(theme);
    let pad = if m3 { 24.0 } else { 16.0 };
    let width = state
        .viewport
        .map_or(480.0, |(width, _)| (width as f32 - 28.0).clamp(1.0, 480.0));
    let text_width = (width - 2.0 * pad).max(1.0);
    let message_width = (text_width - 60.0).max(1.0);
    let message = wrap_long_runs(state.message);
    let prompt = wrap_long_runs(state.prompt);
    let detail = state
        .supplementary
        .filter(|text| !text.is_empty())
        .map(wrap_long_runs);
    let (title, title_height, message_height, prompt_height, detail_height) =
        kaze_render::with_exact_text(|engine| {
            let mut ops = Vec::new();
            let mut hits = Vec::new();
            let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, engine);
            let mut title = label(
                state.title,
                if m3 { 17.0 } else { 16.0 },
                canvas.color(if m3 { OnSurface } else { Primary }),
                700,
                TextAlign::Start,
            );
            title.ellipsis = true;
            let title_height = title
                .measure(&mut canvas, Some(message_width))
                .height
                .max(22.0);
            let mut measure = |text: &str, width, size, weight, lines| {
                if text.is_empty() {
                    return 0.0;
                }
                label(
                    text,
                    size,
                    canvas.color(OnSurface),
                    weight,
                    TextAlign::Start,
                )
                .multiline(TextWrap::Word, lines, true)
                .measure(&mut canvas, Some(width))
                .height
            };
            let detail_w = if m3 {
                (text_width - 24.0).max(16.0)
            } else {
                text_width
            };
            (
                title,
                title_height,
                measure(&message, message_width, 14.0, 400, 6),
                measure(&prompt, text_width, 14.0, if m3 { 600 } else { 400 }, 3),
                measure(
                    detail.as_deref().unwrap_or_default(),
                    detail_w,
                    13.0,
                    400,
                    4,
                ),
            )
        });
    let message_top = title_height + 4.0;
    let head_height = (message_top + message_height).max(48.0);
    let field_block = if state.response_required {
        if m3 {
            54.0
        } else {
            46.0
        }
    } else {
        0.0
    };
    let detail_block = if detail_height > 0.0 {
        if m3 {
            detail_height + 24.0
        } else {
            detail_height + 8.0
        }
    } else {
        0.0
    };
    let height = 2.0 * pad
        + head_height
        + if m3 { 16.0 } else { 12.0 }
        + 38.0
        + if prompt_height > 0.0 {
            prompt_height + 8.0
        } else {
            0.0
        }
        + field_block
        + detail_block;
    let chrome = popup_with_theme(width, height, theme);
    let (w, h) = state.viewport.unwrap_or_else(|| chrome.surface_size());
    let panel = state.viewport.map_or_else(
        || chrome.content_rect(),
        |_| centered(rect(0.0, 0.0, w as f32, h as f32), width, height),
    );
    let panel_r = if m3 {
        (24.0 * safe_radius_scale(theme)).min(32.0)
    } else {
        scaled_radius(theme, 12.0)
    };
    let shadow_opacity = if m3 { m3_shadow_opacity(palette) } else { 1.0 };
    let ops = shadow(
        palette,
        panel,
        panel_r,
        ShadowStyle::default(),
        shadow_opacity,
    );
    surface_with_theme((w.max(1), h.max(1)), palette, theme, ops, |canvas| {
        popup_frame(canvas, panel, panel_r, Surface);
        let clip_rect = if m3 {
            let vp = rect(0.0, 0.0, w as f32, h as f32);
            let x1 = panel.x.max(vp.x);
            let y1 = panel.y.max(vp.y);
            let x2 = (panel.x + panel.width).min(vp.x + vp.width);
            let y2 = (panel.y + panel.height).min(vp.y + vp.height);
            rect(x1, y1, (x2 - x1).max(1.0), (y2 - y1).max(1.0))
        } else {
            rect(0.0, 0.0, w as f32, h as f32)
        };
        canvas.clipped(clip_rect, if m3 { panel_r } else { 0.0 }, |canvas| {
            let x = panel.x + pad;
            let y = panel.y + pad;
            let icon = rect(x, y, 48.0, 48.0);
            if m3 {
                canvas.rect(icon, 24.0, canvas.color(PrimaryContainer));
                if let Some(texture) = state.icon {
                    image(
                        canvas,
                        centered(icon, 32.0, 32.0),
                        texture,
                        8.0,
                        ImageFitMode::Contain,
                    );
                } else {
                    canvas.glyph(icon, "shield-lock", 26.0, canvas.color(OnPrimaryContainer));
                }
            } else if let Some(texture) = state.icon {
                image(canvas, icon, texture, 0.0, ImageFitMode::Contain);
            } else {
                canvas.glyph(icon, "shield-lock", 31.0, canvas.color(OnSurfaceVariant));
            }
            title.draw(canvas, rect(x + 60.0, y, message_width, title_height));
            label(
                &message,
                14.0,
                canvas.color(if m3 { OnSurfaceVariant } else { OnSurface }),
                400,
                TextAlign::Start,
            )
            .multiline(TextWrap::Word, 6, true)
            .draw(
                canvas,
                rect(x + 60.0, y + message_top, message_width, message_height),
            );
            let mut top = y + head_height + if m3 { 16.0 } else { 12.0 };
            if prompt_height > 0.0 {
                label(
                    &prompt,
                    14.0,
                    canvas.color(if state.error { Error } else { OnSurface }),
                    if m3 { 600 } else { 400 },
                    TextAlign::Start,
                )
                .multiline(TextWrap::Word, 3, true)
                .draw(canvas, rect(x, top, text_width, prompt_height));
                top += prompt_height + 8.0;
            }
            if state.response_required {
                if m3 {
                    let pill = rect(x, top, text_width, 44.0);
                    m3_input_frame(canvas, pill, state.password_focused, state.error);
                    let lead = rect(pill.x + 12.0, pill.y, 20.0, pill.height);
                    if state.authenticating {
                        Spinner {
                            size: 18.0,
                            thickness: 2.5,
                            color: Some(canvas.color(Primary)),
                            track: Some(canvas.color(Primary).multiply_alpha(0.22)),
                            elapsed_ms: (state.now_ms % 1200) as f32,
                            spinning: true,
                        }
                        .draw(canvas, lead);
                    } else {
                        canvas.glyph(
                            lead,
                            "lock",
                            16.0,
                            canvas.color(if state.error { Error } else { OnSurfaceVariant }),
                        );
                    }
                    password_with_placeholder(
                        canvas,
                        rect(
                            pill.x + 28.0,
                            pill.y + 2.0,
                            (pill.width - 34.0).max(20.0),
                            pill.height - 4.0,
                        ),
                        state.password_chars,
                        if state.authenticating {
                            "Authenticating..."
                        } else {
                            "Enter your password"
                        },
                        TextInputStyle {
                            font_family: ORACLE_FONT,
                            invalid: state.error,
                            frame_visible: false,
                            focus_role: Primary,
                            ..TextInputStyle::default()
                        },
                        ControlState {
                            focused: state.password_focused,
                            disabled: state.authenticating,
                            ..ControlState::default()
                        },
                        state.now_ms,
                    );
                    top += 54.0;
                } else {
                    password_with_placeholder(
                        canvas,
                        rect(x, top, text_width, 38.0),
                        state.password_chars,
                        if state.authenticating {
                            "Authenticating..."
                        } else {
                            "Password"
                        },
                        TextInputStyle {
                            font_family: ORACLE_FONT,
                            invalid: state.error,
                            ..TextInputStyle::default()
                        },
                        ControlState {
                            focused: state.password_focused,
                            disabled: state.authenticating,
                            ..ControlState::default()
                        },
                        state.now_ms,
                    );
                    top += 46.0;
                }
            }
            if let Some(detail) = &detail {
                if m3 {
                    let banner = rect(x, top, text_width, detail_height + 14.0);
                    let (bg, fg) = if state.error {
                        (ErrorContainer, OnErrorContainer)
                    } else {
                        (SurfaceContainer, OnSurfaceVariant)
                    };
                    canvas.rect(banner, 14.0, canvas.color(bg));
                    label(detail, 13.0, canvas.color(fg), 500, TextAlign::Start)
                        .multiline(TextWrap::Word, 4, true)
                        .draw(
                            canvas,
                            rect(
                                banner.x + 12.0,
                                banner.y + 7.0,
                                (banner.width - 24.0).max(16.0),
                                detail_height,
                            ),
                        );
                    top += detail_height + 24.0;
                } else {
                    label(
                        detail,
                        13.0,
                        canvas.color(if state.error { Error } else { OnSurfaceVariant }),
                        400,
                        TextAlign::Start,
                    )
                    .multiline(TextWrap::Word, 4, true)
                    .draw(canvas, rect(x, top, text_width, detail_height));
                    top += detail_height + 8.0;
                }
            }
            let right = x + text_width;
            let cancel_right = if state.response_required {
                right - 144.0
            } else {
                right
            };
            let cancel_x = cancel_right - 84.0;
            if let Some(identity) = state.identity.filter(|text| !text.is_empty()) {
                let raw_id_w = (identity.chars().count() as f32 * 8.0 + 44.0).clamp(96.0, 180.0);
                let max_id_w = (cancel_x - x - 8.0).max(0.0);
                let id_w = if m3 { raw_id_w.min(max_id_w) } else { raw_id_w };
                if id_w >= 48.0 {
                    if m3 {
                        if state.identity_switchable {
                            m3_tonal_pill_button(
                                canvas,
                                rect(x, top, id_w, 38.0),
                                "identity",
                                identity,
                                Some("user"),
                                SecondaryContainer,
                                OnSecondaryContainer,
                                !state.authenticating,
                            );
                        } else {
                            let chip = rect(x, top, id_w, 38.0);
                            canvas.rect(chip, 19.0, canvas.color(SurfaceContainer));
                            let ink = canvas.color(OnSurfaceVariant);
                            canvas.clipped(chip, 19.0, |canvas| {
                                let mut lbl = label(identity, 13.0, ink, 600, TextAlign::Start);
                                lbl.ellipsis = true;
                                let measured = lbl.measure(canvas, None).width.ceil();
                                let icon_w = 16.0;
                                let gap = 6.0;
                                let max_tw = (chip.width - icon_w - gap - 20.0).max(12.0);
                                let draw_tw = measured.min(max_tw);
                                let total = icon_w + gap + draw_tw;
                                let sx = chip.x + ((chip.width - total) * 0.5).floor();
                                canvas.glyph(
                                    rect(sx, chip.y, icon_w, chip.height),
                                    "user",
                                    16.0,
                                    ink,
                                );
                                lbl.draw(
                                    canvas,
                                    rect(sx + icon_w + gap, chip.y, draw_tw, chip.height),
                                );
                            });
                        }
                    } else {
                        button(
                            canvas,
                            rect(x, top, id_w, 38.0),
                            "identity",
                            identity,
                            Some("user"),
                            ButtonVariant::Tonal,
                            state.identity_switchable && !state.authenticating,
                        );
                    }
                }
            }
            if state.response_required {
                if m3 {
                    m3_tonal_pill_button(
                        canvas,
                        rect(right - 136.0, top, 136.0, 38.0),
                        "authenticate",
                        if state.authenticating {
                            "Wait..."
                        } else {
                            "Authenticate"
                        },
                        None,
                        Primary,
                        OnPrimary,
                        !state.authenticating && state.password_chars > 0,
                    );
                } else {
                    button(
                        canvas,
                        rect(right - 136.0, top, 136.0, 38.0),
                        "authenticate",
                        if state.authenticating {
                            "Wait..."
                        } else {
                            "Authenticate"
                        },
                        None,
                        ButtonVariant::Primary,
                        !state.authenticating && state.password_chars > 0,
                    );
                }
            }
            if m3 {
                m3_tonal_pill_button(
                    canvas,
                    rect(cancel_x, top, 84.0, 38.0),
                    "cancel",
                    "Cancel",
                    None,
                    SurfaceContainerHigh,
                    OnSurface,
                    true,
                );
            } else {
                button(
                    canvas,
                    rect(cancel_x, top, 84.0, 38.0),
                    "cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Outline,
                    true,
                );
            }
        });
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilePickerMode {
    #[default]
    Open,
    Save,
    Folder,
}

#[derive(Clone, Debug)]
pub struct FileEntry<'a> {
    pub name: &'a str,
    pub directory: bool,
    pub thumbnail: Option<&'a Texture>,
}

#[derive(Clone, Copy, Debug)]
pub enum FilePickerQuery<'a> {
    Plain(&'a str),
    Editing { input: &'a TextInput, now_ms: u64 },
}

#[derive(Clone, Debug)]
pub enum DialogParity<'a> {
    File {
        directory: &'a str,
        entries: &'a [FileEntry<'a>],
        mode: FilePickerMode,
        query: FilePickerQuery<'a>,
        selected: Option<usize>,
        grid: bool,
        show_hidden: bool,
        name: &'a str,
        scroll: f32,
    },
    ColorPicker {
        color: ColorF,
        hue: f32,
        saturation: f32,
        value: f32,
    },
    GlyphPicker {
        glyphs: &'a [&'a str],
        query: &'a str,
        selected: Option<usize>,
        scroll: f32,
    },
    SetupWizard {
        wallpaper: &'a str,
        theme: &'a str,
        use_wallpaper_colors: bool,
        selected_palette: &'a str,
    },
}

const FILE_PICKER_SIZE: (f32, f32) = (720.0, 506.0);

fn dialog_content_rect(
    panel: Rect,
    width: f32,
    height: f32,
    theme: ControlTheme,
    color_picker: bool,
) -> Rect {
    let pad = if is_m3_expressive(theme) && !color_picker {
        16.0
    } else {
        12.0
    };
    rect(
        panel.x + pad,
        panel.y + pad,
        width - 2.0 * pad,
        height - 2.0 * pad,
    )
}

struct FilePickerRows {
    bounds: Rect,
    row_height: f32,
    cols: usize,
    extent: f32,
}

impl FilePickerRows {
    fn new(content: Rect, grid: bool, count: usize) -> Self {
        let row_height = if grid { 122.0 } else { 32.0 };
        let cols = if grid { 4 } else { 1 };
        Self {
            bounds: rect(
                content.x,
                content.y + 126.0,
                content.width,
                content.height - 178.0,
            ),
            row_height,
            cols,
            extent: count.div_ceil(cols) as f32 * row_height,
        }
    }
}

fn file_picker_matches(name: &str, query: &str, show_hidden: bool) -> bool {
    (show_hidden || !name.starts_with('.'))
        && (query.is_empty() || name.to_lowercase().contains(query))
}

impl DialogParity<'_> {
    pub fn file_scroll_geometry<'a>(
        theme: ControlTheme,
        grid: bool,
        query: &str,
        show_hidden: bool,
        names: impl IntoIterator<Item = &'a str>,
    ) -> (Rect, f32) {
        let (width, height) = FILE_PICKER_SIZE;
        let chrome = popup_with_theme(width, height, theme);
        let content = dialog_content_rect(chrome.content_rect(), width, height, theme, false);
        let query = query.to_lowercase();
        let count = names
            .into_iter()
            .filter(|name| file_picker_matches(name, &query, show_hidden))
            .count();
        let rows = FilePickerRows::new(content, grid, count);
        (rows.bounds, rows.extent)
    }
}

pub fn render_dialog_parity(state: &DialogParity<'_>, palette: &Palette) -> Surface {
    render_dialog_parity_with_theme(state, palette, ControlTheme::default())
}

pub fn render_dialog_parity_with_theme(
    state: &DialogParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    let m3 = is_m3_expressive(theme);
    let (width, height, title) = match state {
        DialogParity::File { mode, .. } => (
            FILE_PICKER_SIZE.0,
            FILE_PICKER_SIZE.1,
            match mode {
                FilePickerMode::Open => "Open File",
                FilePickerMode::Save => "Save File",
                FilePickerMode::Folder => "Select Folder",
            },
        ),
        DialogParity::ColorPicker { .. } => (360.0, 504.0, "Choose Color"),
        DialogParity::GlyphPicker { .. } => (540.0, 540.0, "Choose Glyph"),
        DialogParity::SetupWizard { .. } => (640.0, 650.0, "Welcome to Kaze Shell"),
    };
    let chrome = popup_with_theme(width, height, theme);
    let panel = chrome.content_rect();
    let panel_r = if m3 {
        (22.0 * safe_radius_scale(theme)).min(30.0)
    } else {
        scaled_radius(theme, 12.0)
    };
    let shadow_opacity = if m3 { m3_shadow_opacity(palette) } else { 1.0 };
    let ops = shadow(
        palette,
        panel,
        panel_r,
        ShadowStyle::default(),
        shadow_opacity,
    );
    surface_with_theme(chrome.surface_size(), palette, theme, ops, |canvas| {
        popup_frame(canvas, panel, panel_r, ColorRole::Surface);
        let content = dialog_content_rect(
            panel,
            width,
            height,
            theme,
            matches!(state, DialogParity::ColorPicker { .. }),
        );
        if !matches!(state, DialogParity::SetupWizard { .. }) {
            label(
                title,
                if m3 { 17.0 } else { 16.0 },
                canvas.color(ColorRole::OnSurface),
                700,
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(content.x, content.y, content.width - 40.0, 32.0),
            );
        }
        if m3 {
            m3_tonal_pill_button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ColorRole::SurfaceContainerHigh,
                ColorRole::OnSurfaceVariant,
                true,
            );
        } else {
            button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ButtonVariant::Ghost,
                true,
            );
        }
        match state {
            DialogParity::File {
                directory,
                entries,
                mode,
                query,
                selected,
                grid,
                show_hidden,
                name,
                scroll,
            } => file_picker(
                canvas,
                content,
                directory,
                entries,
                *mode,
                *query,
                *selected,
                *grid,
                *show_hidden,
                name,
                *scroll,
            ),
            DialogParity::ColorPicker {
                color,
                hue,
                saturation,
                value,
            } => color_picker(
                canvas,
                content,
                *color,
                *hue,
                *saturation,
                *value,
                None,
                false,
            ),
            DialogParity::GlyphPicker {
                glyphs,
                query,
                selected,
                scroll,
            } => glyph_picker(canvas, content, glyphs, query, *selected, *scroll),
            DialogParity::SetupWizard {
                wallpaper,
                theme,
                use_wallpaper_colors,
                selected_palette,
            } => {
                setup_wizard_with_palette(
                    canvas,
                    content,
                    &SetupWizardParity {
                        wallpaper,
                        theme,
                        use_wallpaper_colors: *use_wallpaper_colors,
                        selected_palette,
                        ..SetupWizardParity::default()
                    },
                );
            }
        }
    })
}

fn footer(canvas: &mut ControlCanvas<'_>, area: Rect, caption: &str, enabled: bool) {
    let right = area.x + area.width;
    let y = area.y + area.height - 38.0;
    footer_buttons(
        canvas,
        rect(right - 194.0, y, 86.0, 38.0),
        rect(right - 100.0, y, 100.0, 38.0),
        caption,
        enabled,
    );
}

fn footer_buttons(
    canvas: &mut ControlCanvas<'_>,
    cancel: Rect,
    apply: Rect,
    caption: &str,
    enabled: bool,
) {
    if is_m3_expressive(canvas.theme) {
        m3_tonal_pill_button(
            canvas,
            cancel,
            "cancel",
            "Cancel",
            None,
            ColorRole::SurfaceContainerHigh,
            ColorRole::OnSurface,
            true,
        );
        m3_tonal_pill_button(
            canvas,
            apply,
            "apply",
            caption,
            None,
            ColorRole::Primary,
            ColorRole::OnPrimary,
            enabled,
        );
    } else {
        button(
            canvas,
            cancel,
            "cancel",
            "Cancel",
            None,
            ButtonVariant::Outline,
            true,
        );
        button(
            canvas,
            apply,
            "apply",
            caption,
            None,
            ButtonVariant::Primary,
            enabled,
        );
    }
}

fn file_picker_search_style(theme: ControlTheme) -> TextInputStyle<'static> {
    TextInputStyle {
        clear_button: true,
        ..dialog_field_style(theme)
    }
}

pub fn click_file_picker_search(
    input: &mut TextInput,
    bounds: Rect,
    position: Point,
    palette: &Palette,
    theme: ControlTheme,
    now_ms: u64,
) -> bool {
    let mut field = input.clone();
    field.set_preedit("");
    field.placeholder = "Filter files...".to_owned();
    let style = file_picker_search_style(theme);
    let handled = kaze_render::with_exact_text(|engine| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, engine);
        if field.focused() {
            field.draw(
                &mut canvas,
                "",
                bounds,
                style,
                ControlState::default(),
                now_ms,
            );
        }
        field.pointer_select(&mut canvas, bounds, style, position, false, 1, now_ms)
    });
    if !handled {
        return false;
    }
    input.set_preedit("");
    input.focus(field.focused(), now_ms);
    if field.value() != input.value() {
        return input.clear(now_ms);
    }
    input.set_selection(field.cursor(), field.cursor());
    false
}

#[allow(clippy::too_many_arguments)]
fn file_picker(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    directory: &str,
    entries: &[FileEntry<'_>],
    mode: FilePickerMode,
    query: FilePickerQuery<'_>,
    selected: Option<usize>,
    grid: bool,
    hidden: bool,
    name: &str,
    scroll: f32,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let x = area.x;
    let y = area.y;
    dialog_button(
        canvas,
        rect(x, y + 40.0, 32.0, 32.0),
        "parent",
        "",
        Some("arrow-up"),
        ButtonVariant::Tonal,
        true,
    );
    let crumbs = directory.split('/').filter(|s| !s.is_empty());
    let crumb_bar = rect(x + 38.0, y + 40.0, area.width - 38.0, 32.0);
    if m3 {
        canvas.rect(crumb_bar, 16.0, canvas.color(ColorRole::SurfaceContainer));
    }
    canvas.clipped(crumb_bar, if m3 { 16.0 } else { 0.0 }, |canvas| {
        let mut left = x + 38.0 + if m3 { 4.0 } else { 0.0 };
        for (i, text) in std::iter::once("/").chain(crumbs).enumerate() {
            let width = (text.chars().count() as f32 * 8.0 + 20.0).clamp(32.0, 232.0);
            dialog_button(
                canvas,
                rect(left, y + 40.0, width, 32.0),
                &format!("breadcrumb:{i}"),
                text,
                None,
                ButtonVariant::Ghost,
                true,
            );
            left += width + 2.0;
        }
    });
    let search = rect(x, y + 80.0, 320.0, 38.0);
    let query = match query {
        FilePickerQuery::Plain(query) => {
            field(
                canvas,
                search,
                "search",
                query,
                "Filter files...",
                ControlState::default(),
            );
            query
        }
        FilePickerQuery::Editing { input, now_ms } => {
            let mut field = input.clone();
            field.placeholder = "Filter files...".to_owned();
            let style = file_picker_search_style(canvas.theme);
            if !style.frame_visible {
                m3_input_frame(canvas, search, input.focused(), false);
            }
            field.draw(
                canvas,
                "search",
                search,
                style,
                ControlState::default(),
                now_ms,
            );
            input.value()
        }
    };
    for (id, glyph, checked, left) in [
        ("list", "list", !grid, area.width - 130.0),
        ("grid", "grid-dots", grid, area.width - 86.0),
        ("hidden", "eye", hidden, area.width - 42.0),
    ] {
        dialog_button(
            canvas,
            rect(x + left, y + 80.0, 42.0, 38.0),
            id,
            "",
            Some(glyph),
            if checked {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Tonal
            },
            true,
        );
    }
    let query = query.to_lowercase();
    let rows: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| file_picker_matches(e.name, &query, hidden))
        .collect();
    let FilePickerRows {
        bounds,
        row_height,
        cols,
        extent,
    } = FilePickerRows::new(area, grid, rows.len());
    let offset = scroll.clamp(0.0, (extent - bounds.height).max(0.0));
    canvas.clipped(bounds, 0.0, |canvas| {
        let cell_width = bounds.width / cols as f32;
        for (slot, (index, entry)) in rows.iter().copied().enumerate() {
            let tile = rect(
                x + (slot % cols) as f32 * cell_width,
                bounds.y + (slot / cols) as f32 * row_height - offset,
                cell_width - 6.0,
                row_height - f32::from(u8::from(grid)) * 6.0,
            );
            if tile.y + tile.height <= bounds.y || tile.y >= bounds.y + bounds.height {
                continue;
            }
            let id = format!("file:{index}");
            let icon = if entry.directory { "folder" } else { "file" };
            let is_selected = selected == Some(index);
            let variant = if is_selected {
                ButtonVariant::Primary
            } else if grid {
                ButtonVariant::Tonal
            } else {
                ButtonVariant::Ghost
            };
            if grid {
                let (tile_fill, tile_content, tile_border, tile_r) = if m3 {
                    if is_selected {
                        (
                            canvas.color(ColorRole::PrimaryContainer),
                            canvas.color(ColorRole::OnPrimaryContainer),
                            None,
                            18.0,
                        )
                    } else {
                        (
                            canvas.color(ColorRole::SurfaceContainer),
                            canvas.color(ColorRole::OnSurface),
                            None,
                            16.0,
                        )
                    }
                } else {
                    let colors =
                        variant.colors(canvas.palette, canvas.theme, ControlState::default(), None);
                    (
                        colors.fill,
                        colors.content,
                        (colors.border_width > 0.0 && canvas.theme.card_borders)
                            .then_some((colors.border, colors.border_width)),
                        scaled_radius(canvas.theme, 9.0),
                    )
                };
                canvas.frame(tile, Radii::uniform(tile_r), tile_fill, tile_border);
                let preview = rect(tile.x + 12.0, tile.y + 12.0, tile.width - 24.0, 68.0);
                if let Some(texture) = entry.thumbnail {
                    let preview_r = if m3 {
                        12.0
                    } else {
                        scaled_radius(canvas.theme, 6.0)
                    };
                    image(canvas, preview, texture, preview_r, ImageFitMode::Contain);
                } else {
                    canvas.glyph(preview, icon, 36.0, tile_content);
                }
                let mut text = label(entry.name, 13.0, tile_content, 400, TextAlign::Center);
                text.ellipsis = true;
                text.draw(canvas, rect(preview.x, tile.y + 82.0, preview.width, 26.0));
                canvas.hit(&id, tile, ControlState::default());
            } else {
                Button {
                    leading: Some(icon),
                    align: TextAlign::Start,
                    radii: m3.then_some(Radii::uniform(16.0)),
                    border: m3.then_some(false),
                    ..Button::new(&id, entry.name, variant)
                }
                .draw(canvas, tile);
            }
        }
        if rows.is_empty() {
            label(
                "No matching files",
                13.0,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, bounds);
        }
    });
    overlay_scroll(canvas, bounds, extent, offset);
    if mode == FilePickerMode::Save {
        field(
            canvas,
            rect(x, area.y + area.height - 38.0, area.width - 210.0, 38.0),
            "filename",
            name,
            "File name",
            ControlState::default(),
        );
    }
    footer(
        canvas,
        area,
        match mode {
            FilePickerMode::Open => "Open",
            FilePickerMode::Save => "Save",
            FilePickerMode::Folder => "Select",
        },
        match mode {
            FilePickerMode::Open => selected
                .and_then(|i| entries.get(i))
                .is_some_and(|entry| !entry.directory),
            FilePickerMode::Save => !name.trim().is_empty(),
            FilePickerMode::Folder => selected
                .and_then(|i| entries.get(i))
                .is_none_or(|entry| entry.directory),
        },
    );
}

fn overlay_scroll(canvas: &mut ControlCanvas<'_>, bounds: Rect, extent: f32, offset: f32) {
    let scrollbar = OverlayScrollbar::default();
    if let Some(bar) =
        scrollbar.track_and_thumb_rects(bounds, extent, offset, Axis::Vertical, canvas.rtl, 1.0)
    {
        canvas.rect(
            bar.track,
            bar.radius,
            canvas.color(ColorRole::OutlineVariant).multiply_alpha(0.35),
        );
        canvas.rect(
            bar.thumb,
            bar.radius,
            canvas
                .color(ColorRole::OnSurfaceVariant)
                .multiply_alpha(0.65),
        );
        canvas.hit("scroll", bar.track_hit, ControlState::default());
        canvas.hit("scrollbar", bar.thumb_hit, ControlState::default());
    }
}

fn gradient(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    stops: &[(f32, ColorF)],
    angle_rad: f32,
    radius: f32,
) {
    let mut gradient = Gradient4 {
        angle_rad,
        count: stops.len().min(4) as u8,
        ..Gradient4::default()
    };
    for ((position, color), target) in stops.iter().zip(&mut gradient.stops) {
        *target = GradientStop {
            position: *position,
            color: *color,
        };
    }
    canvas.sdf_rect(
        bounds,
        RectStyle {
            fill: FillStyle::LinearGradient(gradient),
            radii: Radii::uniform(radius),
            ..RectStyle::default()
        },
    );
}

fn hue_color(hue: f32) -> ColorF {
    let hue = hue.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (hue.rem_euclid(2.0) - 1.0).abs();
    let (r, g, b) = match hue as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    ColorF::rgba(r, g, b, 1.0)
}

pub fn hsv_to_rgba(hue: f32, saturation: f32, value: f32, alpha: f32) -> ColorF {
    let h = if hue.is_finite() {
        hue.rem_euclid(1.0) * 6.0
    } else {
        0.0
    };
    let s = saturation.clamp(0.0, 1.0);
    let v = value.clamp(0.0, 1.0);
    let a = alpha.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    ColorF::rgba(r1 + m, g1 + m, b1 + m, a)
}

pub fn rgba_to_hsv(color: ColorF) -> (f32, f32, f32, f32) {
    let r = color.r.clamp(0.0, 1.0);
    let g = color.g.clamp(0.0, 1.0);
    let b = color.b.clamp(0.0, 1.0);
    let a = color.a.clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= 1e-6 {
        (((b - r) / delta) + 2.0) / 6.0
    } else {
        (((r - g) / delta) + 4.0) / 6.0
    };
    let sat = if max <= 1e-6 { 0.0 } else { delta / max };
    (hue.rem_euclid(1.0), sat, max, a)
}

pub fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let r = r.clamp(0.0, 1.0);
    let g = g.clamp(0.0, 1.0);
    let b = b.clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let delta = max - min;
    if delta <= 1e-6 {
        return (0.0, 0.0, l * 100.0);
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if (max - r).abs() <= 1e-6 {
        ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / delta) + 2.0
    } else {
        ((r - g) / delta) + 4.0
    };
    (
        (h * 60.0).rem_euclid(360.0),
        (s * 100.0).clamp(0.0, 100.0),
        (l * 100.0).clamp(0.0, 100.0),
    )
}

pub fn hsl_to_rgb(h_deg: f32, s_pct: f32, l_pct: f32) -> (f32, f32, f32) {
    let h = h_deg.rem_euclid(360.0) / 60.0;
    let s = (s_pct / 100.0).clamp(0.0, 1.0);
    let l = (l_pct / 100.0).clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        (r1 + m).clamp(0.0, 1.0),
        (g1 + m).clamp(0.0, 1.0),
        (b1 + m).clamp(0.0, 1.0),
    )
}

pub fn format_hex_color(color: ColorF) -> String {
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    if color.a < 0.995 {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            byte(color.r),
            byte(color.g),
            byte(color.b),
            byte(color.a)
        )
    } else {
        format!(
            "#{:02X}{:02X}{:02X}",
            byte(color.r),
            byte(color.g),
            byte(color.b)
        )
    }
}

pub fn parse_hex_color(input: &str, preserve_alpha: f32) -> Option<(ColorF, bool)> {
    let hex = input.trim().strip_prefix('#').unwrap_or(input.trim());
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let alpha = preserve_alpha.clamp(0.0, 1.0);
    match hex.len() {
        3 => {
            let mut chars = hex.chars();
            let nibble =
                |c: char| -> Option<f32> { c.to_digit(16).map(|d| ((d << 4) | d) as f32 / 255.0) };
            let r = nibble(chars.next()?)?;
            let g = nibble(chars.next()?)?;
            let b = nibble(chars.next()?)?;
            Some((ColorF::rgba(r, g, b, alpha), false))
        }
        4 => {
            let mut chars = hex.chars();
            let nibble =
                |c: char| -> Option<f32> { c.to_digit(16).map(|d| ((d << 4) | d) as f32 / 255.0) };
            let r = nibble(chars.next()?)?;
            let g = nibble(chars.next()?)?;
            let b = nibble(chars.next()?)?;
            let a = nibble(chars.next()?)?;
            Some((ColorF::rgba(r, g, b, a), true))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
            Some((ColorF::rgba(r, g, b, alpha), false))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
            Some((ColorF::rgba(r, g, b, a), true))
        }
        _ => None,
    }
}

pub fn color_picker_opacity_for_x(x: f32, bounds: Rect, rtl: bool) -> Option<f32> {
    SliderMetrics::track_fraction_for_x(x, bounds, rtl)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerField {
    Hex,
    RgbR,
    RgbG,
    RgbB,
    HslH,
    HslS,
    HslL,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerDrag {
    Sv,
    Hue,
    Opacity,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColorPickerOutcome {
    Apply(ColorF),
    Cancel,
    Eyedropper,
    Changed(ColorF),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
}

impl ColorPickerFormat {
    pub fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsl,
            Self::Hsl => Self::Hex,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
        }
    }
}

pub fn format_color_for_mode(color: ColorF, format: ColorPickerFormat) -> String {
    match format {
        ColorPickerFormat::Hex => format_hex_color(color),
        ColorPickerFormat::Rgb => {
            let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
            if color.a < 0.995 {
                format!(
                    "rgba({}, {}, {}, {:.2})",
                    byte(color.r),
                    byte(color.g),
                    byte(color.b),
                    color.a.clamp(0.0, 1.0)
                )
            } else {
                format!(
                    "rgb({}, {}, {})",
                    byte(color.r),
                    byte(color.g),
                    byte(color.b)
                )
            }
        }
        ColorPickerFormat::Hsl => {
            let (h_deg, s_pct, l_pct) = rgb_to_hsl(color.r, color.g, color.b);
            if color.a < 0.995 {
                format!(
                    "hsla({:.0}, {:.0}%, {:.0}%, {:.2})",
                    h_deg.round(),
                    s_pct.round(),
                    l_pct.round(),
                    color.a.clamp(0.0, 1.0)
                )
            } else {
                format!(
                    "hsl({:.0}, {:.0}%, {:.0}%)",
                    h_deg.round(),
                    s_pct.round(),
                    l_pct.round()
                )
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ColorPickerState {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
    pub alpha: f32,
    pub format: ColorPickerFormat,
    pub focused_field: Option<ColorPickerField>,
    pub dragging: Option<ColorPickerDrag>,
    pub pressed_hit: Option<String>,
    pub hex_input: TextFieldBuffer,
    pub rgb_r_input: TextFieldBuffer,
    pub rgb_g_input: TextFieldBuffer,
    pub rgb_b_input: TextFieldBuffer,
    pub hsl_h_input: TextFieldBuffer,
    pub hsl_s_input: TextFieldBuffer,
    pub hsl_l_input: TextFieldBuffer,
    pub now_ms: u64,
    pub theme: ControlTheme,
}

impl Default for ColorPickerState {
    fn default() -> Self {
        Self::from_color(ColorF::rgba(0.2, 0.5, 0.9, 1.0))
    }
}

impl ColorPickerState {
    pub fn from_color(color: ColorF) -> Self {
        let (hue, saturation, value, alpha) = rgba_to_hsv(color);
        let mut state = Self {
            hue,
            saturation,
            value,
            alpha,
            format: ColorPickerFormat::Hex,
            focused_field: None,
            dragging: None,
            pressed_hit: None,
            hex_input: TextFieldBuffer::default(),
            rgb_r_input: TextFieldBuffer::default(),
            rgb_g_input: TextFieldBuffer::default(),
            rgb_b_input: TextFieldBuffer::default(),
            hsl_h_input: TextFieldBuffer::default(),
            hsl_s_input: TextFieldBuffer::default(),
            hsl_l_input: TextFieldBuffer::default(),
            now_ms: 0,
            theme: ControlTheme::default(),
        };
        state.sync_text_fields(None);
        state
    }

    pub fn current_color(&self) -> ColorF {
        hsv_to_rgba(self.hue, self.saturation, self.value, self.alpha)
    }

    pub fn formatted_color(&self) -> String {
        format_color_for_mode(self.current_color(), self.format)
    }

    pub fn apply_eyedropper_sample(&mut self, sample: ColorF, preserve_opacity: bool) {
        let alpha = if preserve_opacity {
            self.alpha
        } else {
            sample.a.clamp(0.0, 1.0)
        };
        let (h, s, v, _) = rgba_to_hsv(sample);
        self.hue = h;
        self.saturation = s;
        self.value = v;
        self.alpha = alpha;
        self.sync_text_fields(None);
    }

    fn sync_text_fields(&mut self, skip: Option<ColorPickerField>) {
        let c = self.current_color();
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let (h_deg, s_pct, l_pct) = rgb_to_hsl(c.r, c.g, c.b);
        if skip != Some(ColorPickerField::Hex) {
            self.hex_input = TextFieldBuffer::new(format_hex_color(c));
        }
        if skip != Some(ColorPickerField::RgbR) {
            self.rgb_r_input = TextFieldBuffer::new(byte(c.r).to_string());
        }
        if skip != Some(ColorPickerField::RgbG) {
            self.rgb_g_input = TextFieldBuffer::new(byte(c.g).to_string());
        }
        if skip != Some(ColorPickerField::RgbB) {
            self.rgb_b_input = TextFieldBuffer::new(byte(c.b).to_string());
        }
        if skip != Some(ColorPickerField::HslH) {
            self.hsl_h_input = TextFieldBuffer::new(format!("{:.0}", h_deg.round()));
        }
        if skip != Some(ColorPickerField::HslS) {
            self.hsl_s_input = TextFieldBuffer::new(format!("{:.0}", s_pct.round()));
        }
        if skip != Some(ColorPickerField::HslL) {
            self.hsl_l_input = TextFieldBuffer::new(format!("{:.0}", l_pct.round()));
        }
    }

    fn active_buffer_mut(&mut self, field: ColorPickerField) -> &mut TextFieldBuffer {
        match field {
            ColorPickerField::Hex => &mut self.hex_input,
            ColorPickerField::RgbR => &mut self.rgb_r_input,
            ColorPickerField::RgbG => &mut self.rgb_g_input,
            ColorPickerField::RgbB => &mut self.rgb_b_input,
            ColorPickerField::HslH => &mut self.hsl_h_input,
            ColorPickerField::HslS => &mut self.hsl_s_input,
            ColorPickerField::HslL => &mut self.hsl_l_input,
        }
    }

    fn apply_field_edit(&mut self, field: ColorPickerField) {
        match field {
            ColorPickerField::Hex => {
                if let Some((parsed, _had_alpha)) =
                    parse_hex_color(&self.hex_input.text, self.alpha)
                {
                    let (h, s, v, a) = rgba_to_hsv(parsed);
                    self.hue = h;
                    self.saturation = s;
                    self.value = v;
                    self.alpha = a;
                    self.sync_text_fields(Some(ColorPickerField::Hex));
                }
            }
            ColorPickerField::RgbR | ColorPickerField::RgbG | ColorPickerField::RgbB => {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    self.rgb_r_input.text.trim().parse::<u16>(),
                    self.rgb_g_input.text.trim().parse::<u16>(),
                    self.rgb_b_input.text.trim().parse::<u16>(),
                ) {
                    let color = ColorF::rgba(
                        (r.min(255) as f32) / 255.0,
                        (g.min(255) as f32) / 255.0,
                        (b.min(255) as f32) / 255.0,
                        self.alpha,
                    );
                    let (h, s, v, _) = rgba_to_hsv(color);
                    self.hue = h;
                    self.saturation = s;
                    self.value = v;
                    self.sync_text_fields(Some(field));
                }
            }
            ColorPickerField::HslH | ColorPickerField::HslS | ColorPickerField::HslL => {
                if let (Ok(h_deg), Ok(s_pct), Ok(l_pct)) = (
                    self.hsl_h_input.text.trim().parse::<f32>(),
                    self.hsl_s_input.text.trim().parse::<f32>(),
                    self.hsl_l_input.text.trim().parse::<f32>(),
                ) {
                    if h_deg.is_finite() && s_pct.is_finite() && l_pct.is_finite() {
                        let (r, g, b) = hsl_to_rgb(
                            h_deg.clamp(0.0, 360.0),
                            s_pct.clamp(0.0, 100.0),
                            l_pct.clamp(0.0, 100.0),
                        );
                        let color = ColorF::rgba(r, g, b, self.alpha);
                        let (h, s, v, _) = rgba_to_hsv(color);
                        self.hue = h;
                        self.saturation = s;
                        self.value = v;
                        self.sync_text_fields(Some(field));
                    }
                }
            }
        }
    }

    fn place_field_caret(
        &mut self,
        field: ColorPickerField,
        bounds: Rect,
        position: Point,
        palette: &Palette,
    ) {
        let focused = self.focused_field == Some(field);
        let theme = self.theme;
        let now_ms = self.now_ms;
        let buffer = self.active_buffer_mut(field);
        let mut input = TextInput::new(buffer.text.as_str());
        input.set_selection(buffer.caret, buffer.caret);
        let style = color_picker_input_style(theme);
        kaze_render::with_exact_text(|engine| {
            let mut ops = Vec::new();
            let mut hits = Vec::new();
            let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, engine);
            if focused {
                input.draw(
                    &mut canvas,
                    "",
                    bounds,
                    style,
                    ControlState {
                        focused,
                        ..ControlState::default()
                    },
                    now_ms,
                );
            }
            input.pointer_select(&mut canvas, bounds, style, position, false, 1, now_ms);
        });
        buffer.caret = input.cursor();
        buffer.blink_since_ms = now_ms;
    }

    pub fn handle_input(
        &mut self,
        event: &InputEvent,
        palette: &Palette,
    ) -> Option<ColorPickerOutcome> {
        let (_, hits) = render_color_picker_state(self, palette);
        let find_hit = |id: &str| hits.iter().find(|h| h.id == id).map(|h| h.rect);
        match event {
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let hit = hits.iter().rev().find(|h| h.rect.contains(*position));
                let hit_id = hit.map(|h| h.id.as_str());
                let next_field = match hit_id {
                    Some("hex") => Some(ColorPickerField::Hex),
                    Some("rgb-r") => Some(ColorPickerField::RgbR),
                    Some("rgb-g") => Some(ColorPickerField::RgbG),
                    Some("rgb-b") => Some(ColorPickerField::RgbB),
                    Some("hsl-h") => Some(ColorPickerField::HslH),
                    Some("hsl-s") => Some(ColorPickerField::HslS),
                    Some("hsl-l") => Some(ColorPickerField::HslL),
                    _ => None,
                };
                if let (Some(field), Some(hit)) = (next_field, hit) {
                    self.place_field_caret(field, hit.rect, *position, palette);
                }
                self.focused_field = next_field;
                match hit_id {
                    Some("close" | "cancel" | "apply" | "eyedropper" | "format-toggle") => {
                        self.dragging = None;
                        self.pressed_hit = hit_id.map(str::to_owned);
                        return None;
                    }
                    Some("saturation-value") => {
                        self.pressed_hit = None;
                        if let Some(plane) = find_hit("saturation-value") {
                            self.dragging = Some(ColorPickerDrag::Sv);
                            self.saturation =
                                ((position.x - plane.x) / plane.width.max(1.0)).clamp(0.0, 1.0);
                            self.value = (1.0 - (position.y - plane.y) / plane.height.max(1.0))
                                .clamp(0.0, 1.0);
                            self.sync_text_fields(None);
                            return Some(ColorPickerOutcome::Changed(self.current_color()));
                        }
                    }
                    Some("hue") => {
                        self.pressed_hit = None;
                        if let Some(bar) = find_hit("hue") {
                            self.dragging = Some(ColorPickerDrag::Hue);
                            self.hue = ((position.x - bar.x) / bar.width.max(1.0)).clamp(0.0, 1.0);
                            self.sync_text_fields(None);
                            return Some(ColorPickerOutcome::Changed(self.current_color()));
                        }
                    }
                    Some("opacity") => {
                        self.pressed_hit = None;
                        if let Some(slider) = find_hit("opacity") {
                            self.dragging = Some(ColorPickerDrag::Opacity);
                            if let Some(alpha) =
                                color_picker_opacity_for_x(position.x, slider, false)
                            {
                                self.alpha = alpha;
                                self.sync_text_fields(None);
                                return Some(ColorPickerOutcome::Changed(self.current_color()));
                            }
                        }
                    }
                    _ => {
                        self.pressed_hit = None;
                    }
                }
                None
            }
            InputEvent::Move(position) => match self.dragging {
                Some(ColorPickerDrag::Sv) => {
                    let plane = find_hit("saturation-value")?;
                    self.saturation =
                        ((position.x - plane.x) / plane.width.max(1.0)).clamp(0.0, 1.0);
                    self.value =
                        (1.0 - (position.y - plane.y) / plane.height.max(1.0)).clamp(0.0, 1.0);
                    self.sync_text_fields(None);
                    Some(ColorPickerOutcome::Changed(self.current_color()))
                }
                Some(ColorPickerDrag::Hue) => {
                    let bar = find_hit("hue")?;
                    self.hue = ((position.x - bar.x) / bar.width.max(1.0)).clamp(0.0, 1.0);
                    self.sync_text_fields(None);
                    Some(ColorPickerOutcome::Changed(self.current_color()))
                }
                Some(ColorPickerDrag::Opacity) => {
                    let slider = find_hit("opacity")?;
                    let alpha = color_picker_opacity_for_x(position.x, slider, false)?;
                    self.alpha = alpha;
                    self.sync_text_fields(None);
                    Some(ColorPickerOutcome::Changed(self.current_color()))
                }
                None => None,
            },
            InputEvent::Release { position, button } if *button == 1 || *button == 0x110 => {
                self.dragging = None;
                let pressed = self.pressed_hit.take();
                let hit_id = hits
                    .iter()
                    .rev()
                    .find(|h| h.rect.contains(*position))
                    .map(|h| h.id.as_str());
                if pressed.as_deref() == hit_id {
                    match hit_id {
                        Some("close" | "cancel") => return Some(ColorPickerOutcome::Cancel),
                        Some("apply") => {
                            return Some(ColorPickerOutcome::Apply(self.current_color()));
                        }
                        Some("eyedropper") => return Some(ColorPickerOutcome::Eyedropper),
                        Some("format-toggle") => {
                            self.format = self.format.next();
                            return Some(ColorPickerOutcome::Changed(self.current_color()));
                        }
                        _ => {}
                    }
                }
                None
            }
            InputEvent::Leave => {
                self.dragging = None;
                self.pressed_hit = None;
                None
            }
            InputEvent::KeyPress { key, .. } if key == "Escape" => {
                self.dragging = None;
                Some(ColorPickerOutcome::Cancel)
            }
            InputEvent::KeyPress { key, .. }
                if matches!(key.as_str(), "Enter" | "Return" | "KP_Enter") =>
            {
                if let Some(field) = self.focused_field {
                    self.apply_field_edit(field);
                    self.sync_text_fields(None);
                    self.focused_field = None;
                    Some(ColorPickerOutcome::Changed(self.current_color()))
                } else {
                    Some(ColorPickerOutcome::Apply(self.current_color()))
                }
            }
            _ => {
                let field = self.focused_field?;
                let now_ms = self.now_ms;
                let (handled, changed) = self.active_buffer_mut(field).handle_input(event, now_ms);
                if changed {
                    self.apply_field_edit(field);
                    return Some(ColorPickerOutcome::Changed(self.current_color()));
                }
                if handled {
                    return Some(ColorPickerOutcome::Changed(self.current_color()));
                }
                None
            }
        }
    }
}

pub fn render_color_picker_state(state: &ColorPickerState, palette: &Palette) -> Surface {
    render_color_picker_state_with_theme(state, palette, state.theme)
}

pub fn render_color_picker_state_with_theme(
    state: &ColorPickerState,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    let color = state.current_color();
    let m3 = is_m3_expressive(theme);
    let (width, height) = (360.0, 504.0);
    let chrome = popup_with_theme(width, height, theme);
    let panel = chrome.content_rect();
    let panel_r = if m3 {
        (22.0 * safe_radius_scale(theme)).min(30.0)
    } else {
        scaled_radius(theme, 12.0)
    };
    let shadow_opacity = if m3 { m3_shadow_opacity(palette) } else { 1.0 };
    let ops = shadow(
        palette,
        panel,
        panel_r,
        ShadowStyle::default(),
        shadow_opacity,
    );
    surface_with_theme(chrome.surface_size(), palette, theme, ops, |canvas| {
        popup_frame(canvas, panel, panel_r, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        label(
            "Choose Color",
            if m3 { 17.0 } else { 16.0 },
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        )
        .draw(
            canvas,
            rect(content.x, content.y, content.width - 40.0, 32.0),
        );
        if m3 {
            m3_tonal_pill_button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ColorRole::SurfaceContainerHigh,
                ColorRole::OnSurfaceVariant,
                true,
            );
        } else {
            button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ButtonVariant::Ghost,
                true,
            );
        }
        color_picker_with_state(
            canvas,
            content,
            color,
            state.hue,
            state.saturation,
            state.value,
            Some(state),
            None,
            false,
        );
    })
}

#[allow(clippy::too_many_arguments)]
pub fn render_color_picker_parity(
    color: ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
    hex_text: Option<&str>,
    hex_focused: bool,
    palette: &Palette,
) -> Surface {
    render_color_picker_parity_with_theme(
        color,
        hue,
        saturation,
        value,
        hex_text,
        hex_focused,
        palette,
        ControlTheme::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_color_picker_parity_with_theme(
    color: ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
    hex_text: Option<&str>,
    hex_focused: bool,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    let m3 = is_m3_expressive(theme);
    let (width, height) = (360.0, 504.0);
    let chrome = popup_with_theme(width, height, theme);
    let panel = chrome.content_rect();
    let panel_r = if m3 {
        (22.0 * safe_radius_scale(theme)).min(30.0)
    } else {
        scaled_radius(theme, 12.0)
    };
    let shadow_opacity = if m3 { m3_shadow_opacity(palette) } else { 1.0 };
    let ops = shadow(
        palette,
        panel,
        panel_r,
        ShadowStyle::default(),
        shadow_opacity,
    );
    surface_with_theme(chrome.surface_size(), palette, theme, ops, |canvas| {
        popup_frame(canvas, panel, panel_r, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        label(
            "Choose Color",
            if m3 { 17.0 } else { 16.0 },
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        )
        .draw(
            canvas,
            rect(content.x, content.y, content.width - 40.0, 32.0),
        );
        if m3 {
            m3_tonal_pill_button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ColorRole::SurfaceContainerHigh,
                ColorRole::OnSurfaceVariant,
                true,
            );
        } else {
            button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ButtonVariant::Ghost,
                true,
            );
        }
        color_picker(
            canvas,
            content,
            color,
            hue,
            saturation,
            value,
            hex_text,
            hex_focused,
        );
    })
}

#[allow(clippy::too_many_arguments)]
fn color_picker(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    color: ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
    hex_text: Option<&str>,
    hex_focused: bool,
) {
    color_picker_with_state(
        canvas,
        area,
        color,
        hue,
        saturation,
        value,
        None,
        hex_text,
        hex_focused,
    );
}

fn color_picker_input_style(theme: ControlTheme) -> TextInputStyle<'static> {
    TextInputStyle {
        font_family: ORACLE_FONT,
        frame_visible: !is_m3_expressive(theme),
        ..TextInputStyle::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn color_picker_field(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    id: &str,
    value: &str,
    placeholder: &str,
    focused: bool,
    caret: Option<usize>,
    now_ms: u64,
) {
    let mut input = TextInput::new(value);
    input.placeholder = placeholder.to_owned();
    if let Some(pos) = caret {
        let clamped = pos.min(value.len());
        input.set_selection(clamped, clamped);
    }
    let state = ControlState {
        focused,
        ..ControlState::default()
    };
    let style = color_picker_input_style(canvas.theme);
    if !style.frame_visible {
        m3_input_frame(canvas, bounds, focused, false);
    }
    input.draw(canvas, id, bounds, style, state, now_ms);
}

#[allow(clippy::too_many_arguments)]
fn color_picker_with_state(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    color: ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
    picker_state: Option<&ColorPickerState>,
    hex_text: Option<&str>,
    hex_focused: bool,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let x = area.x;
    let y = area.y;
    let plane = rect(x, y + 40.0, area.width, 180.0);
    let plane_r = if m3 {
        16.0
    } else {
        scaled_radius(canvas.theme, 6.0)
    };
    let white = ColorF::rgba(1.0, 1.0, 1.0, 1.0);
    let hue = if hue == 1.0 {
        1.0
    } else if hue.is_finite() {
        hue.rem_euclid(1.0)
    } else {
        0.0
    };
    gradient(
        canvas,
        plane,
        &[(0.0, white), (1.0, hue_color(hue))],
        0.0,
        plane_r,
    );
    gradient(
        canvas,
        plane,
        &[(0.0, ColorF::transparent()), (1.0, ColorF::black())],
        FRAC_PI_2,
        plane_r,
    );
    let swatch = rect(
        x + saturation.clamp(0.0, 1.0) * (plane.width - 12.0),
        plane.y + (1.0 - value.clamp(0.0, 1.0)) * (plane.height - 12.0),
        12.0,
        12.0,
    );
    canvas.frame(swatch, Radii::uniform(6.0), color, Some((white, 2.0)));
    canvas.hit("saturation-value", plane, ControlState::default());
    let bar = rect(x, y + 230.0, area.width, 16.0);
    let bar_clip_r = if m3 { 8.0 } else { 0.0 };
    canvas.clipped(bar, bar_clip_r, |canvas| {
        canvas.sdf_rect(
            rect(bar.x + bar.width * 0.5 - 0.5, bar.y, 1.0, bar.height),
            RectStyle {
                fill: FillStyle::Solid(hue_color(0.5)),
                hard_edges: true,
                ..RectStyle::default()
            },
        );
        for group in 0..2 {
            let half = rect(
                bar.x + group as f32 * bar.width / 2.0,
                bar.y,
                bar.width / 2.0,
                bar.height,
            );
            let colors = std::array::from_fn::<_, 4, _>(|index| {
                (
                    index as f32 / 3.0,
                    hue_color((index + 3 * group) as f32 / 6.0),
                )
            });
            gradient(canvas, half, &colors, 0.0, 0.0);
        }
    });
    canvas.border(
        rect(x + hue * (bar.width - 12.0), bar.y - 2.0, 12.0, 20.0),
        6.0,
        white,
        2.0,
    );
    canvas.hit("hue", bar, ControlState::default());

    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    let formatted_hex = format_hex_color(color);
    let now_ms = picker_state.map_or(0, |s| s.now_ms);
    let (display_hex, hex_is_focused, hex_caret) = if let Some(st) = picker_state {
        (
            st.hex_input.text.as_str(),
            st.focused_field == Some(ColorPickerField::Hex),
            Some(st.hex_input.caret),
        )
    } else {
        (hex_text.unwrap_or(&formatted_hex), hex_focused, None)
    };
    canvas.rect(
        rect(x, y + 256.0, 38.0, 38.0),
        pill_radius(canvas.theme, 38.0, 6.0),
        color,
    );
    dialog_button(
        canvas,
        rect(x + 44.0, y + 256.0, 38.0, 38.0),
        "eyedropper",
        "",
        Some("eyedropper"),
        ButtonVariant::Tonal,
        true,
    );
    color_picker_field(
        canvas,
        rect(x + 88.0, y + 256.0, (area.width - 88.0).max(60.0), 38.0),
        "hex",
        display_hex,
        "#RRGGBB",
        hex_is_focused,
        hex_caret,
        now_ms,
    );

    let r_str = byte(color.r).to_string();
    let g_str = byte(color.g).to_string();
    let b_str = byte(color.b).to_string();
    let (h_deg, s_pct, l_pct) = rgb_to_hsl(color.r, color.g, color.b);
    let h_str = format!("{:.0}", h_deg.round());
    let s_str = format!("{:.0}", s_pct.round());
    let l_str = format!("{:.0}", l_pct.round());

    let col_w = ((area.width - 16.0) / 3.0).max(48.0);
    let rgb_y = y + 304.0;
    for (idx, (tag, id, fallback, buf, field_kind)) in [
        (
            "R",
            "rgb-r",
            r_str.as_str(),
            picker_state.map(|s| &s.rgb_r_input),
            ColorPickerField::RgbR,
        ),
        (
            "G",
            "rgb-g",
            g_str.as_str(),
            picker_state.map(|s| &s.rgb_g_input),
            ColorPickerField::RgbG,
        ),
        (
            "B",
            "rgb-b",
            b_str.as_str(),
            picker_state.map(|s| &s.rgb_b_input),
            ColorPickerField::RgbB,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let cx = x + idx as f32 * (col_w + 8.0);
        label(
            tag,
            12.0,
            canvas.color(ColorRole::OnSurfaceVariant),
            600,
            TextAlign::Start,
        )
        .draw(canvas, rect(cx, rgb_y, 16.0, 38.0));
        let (val, focused, caret) = match buf {
            Some(b) => (
                b.text.as_str(),
                picker_state.is_some_and(|s| s.focused_field == Some(field_kind)),
                Some(b.caret),
            ),
            None => (fallback, false, None),
        };
        color_picker_field(
            canvas,
            rect(cx + 18.0, rgb_y, (col_w - 18.0).max(36.0), 38.0),
            id,
            val,
            "0",
            focused,
            caret,
            now_ms,
        );
    }

    let hsl_y = y + 350.0;
    for (idx, (tag, id, fallback, buf, field_kind)) in [
        (
            "H",
            "hsl-h",
            h_str.as_str(),
            picker_state.map(|s| &s.hsl_h_input),
            ColorPickerField::HslH,
        ),
        (
            "S",
            "hsl-s",
            s_str.as_str(),
            picker_state.map(|s| &s.hsl_s_input),
            ColorPickerField::HslS,
        ),
        (
            "L",
            "hsl-l",
            l_str.as_str(),
            picker_state.map(|s| &s.hsl_l_input),
            ColorPickerField::HslL,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let cx = x + idx as f32 * (col_w + 8.0);
        label(
            tag,
            12.0,
            canvas.color(ColorRole::OnSurfaceVariant),
            600,
            TextAlign::Start,
        )
        .draw(canvas, rect(cx, hsl_y, 16.0, 38.0));
        let (val, focused, caret) = match buf {
            Some(b) => (
                b.text.as_str(),
                picker_state.is_some_and(|s| s.focused_field == Some(field_kind)),
                Some(b.caret),
            ),
            None => (fallback, false, None),
        };
        color_picker_field(
            canvas,
            rect(cx + 18.0, hsl_y, (col_w - 18.0).max(36.0), 38.0),
            id,
            val,
            "0",
            focused,
            caret,
            now_ms,
        );
    }

    let opacity_y = y + 398.0;
    let mut opacity_label = label(
        "Opacity",
        13.0,
        canvas.color(ColorRole::OnSurface),
        400,
        TextAlign::Start,
    );
    let measured = opacity_label.measure(canvas, None).width;
    let label_width = measured.max(78.0).min((area.width - 162.0).max(78.0));
    opacity_label.ellipsis = measured > label_width;
    opacity_label.draw(canvas, rect(x, opacity_y, label_width, 32.0));
    let slider_x = label_width + 2.0;
    Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(color.a)).draw(
        canvas,
        "opacity",
        rect(x + slider_x, opacity_y, area.width - slider_x, 32.0),
        ControlState::default(),
    );
    let format = picker_state.map_or(ColorPickerFormat::Hex, |s| s.format);
    dialog_button(
        canvas,
        rect(area.x, area.y + area.height - 38.0, 74.0, 38.0),
        "format-toggle",
        format.label(),
        None,
        ButtonVariant::Tonal,
        true,
    );
    footer(canvas, area, "Apply", true);
}

fn glyph_picker(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    glyphs: &[&str],
    query: &str,
    selected: Option<usize>,
    scroll: f32,
) {
    let m3 = is_m3_expressive(canvas.theme);
    field(
        canvas,
        rect(area.x, area.y + 40.0, area.width, 38.0),
        "search",
        query,
        "Search glyphs...",
        ControlState::default(),
    );
    let query = query.to_lowercase();
    let filtered: Vec<_> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, glyph)| glyph.to_lowercase().contains(&query))
        .collect();
    let bounds = rect(area.x, area.y + 86.0, area.width, area.height - 138.0);
    let cols = 10;
    let pitch = 50.0;
    let extent = filtered.len().div_ceil(cols) as f32 * pitch;
    let offset = scroll.clamp(0.0, (extent - bounds.height).max(0.0));
    canvas.clipped(bounds, 0.0, |canvas| {
        for (slot, (index, glyph)) in filtered.iter().copied().enumerate() {
            let x = bounds.x + (slot % cols) as f32 * pitch;
            let y = bounds.y + (slot / cols) as f32 * pitch - offset;
            if y + pitch <= bounds.y || y >= bounds.y + bounds.height {
                continue;
            }
            let is_selected = selected == Some(index);
            Button {
                leading: Some(glyph),
                glyph_size: Some(22.0),
                border: m3.then_some(false),
                radii: m3.then_some(Radii::uniform(if is_selected { 23.0 } else { 14.0 })),
                ..Button::new(
                    &format!("glyph:{index}"),
                    "",
                    if is_selected {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Tonal
                    },
                )
            }
            .draw(canvas, rect(x, y, 46.0, 46.0));
        }
        if filtered.is_empty() {
            label(
                "No matching glyphs",
                13.0,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, bounds);
        }
    });
    overlay_scroll(canvas, bounds, extent, offset);
    footer(
        canvas,
        area,
        "Apply",
        selected.is_some_and(|i| glyphs.get(i).is_some()),
    );
}

#[derive(Clone, Debug)]
pub struct SetupWizardParity<'a> {
    pub wallpaper: &'a str,
    pub theme: &'a str,
    pub use_wallpaper_colors: bool,
    pub wallpaper_scheme: &'a str,
    pub selected_palette: &'a str,
    pub step: SetupStep,
    pub file_dialog_open: bool,
    pub file_grid: bool,
    pub directory: &'a str,
    pub entries: &'a [FileEntry<'a>],
    pub selected_file: Option<usize>,
    pub file_scroll: f32,
    pub body_scroll: f32,
    pub control_theme: ControlTheme,
}

impl Default for SetupWizardParity<'_> {
    fn default() -> Self {
        Self {
            wallpaper: "",
            theme: "dark",
            use_wallpaper_colors: false,
            wallpaper_scheme: "m3-tonal-spot",
            selected_palette: "Kanagawa",
            step: SetupStep::Welcome,
            file_dialog_open: false,
            file_grid: true,
            directory: "/",
            entries: &[],
            selected_file: None,
            file_scroll: 0.0,
            body_scroll: 0.0,
            control_theme: ControlTheme::default(),
        }
    }
}

struct WizardLayout {
    chrome: PopupChrome,
    content: Rect,
    modal: Rect,
    inner: Rect,
    list_bounds: Rect,
    cols: usize,
    row_h: f32,
    extent: f32,
}

impl WizardLayout {
    fn new(theme: ControlTheme, grid: bool, count: usize) -> Self {
        let chrome = popup_with_theme(640.0, 650.0, theme);
        let panel = chrome.content_rect();
        let pad = if is_m3_expressive(theme) { 16.0 } else { 12.0 };
        let content = rect(
            panel.x + pad,
            panel.y + pad,
            panel.width - 2.0 * pad,
            panel.height - 2.0 * pad,
        );
        let modal = rect(
            content.x + 16.0,
            content.y + 36.0,
            content.width - 32.0,
            content.height - 64.0,
        );
        let inner = rect(
            modal.x + 12.0,
            modal.y + 12.0,
            modal.width - 24.0,
            modal.height - 24.0,
        );
        let list_bounds = rect(inner.x, inner.y + 40.0, inner.width, inner.height - 88.0);
        let (cols, row_h) = if grid { (3, 114.0) } else { (1, 34.0) };
        Self {
            chrome,
            content,
            modal,
            inner,
            list_bounds,
            cols,
            row_h,
            extent: count.div_ceil(cols) as f32 * row_h,
        }
    }
}

impl SetupWizardParity<'_> {
    pub fn file_scroll_geometry(theme: ControlTheme, grid: bool, count: usize) -> (Rect, f32) {
        let layout = WizardLayout::new(theme, grid, count);
        (layout.list_bounds, layout.extent)
    }
}

pub fn render_setup_wizard_parity(state: &SetupWizardParity<'_>, palette: &Palette) -> Surface {
    render_setup_wizard_parity_with_theme(state, palette, state.control_theme)
}

pub fn render_setup_wizard_parity_with_theme(
    state: &SetupWizardParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> Surface {
    render_setup_wizard_measured(state, palette, theme).0
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SetupWizardBodyScroll {
    pub viewport: Rect,
    pub extent: f32,
    pub offset: f32,
}

impl SetupWizardBodyScroll {
    pub fn max_offset(self) -> f32 {
        (self.extent - self.viewport.height).max(0.0)
    }
}

pub fn render_setup_wizard_measured(
    state: &SetupWizardParity<'_>,
    palette: &Palette,
    theme: ControlTheme,
) -> (Surface, SetupWizardBodyScroll) {
    let m3 = is_m3_expressive(theme);
    let WizardLayout {
        chrome,
        content,
        modal,
        inner,
        list_bounds,
        cols,
        row_h,
        extent,
    } = WizardLayout::new(theme, state.file_grid, state.entries.len());
    let panel = chrome.content_rect();
    let panel_r = if m3 {
        (24.0 * safe_radius_scale(theme)).min(32.0)
    } else {
        scaled_radius(theme, 12.0)
    };
    let shadow_opacity = if m3 { m3_shadow_opacity(palette) } else { 1.0 };
    let ops = shadow(
        palette,
        panel,
        panel_r,
        ShadowStyle::default(),
        shadow_opacity,
    );
    let mut body = SetupWizardBodyScroll::default();
    let surface = surface_with_theme(chrome.surface_size(), palette, theme, ops, |canvas| {
        popup_frame(canvas, panel, panel_r, ColorRole::Surface);
        if m3 {
            m3_tonal_pill_button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ColorRole::SurfaceContainerHigh,
                ColorRole::OnSurfaceVariant,
                true,
            );
        } else {
            button(
                canvas,
                rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
                "close",
                "",
                Some("x"),
                ButtonVariant::Ghost,
                true,
            );
        }
        body = setup_wizard_with_palette(canvas, content, state);
        if state.file_dialog_open {
            canvas.rect(
                panel,
                panel_r,
                canvas.color(ColorRole::Scrim).multiply_alpha(0.45),
            );
            let modal_r = if m3 {
                (20.0 * safe_radius_scale(canvas.theme)).min(28.0)
            } else {
                scaled_radius(canvas.theme, 12.0)
            };
            if m3 {
                canvas.ops.extend(shadow(
                    palette,
                    modal,
                    modal_r,
                    ShadowStyle::default(),
                    m3_shadow_opacity(palette),
                ));
            }
            popup_frame(canvas, modal, modal_r, ColorRole::Surface);
            canvas.hit("file-dialog:scrim", panel, ControlState::default());
            label(
                "Select Wallpaper",
                15.0,
                canvas.color(ColorRole::OnSurface),
                700,
                TextAlign::Start,
            )
            .draw(canvas, rect(inner.x, inner.y, inner.width - 116.0, 28.0));
            for (btn_id, glyph, active, bx) in [
                (
                    "file-dialog:list",
                    "list",
                    !state.file_grid,
                    inner.width - 104.0,
                ),
                (
                    "file-dialog:grid",
                    "grid-dots",
                    state.file_grid,
                    inner.width - 68.0,
                ),
            ] {
                dialog_button(
                    canvas,
                    rect(inner.x + bx, inner.y, 30.0, 28.0),
                    btn_id,
                    "",
                    Some(glyph),
                    if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Tonal
                    },
                    true,
                );
            }
            if m3 {
                m3_tonal_pill_button(
                    canvas,
                    rect(inner.x + inner.width - 32.0, inner.y, 28.0, 28.0),
                    "file-dialog:cancel",
                    "",
                    Some("x"),
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::OnSurfaceVariant,
                    true,
                );
            } else {
                dialog_button(
                    canvas,
                    rect(inner.x + inner.width - 32.0, inner.y, 28.0, 28.0),
                    "file-dialog:cancel",
                    "",
                    Some("x"),
                    ButtonVariant::Ghost,
                    true,
                );
            }
            let offset = state
                .file_scroll
                .clamp(0.0, (extent - list_bounds.height).max(0.0));
            canvas.clipped(list_bounds, 0.0, |canvas| {
                let cell_w = (list_bounds.width - 10.0) / cols as f32;
                for (index, entry) in state.entries.iter().enumerate() {
                    let row = if state.file_grid {
                        rect(
                            list_bounds.x + (index % cols) as f32 * cell_w,
                            list_bounds.y + (index / cols) as f32 * row_h - offset,
                            (cell_w - 6.0).max(20.0),
                            row_h - 6.0,
                        )
                    } else {
                        rect(
                            list_bounds.x,
                            list_bounds.y + index as f32 * row_h - offset,
                            list_bounds.width - 10.0,
                            row_h - 2.0,
                        )
                    };
                    if row.y + row.height <= list_bounds.y
                        || row.y >= list_bounds.y + list_bounds.height
                    {
                        continue;
                    }
                    let selected = state.selected_file == Some(index);
                    if state.file_grid {
                        let fill = if selected {
                            canvas.color(ColorRole::PrimaryContainer)
                        } else {
                            canvas.color(ColorRole::SurfaceContainer)
                        };
                        let ink = if selected {
                            canvas.color(ColorRole::OnPrimaryContainer)
                        } else {
                            canvas.color(ColorRole::OnSurface)
                        };
                        canvas.frame(
                            row,
                            Radii::uniform(if m3 { 14.0 } else { 8.0 }),
                            fill,
                            selected.then(|| (canvas.color(ColorRole::Primary), 1.5)),
                        );
                        let thumb_rect =
                            rect(row.x + 6.0, row.y + 6.0, (row.width - 12.0).max(12.0), 72.0);
                        if let Some(tex) = entry.thumbnail {
                            image(
                                canvas,
                                thumb_rect,
                                tex,
                                if m3 { 10.0 } else { 6.0 },
                                ImageFitMode::Cover,
                            );
                        } else {
                            canvas.glyph(
                                thumb_rect,
                                if entry.directory { "folder" } else { "photo" },
                                28.0,
                                ink,
                            );
                        }
                        let mut name_lbl = label(entry.name, 11.5, ink, 600, TextAlign::Center);
                        name_lbl.ellipsis = true;
                        name_lbl.draw(
                            canvas,
                            rect(
                                row.x + 6.0,
                                row.y + 82.0,
                                (row.width - 12.0).max(12.0),
                                22.0,
                            ),
                        );
                        canvas.hit(&format!("file:{index}"), row, ControlState::default());
                    } else {
                        Button {
                            leading: Some(if entry.directory { "folder" } else { "photo" }),
                            align: TextAlign::Start,
                            radii: m3.then_some(Radii::uniform(16.0)),
                            border: m3.then_some(false),
                            ..Button::new(
                                &format!("file:{index}"),
                                entry.name,
                                if selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                },
                            )
                        }
                        .draw(canvas, row);
                    }
                }
            });
            overlay_scroll(canvas, list_bounds, extent, offset);
            let fy = inner.y + inner.height - 36.0;
            if m3 {
                m3_tonal_pill_button(
                    canvas,
                    rect(inner.x + inner.width - 190.0, fy, 86.0, 36.0),
                    "file-dialog:cancel",
                    "Cancel",
                    None,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::OnSurface,
                    true,
                );
                m3_tonal_pill_button(
                    canvas,
                    rect(inner.x + inner.width - 96.0, fy, 96.0, 36.0),
                    "file-dialog:apply",
                    "Select",
                    None,
                    ColorRole::Primary,
                    ColorRole::OnPrimary,
                    state.selected_file.is_some(),
                );
            } else {
                dialog_button(
                    canvas,
                    rect(inner.x + inner.width - 190.0, fy, 86.0, 36.0),
                    "file-dialog:cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Outline,
                    true,
                );
                dialog_button(
                    canvas,
                    rect(inner.x + inner.width - 96.0, fy, 96.0, 36.0),
                    "file-dialog:apply",
                    "Select",
                    None,
                    ButtonVariant::Primary,
                    state.selected_file.is_some(),
                );
            }
        }
    });
    (surface, body)
}

fn setup_wizard_with_palette(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    state: &SetupWizardParity<'_>,
) -> SetupWizardBodyScroll {
    let m3 = is_m3_expressive(canvas.theme);
    let x = area.x + 16.0;
    let y = area.y + 12.0;
    let width = area.width - 32.0;
    let (heading, subheading) = match state.step {
        SetupStep::Welcome => (
            "Welcome to Kaze Shell",
            "Make the shell your own before getting started.",
        ),
        SetupStep::Appearance => (
            "Appearance",
            "Choose your wallpaper, theme mode, and palette.",
        ),
        SetupStep::Bar => ("Panel & Bar", "Review your panel and theme selections."),
        SetupStep::Plugins => ("Extensions", "Manage local extensions in Settings."),
        SetupStep::Complete => ("Setup Complete", "Kaze Shell is ready to use."),
    };
    let ink = canvas.color(ColorRole::OnSurface);
    let muted = canvas.color(ColorRole::OnSurfaceVariant);
    if m3 {
        let medallion = rect(x, y, 48.0, 48.0);
        canvas.rect(medallion, 24.0, canvas.color(ColorRole::PrimaryContainer));
        canvas.glyph(
            medallion,
            "moon-stars",
            28.0,
            canvas.color(ColorRole::OnPrimaryContainer),
        );
    } else {
        canvas.glyph(
            rect(x, y, 44.0, 44.0),
            "moon-stars",
            38.0,
            canvas.color(ColorRole::Primary),
        );
    }
    let mut title = label(heading, 18.0, ink, 700, TextAlign::Start);
    let mut subtitle = label(subheading, 14.0, muted, 400, TextAlign::Start);
    let label_x = x + 56.0;
    let title_width = if title.measure(canvas, None).width > width - 80.0 {
        title = title.multiline(TextWrap::Word, 0, false);
        width - 80.0
    } else {
        width - 56.0
    };
    if subtitle.measure(canvas, None).width > width - 56.0 {
        subtitle = subtitle.multiline(TextWrap::Word, 0, false);
    }
    let title_h = title
        .measure(canvas, Some(title_width))
        .height
        .ceil()
        .max(26.0);
    let subtitle_h = subtitle
        .measure(canvas, Some(width - 56.0))
        .height
        .ceil()
        .max(24.0);
    title.draw(canvas, rect(label_x, y, title_width, title_h));
    subtitle.draw(canvas, rect(label_x, y + title_h, width - 56.0, subtitle_h));
    let body_top = y + 64.0_f32.max(title_h + subtitle_h + 12.0);
    let footer_area = rect(x, area.y, width, area.height - 12.0);
    let measure_footer = |canvas: &mut ControlCanvas<'_>| {
        if state.step == SetupStep::Welcome {
            let cancel = Button::new("cancel", "Cancel", ButtonVariant::Outline).measure(canvas);
            let apply = Button::new("apply", "Finish", ButtonVariant::Primary).measure(canvas);
            (
                cancel.width.ceil().max(86.0),
                apply.width.ceil().max(100.0),
                cancel.height.max(apply.height).ceil().max(38.0),
            )
        } else {
            (86.0, 100.0, 38.0)
        }
    };
    let (cancel_w, apply_w, footer_h) = measure_footer(canvas);
    let footer_y = footer_area.y + footer_area.height - footer_h;
    let viewport = rect(
        area.x,
        body_top - 1.0,
        area.width,
        (footer_y - body_top - 7.0).max(1.0),
    );

    let (mut body_ops, mut body_hits) = (Vec::new(), Vec::new());
    let bottom = {
        let mut body = ControlCanvas::new(
            &mut body_ops,
            &mut body_hits,
            canvas.palette.0,
            canvas.theme,
            canvas.text_engine,
        );
        body.rtl = canvas.rtl;
        body.text_scale = canvas.text_scale;
        body.font_family.clone_from(&canvas.font_family);
        setup_wizard_cards(&mut body, rect(x, body_top, width, viewport.height), state)
    };
    let extent = (bottom - viewport.y + 1.0).max(0.0);
    let max = (extent - viewport.height).max(0.0);
    let offset = if state.body_scroll.is_finite() {
        state.body_scroll.clamp(0.0, max)
    } else {
        0.0
    };
    if max > 0.0 {
        canvas.clipped(viewport, 0.0, |canvas| {
            canvas.translated(0.0, -offset, |canvas| {
                canvas.ops.extend(body_ops);
                for hit in body_hits {
                    canvas.hit(&hit.id, hit.rect, ControlState::default());
                }
            });
        });
        let sb = OverlayScrollbar::default();
        if let Some(bar) =
            sb.track_and_thumb_rects(viewport, extent, offset, Axis::Vertical, canvas.rtl, 1.0)
        {
            canvas.rect(
                bar.track,
                bar.radius,
                canvas.color(ColorRole::OutlineVariant).multiply_alpha(0.35),
            );
            canvas.rect(
                bar.thumb,
                bar.radius,
                canvas
                    .color(ColorRole::OnSurfaceVariant)
                    .multiply_alpha(0.65),
            );
            canvas.hit(
                "wizard-body-scrollbar:track",
                bar.track_hit,
                ControlState::default(),
            );
            canvas.hit(
                "wizard-body-scrollbar",
                bar.thumb_hit,
                ControlState::default(),
            );
        }
    } else {
        canvas.ops.extend(body_ops);
        canvas.hits.extend(body_hits);
    }
    let right = x + width;
    footer_buttons(
        canvas,
        rect(
            right - apply_w - 8.0 - cancel_w,
            footer_y,
            cancel_w,
            footer_h,
        ),
        rect(right - apply_w, footer_y, apply_w, footer_h),
        "Finish",
        true,
    );
    SetupWizardBodyScroll {
        viewport,
        extent,
        offset,
    }
}

fn wizard_flow(sizes: impl IntoIterator<Item = Size>, width: f32, gap: f32) -> (Vec<Rect>, f32) {
    let mut rects = Vec::new();
    let (mut x, mut y, mut row_height) = (0.0_f32, 0.0_f32, 0.0_f32);
    for size in sizes {
        let size = Size {
            width: size.width.min(width),
            ..size
        };
        if x > 0.0 && x + size.width > width {
            x = 0.0;
            y += row_height + gap;
            row_height = 0.0;
        }
        rects.push(rect(x, y, size.width, size.height));
        row_height = row_height.max(size.height);
        x += size.width + gap;
    }
    (rects, y + row_height)
}

fn setup_wizard_cards(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    state: &SetupWizardParity<'_>,
) -> f32 {
    let SetupWizardParity {
        step,
        wallpaper,
        theme,
        use_wallpaper_colors: wallpaper_colors,
        selected_palette,
        wallpaper_scheme,
        ..
    } = *state;
    use ColorRole::*;
    let m3 = is_m3_expressive(canvas.theme);
    let card_r = if m3 {
        20.0
    } else {
        scaled_radius(canvas.theme, 9.0)
    };
    let Rect { x, y, width, .. } = area;
    let visible_indices: &[usize] = match step {
        SetupStep::Welcome | SetupStep::Appearance => &[0, 1, 2, 3],
        SetupStep::Bar => &[1, 2],
        SetupStep::Plugins | SetupStep::Complete => &[],
    };
    if visible_indices.is_empty() {
        let card = rect(x, y, width, 136.0);
        card_frame(canvas, card, card_r, SurfaceContainer);
        label(
            "Configuration Summary",
            15.0,
            canvas.color(OnSurface),
            700,
            TextAlign::Start,
        )
        .draw(
            canvas,
            rect(card.x + 16.0, card.y + 16.0, width - 32.0, 24.0),
        );
        let wp_line = if wallpaper.is_empty() {
            "Wallpaper: Default"
        } else {
            wallpaper
        };
        let pal_line = if wallpaper_colors {
            "Palette: Derived from wallpaper"
        } else if selected_palette.is_empty() {
            "Palette: Default"
        } else {
            selected_palette
        };
        for (line_idx, text_line) in [
            wp_line.to_owned(),
            format!("Theme Mode: {theme}"),
            pal_line.to_owned(),
        ]
        .into_iter()
        .enumerate()
        {
            label(
                &text_line,
                13.0,
                canvas.color(OnSurfaceVariant),
                400,
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(
                    card.x + 16.0,
                    card.y + 48.0 + line_idx as f32 * 24.0,
                    width - 32.0,
                    22.0,
                ),
            );
        }
        return card.y + card.height;
    }
    let all_rows = [
        (
            "Wallpaper",
            if wallpaper.is_empty() {
                "No wallpaper selected"
            } else {
                wallpaper
            },
        ),
        ("Theme Mode", "Choose dark, light, or automatic appearance"),
        ("Color Scheme", "Quick-select a built-in palette"),
        (
            "Wallpaper Colors",
            "Generate the palette from your wallpaper",
        ),
    ];
    let mut row_cursor_y = y;
    for &index in visible_indices {
        let (title, description) = all_rows[index];
        let heading = label(title, 14.0, canvas.color(OnSurface), 700, TextAlign::Start);
        let mut hint = label(
            description,
            12.0,
            canvas.color(OnSurfaceVariant),
            400,
            TextAlign::Start,
        );
        hint.ellipsis = true;
        let modes = [("dark", "Dark"), ("light", "Light"), ("auto", "Auto")];
        let mut mode_width = 72.0_f32;
        let mut mode_height = 38.0_f32;
        let heading_h = heading.measure(canvas, None).height.ceil().max(22.0);
        let hint_h = hint.measure(canvas, None).height.ceil().max(22.0);
        if index == 1 && step == SetupStep::Welcome {
            for (id, text) in modes {
                let size = Button::new(id, text, ButtonVariant::Outline).measure(canvas);
                mode_width = mode_width.max(size.width.ceil());
                mode_height = mode_height.max(size.height.ceil());
            }
        }
        let palettes = kaze_theme::builtin_palettes::builtin_palettes();
        let mut chosen: Vec<_> = if index == 2 {
            palettes.iter().take(4).collect()
        } else {
            Vec::new()
        };
        if index == 2
            && !selected_palette.is_empty()
            && !chosen
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(selected_palette))
        {
            if let Some(active_preset) = palettes
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(selected_palette))
            {
                if let Some(last) = chosen.get_mut(3) {
                    *last = active_preset;
                } else {
                    chosen.push(active_preset);
                }
            }
        }
        let swatch_span = ColorSwatchPreview::new(&[canvas.color(Primary); 3], 9.0)
            .measure()
            .width;
        let (palette_rects, palette_h) = wizard_flow(
            chosen.iter().map(|preset| {
                let name = label(
                    preset.name,
                    11.0,
                    canvas.color(OnSurface),
                    600,
                    TextAlign::Start,
                )
                .measure(canvas, None);
                Size {
                    width: (name.width + swatch_span + 18.0).ceil().max(128.0),
                    height: (name.height + 4.0).ceil().max(30.0),
                }
            }),
            width - 32.0,
            6.0,
        );
        let schemes = super::settings::WALLPAPER_SCHEMES;
        let mut selected: Vec<_> = if index == 3 && wallpaper_colors {
            schemes.iter().copied().take(5).collect()
        } else {
            Vec::new()
        };
        if !selected.is_empty()
            && !wallpaper_scheme.is_empty()
            && !selected
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(wallpaper_scheme))
        {
            if let Some(scheme) = schemes
                .iter()
                .copied()
                .find(|(key, _)| key.eq_ignore_ascii_case(wallpaper_scheme))
            {
                if let Some(last) = selected.last_mut() {
                    *last = scheme;
                }
            }
        }
        let (scheme_rects, scheme_h) = wizard_flow(
            selected.iter().map(|(key, name)| {
                let sz = Button::new(key, name, ButtonVariant::Outline).measure(canvas);
                Size {
                    width: sz.width.ceil().max(104.0),
                    height: sz.height.ceil().max(28.0),
                }
            }),
            width - 32.0,
            6.0,
        );
        let chip_top = if heading_h > 22.0 || hint_h > 22.0 {
            14.0 + heading_h + hint_h
        } else {
            52.0
        };
        let mode_span = mode_width * 3.0 + 4.0;
        let stack_modes = index == 1 && mode_span + 270.0 + 8.0 > width - 32.0;
        let text_h = heading_h + hint_h + 20.0;
        let row_h = if stack_modes {
            text_h + mode_height + 8.0
        } else if index == 1 {
            text_h.max(70.0)
        } else if index == 2 || (index == 3 && wallpaper_colors) {
            let base_h = if m3 { 94.0_f32 } else { 86.0_f32 };
            base_h.max(chip_top + if index == 2 { palette_h } else { scheme_h } + 4.0)
        } else {
            text_h.max(70.0)
        };
        let row = rect(x, row_cursor_y, width, row_h);
        row_cursor_y += row_h + 10.0;
        card_frame(canvas, row, card_r, SurfaceContainer);
        heading.draw(canvas, rect(row.x + 16.0, row.y + 10.0, 270.0, heading_h));
        hint.draw(
            canvas,
            rect(row.x + 16.0, row.y + 10.0 + heading_h, 270.0, hint_h),
        );
        let right = row.x + row.width - 16.0;
        match index {
            0 => {
                let browse = Button {
                    leading: Some("folder"),
                    ..Button::new("browse", "Browse", ButtonVariant::Outline)
                }
                .measure(canvas);
                let width = browse.width.ceil().max(112.0);
                let height = browse.height.ceil().max(38.0);
                dialog_button(
                    canvas,
                    rect(
                        right - width,
                        row.y + ((row.height - height) * 0.5).floor(),
                        width,
                        height,
                    ),
                    "browse",
                    "Browse",
                    Some("folder"),
                    ButtonVariant::Outline,
                    true,
                );
            }
            1 => {
                let y = if stack_modes {
                    row.y + text_h
                } else {
                    row.y + ((row.height - mode_height) * 0.5).floor()
                };
                for (index, (id, text)) in modes.into_iter().enumerate() {
                    dialog_button(
                        canvas,
                        rect(
                            right - mode_span + index as f32 * (mode_width + 2.0),
                            y,
                            mode_width,
                            mode_height,
                        ),
                        &format!("mode:{id}"),
                        text,
                        None,
                        if theme == id {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        },
                        true,
                    );
                }
            }
            2 => {
                for (preset, pos) in chosen.into_iter().zip(palette_rects) {
                    let chip = rect(
                        row.x + 16.0 + pos.x,
                        row.y + chip_top + pos.y,
                        pos.width,
                        pos.height,
                    );
                    let active =
                        !wallpaper_colors && selected_palette.eq_ignore_ascii_case(preset.name);
                    let (chip_fill, chip_content, chip_border, chip_r) = if m3 {
                        if active {
                            (
                                canvas.color(PrimaryContainer),
                                canvas.color(OnPrimaryContainer),
                                None,
                                15.0,
                            )
                        } else {
                            (
                                canvas.color(SurfaceContainerHigh),
                                canvas.color(OnSurface),
                                None,
                                15.0,
                            )
                        }
                    } else {
                        let variant = if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        };
                        let colors = variant.colors(
                            canvas.palette,
                            canvas.theme,
                            ControlState::default(),
                            None,
                        );
                        (
                            colors.fill,
                            colors.content,
                            (colors.border_width > 0.0)
                                .then_some((colors.border, colors.border_width)),
                            scaled_radius(canvas.theme, 6.0),
                        )
                    };
                    canvas.frame(chip, Radii::uniform(chip_r), chip_fill, chip_border);
                    let preset_pal = if theme == "light" {
                        &preset.light.palette
                    } else {
                        &preset.dark.palette
                    };
                    let swatches = [
                        preset_pal.primary,
                        preset_pal.secondary,
                        preset_pal.tertiary,
                    ]
                    .map(ControlPalette::convert);
                    let mut preview = ColorSwatchPreview::new(&swatches, 9.0);
                    preview.surface = Some(ControlPalette::convert(preset_pal.surface));
                    let p_size = preview.measure();
                    preview.draw(
                        canvas,
                        rect(chip.x + 6.0, chip.y, p_size.width, chip.height),
                    );
                    let mut name_lbl =
                        label(preset.name, 11.0, chip_content, 600, TextAlign::Start);
                    name_lbl.ellipsis = true;
                    name_lbl.draw(
                        canvas,
                        rect(
                            chip.x + 10.0 + p_size.width,
                            chip.y,
                            (chip.width - 18.0 - p_size.width).max(20.0),
                            chip.height,
                        ),
                    );
                    canvas.hit(
                        &format!("palette:{}", preset.name),
                        chip,
                        ControlState::default(),
                    );
                }
            }
            _ => {
                Toggle::new(ToggleSize::Md, wallpaper_colors).draw(
                    canvas,
                    "wallpaper-colors",
                    Point {
                        x: right - 40.0,
                        y: row.y + 23.0,
                    },
                    ControlState::default(),
                );
                if wallpaper_colors {
                    for ((key, title), pos) in selected.into_iter().zip(scheme_rects) {
                        let chip = rect(
                            row.x + 16.0 + pos.x,
                            row.y + chip_top + pos.y,
                            pos.width,
                            pos.height,
                        );
                        let active = wallpaper_scheme.eq_ignore_ascii_case(key);
                        dialog_button(
                            canvas,
                            chip,
                            &format!("scheme:{key}"),
                            title,
                            None,
                            if active {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            },
                            true,
                        );
                    }
                }
            }
        }
    }
    row_cursor_y - 10.0
}
