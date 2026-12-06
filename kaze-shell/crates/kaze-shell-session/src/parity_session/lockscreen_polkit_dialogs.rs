use std::f32::consts::FRAC_PI_2;

use kaze_render::core::styles::{
    ColorF, FillStyle, Gradient4, GradientStop, ImageFitMode, Radii, RectStyle, ShadowStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_ui::input::InputEvent;
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ColorSwatchPreview, ControlCanvas, ControlPalette, ControlState, Image,
    Label, Slider, SliderMetrics, TextInput, TextInputStyle, Toggle, ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::{OverlayScrollbar, PopupChrome, RuntimeStyle};
use kaze_ui::{Axis, ColorRole, Palette, Point, Rect, Size};

use crate::dialogs::TextFieldBuffer;
use crate::setup_wizard::SetupStep;

use super::{centered, frame, label, rect, render_rect, shadow, surface, Surface, ORACLE_FONT};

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

pub fn render_greeter_parity(state: &GreeterParity<'_>, palette: &Palette) -> Surface {
    use ColorRole::*;
    let (width, height) = (state.width.max(1), state.height.max(1));
    let screen = rect(0.0, 0.0, width as f32, height as f32);
    let has_error = state.status_error.is_some_and(|text| !text.is_empty());
    let card_w = (screen.width - 32.0).clamp(320.0, 480.0);
    let card_h = 376.0 + if has_error { 44.0 } else { 0.0 };
    let card = centered(screen, card_w, card_h);
    surface((width, height), palette, Vec::new(), |canvas| {
        canvas.rect(screen, 0.0, canvas.color(Surface));
        if let Some(wallpaper) = state.wallpaper {
            image(canvas, screen, wallpaper, 0.0, ImageFitMode::Cover);
            canvas.ops.push(PaintOp::BlurRegion {
                rect: render_rect(screen),
                radius: 12.0,
            });
            canvas.rect(screen, 0.0, canvas.color(Scrim).with_alpha(0.45));
        }
        canvas.frame(
            card,
            Radii::uniform(12.0),
            canvas.color(SurfaceContainer).multiply_alpha(0.92),
            Some((canvas.color(OutlineVariant).multiply_alpha(0.9), 1.0)),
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
                Radii::uniform(6.0),
                canvas.color(SurfaceContainerHigh),
                Some((canvas.color(OutlineVariant), 1.0)),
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
                Radii::uniform(6.0),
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
    pub now_ms: u64,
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
            now_ms: 0,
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
    input.draw(
        canvas,
        id,
        bounds,
        TextInputStyle {
            font_family: ORACLE_FONT,
            ..TextInputStyle::default()
        },
        state,
        0,
    );
}

fn password(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    count: usize,
    style: TextInputStyle<'_>,
    state: ControlState,
    now: u64,
) {
    let mut input = TextInput::new("x".repeat(count.min(4096)));
    input.placeholder = "Password".to_owned();
    input.set_password(true);
    input.draw(canvas, "password", bounds, style, state, now);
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

pub fn render_lockscreen_parity(state: &LockscreenParity<'_>, palette: &Palette) -> Surface {
    use ColorRole::*;
    let (width, height) = (state.width.max(1), state.height.max(1));
    let screen = rect(0.0, 0.0, width as f32, height as f32);
    let show_actions = state.show_session_buttons && screen.width >= 380.0;
    let has_error = state.pam_error.is_some_and(|text| !text.is_empty());
    let has_fingerprint = state
        .fingerprint_status
        .is_some_and(|text| !text.is_empty());
    let has_media = state.media_title.is_some_and(|text| !text.is_empty());
    let box_height = 306.0
        + f32::from(u8::from(has_error)) * 44.0
        + f32::from(u8::from(has_fingerprint)) * 26.0
        + f32::from(u8::from(has_media)) * 50.0
        + f32::from(u8::from(show_actions)) * 54.0;
    let card = centered(
        screen,
        (screen.width - 32.0)
            .max(1.0)
            .min(if state.compact { 400.0 } else { 760.0 }),
        box_height,
    );
    surface((width, height), palette, Vec::new(), |canvas| {
        canvas.rect(screen, 0.0, ColorF::black());
        if let Some(wallpaper) = state.wallpaper {
            image(canvas, screen, wallpaper, 0.0, ImageFitMode::Cover);
            canvas.ops.push(PaintOp::BlurRegion {
                rect: render_rect(screen),
                radius: 12.0,
            });
            canvas.rect(screen, 0.0, canvas.color(Scrim).with_alpha(0.45));
        }
        canvas.frame(
            card,
            Radii::uniform(12.0),
            canvas.color(SurfaceContainer).multiply_alpha(0.88),
            Some((canvas.color(OutlineVariant).multiply_alpha(0.88), 1.0)),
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
                    Radii::uniform(6.0),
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
                let mut input = TextInput::new(state.password_plain.unwrap_or_default());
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
                canvas.rect(caps, 6.0, canvas.color(SecondaryContainer));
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
                    Radii::uniform(8.0),
                    canvas.color(SurfaceContainerHigh).multiply_alpha(0.85),
                    Some((canvas.color(OutlineVariant), 1.0)),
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
                let chip_w = (layout.chars().count() as f32 * 7.5 + 24.0).clamp(56.0, 140.0);
                let chip = rect(
                    card.x + card.width - chip_w - 14.0,
                    card.y + 14.0,
                    chip_w,
                    26.0,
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
                    Radii::uniform(6.0),
                    if state.keyboard_layout_switchable {
                        colors.fill
                    } else {
                        canvas.color(SurfaceContainerHigh)
                    },
                    Some((
                        if state.keyboard_layout_switchable && state.keyboard_layout_hovered {
                            canvas.color(Primary)
                        } else {
                            canvas.color(OutlineVariant)
                        },
                        1.0,
                    )),
                );
                label(
                    layout,
                    11.0,
                    if state.keyboard_layout_switchable {
                        colors.content
                    } else {
                        canvas.color(OnSurfaceVariant)
                    },
                    600,
                    TextAlign::Center,
                )
                .draw(canvas, chip);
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

fn block_height(canvas: &mut ControlCanvas<'_>, label: &Label<'_>, width: f32, lines: u32) -> f32 {
    label
        .measure(canvas, Some(width))
        .height
        .min(lines as f32 * (label.size + 6.0))
}

fn popup(width: f32, height: f32) -> PopupChrome {
    PopupChrome::new(
        Size { width, height },
        ShadowStyle::default(),
        true,
        &RuntimeStyle::default(),
    )
}

pub fn render_polkit_parity(state: &PolkitParity<'_>, palette: &Palette) -> Surface {
    use ColorRole::*;
    let width = state
        .viewport
        .map_or(480.0, |(width, _)| (width as f32 - 28.0).clamp(1.0, 480.0));
    let text_width = (width - 32.0).max(1.0);
    let message_width = (text_width - 60.0).max(1.0);
    let message = wrap_long_runs(state.message);
    let prompt = wrap_long_runs(state.prompt);
    let detail = state
        .supplementary
        .filter(|text| !text.is_empty())
        .map(wrap_long_runs);
    let (message_height, prompt_height, detail_height) = kaze_render::with_exact_text(|engine| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas =
            ControlCanvas::new(&mut ops, &mut hits, palette, Default::default(), engine);
        let mut measure = |text: &str, width, size, lines| {
            let text = Label {
                family: ORACLE_FONT,
                size,
                ..Label::new(text)
            }
            .multiline(TextWrap::Word, lines, true);
            if text.text.is_empty() {
                0.0
            } else {
                block_height(&mut canvas, &text, width, lines)
            }
        };
        (
            measure(&message, message_width, 14.0, 6),
            measure(&prompt, text_width, 14.0, 3),
            measure(detail.as_deref().unwrap_or_default(), text_width, 13.0, 4),
        )
    });
    let head_height = (26.0 + message_height).max(48.0);
    let height = 32.0
        + head_height
        + 12.0
        + 38.0
        + if prompt_height > 0.0 {
            prompt_height + 8.0
        } else {
            0.0
        }
        + if state.response_required { 46.0 } else { 0.0 }
        + if detail_height > 0.0 {
            detail_height + 8.0
        } else {
            0.0
        };
    let chrome = popup(width, height);
    let (w, h) = state.viewport.unwrap_or_else(|| chrome.surface_size());
    let panel = state.viewport.map_or_else(
        || chrome.content_rect(),
        |_| centered(rect(0.0, 0.0, w as f32, h as f32), width, height),
    );
    let ops = shadow(palette, panel, 12.0, ShadowStyle::default(), 1.0);
    surface((w.max(1), h.max(1)), palette, ops, |canvas| {
        frame(canvas, panel, 12.0, Surface);
        canvas.clipped(rect(0.0, 0.0, w as f32, h as f32), 0.0, |canvas| {
            let x = panel.x + 16.0;
            let y = panel.y + 16.0;
            let icon = rect(x, y, 48.0, 48.0);
            if let Some(texture) = state.icon {
                image(canvas, icon, texture, 0.0, ImageFitMode::Contain);
            } else {
                canvas.glyph(icon, "shield-lock", 31.0, canvas.color(OnSurfaceVariant));
            }
            label(
                state.title,
                16.0,
                canvas.color(Primary),
                700,
                TextAlign::Start,
            )
            .draw(canvas, rect(x + 60.0, y, message_width, 22.0));
            label(
                &message,
                14.0,
                canvas.color(OnSurface),
                400,
                TextAlign::Start,
            )
            .multiline(TextWrap::Word, 6, true)
            .draw(
                canvas,
                rect(x + 60.0, y + 26.0, message_width, message_height),
            );
            let mut top = y + head_height + 12.0;
            if prompt_height > 0.0 {
                label(
                    &prompt,
                    14.0,
                    canvas.color(if state.error { Error } else { OnSurface }),
                    400,
                    TextAlign::Start,
                )
                .multiline(TextWrap::Word, 3, true)
                .draw(canvas, rect(x, top, text_width, prompt_height));
                top += prompt_height + 8.0;
            }
            if state.response_required {
                password(
                    canvas,
                    rect(x, top, text_width, 38.0),
                    state.password_chars,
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
            if let Some(detail) = &detail {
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
            let right = x + text_width;
            if let Some(identity) = state.identity.filter(|text| !text.is_empty()) {
                let id_w = (identity.chars().count() as f32 * 8.0 + 44.0).clamp(96.0, 180.0);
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
            if state.response_required {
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
            let cancel_right = if state.response_required {
                right - 144.0
            } else {
                right
            };
            button(
                canvas,
                rect(cancel_right - 84.0, top, 84.0, 38.0),
                "cancel",
                "Cancel",
                None,
                ButtonVariant::Outline,
                true,
            );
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

#[derive(Clone, Debug)]
pub enum DialogParity<'a> {
    File {
        directory: &'a str,
        entries: &'a [FileEntry<'a>],
        mode: FilePickerMode,
        query: &'a str,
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
        telemetry: bool,
        theme: &'a str,
        use_wallpaper_colors: bool,
        selected_palette: &'a str,
    },
}

pub fn render_dialog_parity(state: &DialogParity<'_>, palette: &Palette) -> Surface {
    let (width, height, title) = match state {
        DialogParity::File { mode, .. } => (
            720.0,
            506.0,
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
    let chrome = popup(width, height);
    let panel = chrome.content_rect();
    let ops = shadow(palette, panel, 12.0, ShadowStyle::default(), 1.0);
    surface(chrome.surface_size(), palette, ops, |canvas| {
        frame(canvas, panel, 12.0, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        if !matches!(state, DialogParity::SetupWizard { .. }) {
            label(
                title,
                16.0,
                canvas.color(ColorRole::OnSurface),
                700,
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(content.x, content.y, content.width - 40.0, 32.0),
            );
        }
        button(
            canvas,
            rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
            "close",
            "",
            Some("x"),
            ButtonVariant::Ghost,
            true,
        );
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
                query,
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
                telemetry,
                theme,
                use_wallpaper_colors,
                selected_palette,
            } => setup_wizard_with_palette(
                canvas,
                content,
                SetupStep::Welcome,
                wallpaper,
                *telemetry,
                theme,
                *use_wallpaper_colors,
                selected_palette,
            ),
        }
    })
}

fn footer(canvas: &mut ControlCanvas<'_>, area: Rect, caption: &str, enabled: bool) {
    let right = area.x + area.width;
    let y = area.y + area.height - 38.0;
    button(
        canvas,
        rect(right - 194.0, y, 86.0, 38.0),
        "cancel",
        "Cancel",
        None,
        ButtonVariant::Outline,
        true,
    );
    button(
        canvas,
        rect(right - 100.0, y, 100.0, 38.0),
        "apply",
        caption,
        None,
        ButtonVariant::Primary,
        enabled,
    );
}

#[allow(clippy::too_many_arguments)]
fn file_picker(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    directory: &str,
    entries: &[FileEntry<'_>],
    mode: FilePickerMode,
    query: &str,
    selected: Option<usize>,
    grid: bool,
    hidden: bool,
    name: &str,
    scroll: f32,
) {
    let x = area.x;
    let y = area.y;
    button(
        canvas,
        rect(x, y + 40.0, 32.0, 32.0),
        "parent",
        "",
        Some("arrow-up"),
        ButtonVariant::Tonal,
        true,
    );
    let crumbs = directory.split('/').filter(|s| !s.is_empty());
    canvas.clipped(
        rect(x + 38.0, y + 40.0, area.width - 38.0, 32.0),
        0.0,
        |canvas| {
            let mut left = x + 38.0;
            for (i, text) in std::iter::once("/").chain(crumbs).enumerate() {
                let width = (text.chars().count() as f32 * 8.0 + 20.0).clamp(32.0, 232.0);
                button(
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
        },
    );
    field(
        canvas,
        rect(x, y + 80.0, 320.0, 38.0),
        "search",
        query,
        "Filter files...",
        ControlState::default(),
    );
    for (id, glyph, checked, left) in [
        ("list", "list", !grid, area.width - 130.0),
        ("grid", "grid-dots", grid, area.width - 86.0),
        ("hidden", "eye", hidden, area.width - 42.0),
    ] {
        button(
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
    let bounds = rect(x, y + 126.0, area.width, area.height - 178.0);
    let query = query.to_lowercase();
    let rows: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            (hidden || !e.name.starts_with('.')) && e.name.to_lowercase().contains(&query)
        })
        .collect();
    let row_height = if grid { 122.0 } else { 32.0 };
    let cols = if grid { 4 } else { 1 };
    let height = rows.len().div_ceil(cols) as f32 * row_height;
    let offset = scroll.clamp(0.0, (height - bounds.height).max(0.0));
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
            let variant = if selected == Some(index) {
                ButtonVariant::Primary
            } else if grid {
                ButtonVariant::Tonal
            } else {
                ButtonVariant::Ghost
            };
            if grid {
                let colors =
                    variant.colors(canvas.palette, canvas.theme, ControlState::default(), None);
                canvas.frame(
                    tile,
                    Radii::uniform(9.0),
                    colors.fill,
                    Some((colors.border, colors.border_width)),
                );
                let preview = rect(tile.x + 12.0, tile.y + 12.0, tile.width - 24.0, 68.0);
                if let Some(texture) = entry.thumbnail {
                    image(canvas, preview, texture, 6.0, ImageFitMode::Contain);
                } else {
                    canvas.glyph(preview, icon, 36.0, colors.content);
                }
                let mut text = label(entry.name, 13.0, colors.content, 400, TextAlign::Center);
                text.ellipsis = true;
                text.draw(canvas, rect(preview.x, tile.y + 82.0, preview.width, 26.0));
                canvas.hit(&id, tile, ControlState::default());
            } else {
                Button {
                    leading: Some(icon),
                    align: TextAlign::Start,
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
    overlay_scroll(canvas, bounds, height, offset);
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

    pub fn handle_input(
        &mut self,
        event: &InputEvent,
        palette: &Palette,
    ) -> Option<ColorPickerOutcome> {
        let (_, hits) = render_color_picker_state(self, palette);
        let find_hit = |id: &str| hits.iter().find(|h| h.id == id).map(|h| h.rect);
        match event {
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let hit_id = hits
                    .iter()
                    .rev()
                    .find(|h| h.rect.contains(*position))
                    .map(|h| h.id.as_str());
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
                if next_field != self.focused_field {
                    self.focused_field = next_field;
                    if let Some(field) = next_field {
                        let now_ms = self.now_ms;
                        self.active_buffer_mut(field).move_end(now_ms);
                    }
                }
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
    let color = state.current_color();
    let (width, height) = (360.0, 504.0);
    let chrome = popup(width, height);
    let panel = chrome.content_rect();
    let ops = shadow(palette, panel, 12.0, ShadowStyle::default(), 1.0);
    surface(chrome.surface_size(), palette, ops, |canvas| {
        frame(canvas, panel, 12.0, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        label(
            "Choose Color",
            16.0,
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        )
        .draw(
            canvas,
            rect(content.x, content.y, content.width - 40.0, 32.0),
        );
        button(
            canvas,
            rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
            "close",
            "",
            Some("x"),
            ButtonVariant::Ghost,
            true,
        );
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
    let (width, height) = (360.0, 504.0);
    let chrome = popup(width, height);
    let panel = chrome.content_rect();
    let ops = shadow(palette, panel, 12.0, ShadowStyle::default(), 1.0);
    surface(chrome.surface_size(), palette, ops, |canvas| {
        frame(canvas, panel, 12.0, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        label(
            "Choose Color",
            16.0,
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        )
        .draw(
            canvas,
            rect(content.x, content.y, content.width - 40.0, 32.0),
        );
        button(
            canvas,
            rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
            "close",
            "",
            Some("x"),
            ButtonVariant::Ghost,
            true,
        );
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
    input.draw(
        canvas,
        id,
        bounds,
        TextInputStyle {
            font_family: ORACLE_FONT,
            ..TextInputStyle::default()
        },
        ControlState {
            focused,
            ..ControlState::default()
        },
        now_ms,
    );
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
    let x = area.x;
    let y = area.y;
    let plane = rect(x, y + 40.0, area.width, 180.0);
    let white = ColorF::rgba(1.0, 1.0, 1.0, 1.0);
    let hue = if hue.is_finite() {
        hue.rem_euclid(1.0)
    } else {
        0.0
    };
    gradient(
        canvas,
        plane,
        &[(0.0, white), (1.0, hue_color(hue))],
        0.0,
        6.0,
    );
    gradient(
        canvas,
        plane,
        &[(0.0, ColorF::transparent()), (1.0, ColorF::black())],
        FRAC_PI_2,
        6.0,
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
    canvas.rect(rect(x, y + 256.0, 38.0, 38.0), 6.0, color);
    button(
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
    label(
        "Opacity",
        13.0,
        canvas.color(ColorRole::OnSurface),
        400,
        TextAlign::Start,
    )
    .draw(canvas, rect(x, opacity_y, 78.0, 32.0));
    Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(color.a)).draw(
        canvas,
        "opacity",
        rect(x + 80.0, opacity_y, area.width - 80.0, 32.0),
        ControlState::default(),
    );
    let format = picker_state.map_or(ColorPickerFormat::Hex, |s| s.format);
    button(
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
            Button {
                leading: Some(glyph),
                glyph_size: Some(22.0),
                ..Button::new(
                    &format!("glyph:{index}"),
                    "",
                    if selected == Some(index) {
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
    pub telemetry: bool,
    pub theme: &'a str,
    pub use_wallpaper_colors: bool,
    pub selected_palette: &'a str,
    pub step: SetupStep,
    pub file_dialog_open: bool,
    pub directory: &'a str,
    pub entries: &'a [FileEntry<'a>],
    pub selected_file: Option<usize>,
    pub file_scroll: f32,
}

impl Default for SetupWizardParity<'_> {
    fn default() -> Self {
        Self {
            wallpaper: "",
            telemetry: false,
            theme: "dark",
            use_wallpaper_colors: false,
            selected_palette: "Kanagawa",
            step: SetupStep::Welcome,
            file_dialog_open: false,
            directory: "/",
            entries: &[],
            selected_file: None,
            file_scroll: 0.0,
        }
    }
}

pub fn render_setup_wizard_parity(state: &SetupWizardParity<'_>, palette: &Palette) -> Surface {
    let (width, height) = (640.0, 650.0);
    let chrome = popup(width, height);
    let panel = chrome.content_rect();
    let ops = shadow(palette, panel, 12.0, ShadowStyle::default(), 1.0);
    surface(chrome.surface_size(), palette, ops, |canvas| {
        frame(canvas, panel, 12.0, ColorRole::Surface);
        let content = rect(panel.x + 12.0, panel.y + 12.0, width - 24.0, height - 24.0);
        button(
            canvas,
            rect(content.x + content.width - 32.0, content.y, 32.0, 32.0),
            "close",
            "",
            Some("x"),
            ButtonVariant::Ghost,
            true,
        );
        setup_wizard_with_palette(
            canvas,
            content,
            state.step,
            state.wallpaper,
            state.telemetry,
            state.theme,
            state.use_wallpaper_colors,
            state.selected_palette,
        );
        if state.file_dialog_open {
            let modal = rect(
                content.x + 16.0,
                content.y + 36.0,
                content.width - 32.0,
                content.height - 64.0,
            );
            canvas.rect(
                content,
                12.0,
                canvas.color(ColorRole::Scrim).multiply_alpha(0.45),
            );
            frame(canvas, modal, 12.0, ColorRole::Surface);
            canvas.hit("file-dialog:scrim", panel, ControlState::default());
            let inner = rect(
                modal.x + 12.0,
                modal.y + 12.0,
                modal.width - 24.0,
                modal.height - 24.0,
            );
            label(
                "Select Wallpaper",
                15.0,
                canvas.color(ColorRole::OnSurface),
                700,
                TextAlign::Start,
            )
            .draw(canvas, rect(inner.x, inner.y, inner.width - 40.0, 28.0));
            button(
                canvas,
                rect(inner.x + inner.width - 32.0, inner.y, 28.0, 28.0),
                "file-dialog:cancel",
                "",
                Some("x"),
                ButtonVariant::Ghost,
                true,
            );
            let list_bounds = rect(inner.x, inner.y + 40.0, inner.width, inner.height - 88.0);
            let row_h = 34.0;
            let extent = state.entries.len() as f32 * row_h;
            let offset = state
                .file_scroll
                .clamp(0.0, (extent - list_bounds.height).max(0.0));
            canvas.clipped(list_bounds, 0.0, |canvas| {
                for (index, entry) in state.entries.iter().enumerate() {
                    let row = rect(
                        list_bounds.x,
                        list_bounds.y + index as f32 * row_h - offset,
                        list_bounds.width - 10.0,
                        row_h - 2.0,
                    );
                    if row.y + row.height <= list_bounds.y
                        || row.y >= list_bounds.y + list_bounds.height
                    {
                        continue;
                    }
                    Button {
                        leading: Some(if entry.directory { "folder" } else { "photo" }),
                        align: TextAlign::Start,
                        ..Button::new(
                            &format!("file:{index}"),
                            entry.name,
                            if state.selected_file == Some(index) {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            },
                        )
                    }
                    .draw(canvas, row);
                }
            });
            overlay_scroll(canvas, list_bounds, extent, offset);
            let fy = inner.y + inner.height - 36.0;
            button(
                canvas,
                rect(inner.x + inner.width - 190.0, fy, 86.0, 36.0),
                "file-dialog:cancel",
                "Cancel",
                None,
                ButtonVariant::Outline,
                true,
            );
            button(
                canvas,
                rect(inner.x + inner.width - 96.0, fy, 96.0, 36.0),
                "file-dialog:apply",
                "Select",
                None,
                ButtonVariant::Primary,
                state.selected_file.is_some(),
            );
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn setup_wizard_with_palette(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    step: SetupStep,
    wallpaper: &str,
    telemetry: bool,
    theme: &str,
    wallpaper_colors: bool,
    selected_palette: &str,
) {
    use ColorRole::*;
    let x = area.x + 16.0;
    let y = area.y + 12.0;
    let width = area.width - 32.0;
    let (heading, subheading) = match step {
        SetupStep::Welcome => (
            "Welcome to Kaze Shell",
            "Make the shell your own before getting started.",
        ),
        SetupStep::Appearance => (
            "Appearance",
            "Choose your wallpaper, theme mode, and palette.",
        ),
        SetupStep::Bar => ("Panel & Bar", "Review your panel and theme selections."),
        SetupStep::Plugins => (
            "Plugins & Telemetry",
            "Configure optional telemetry and extensions.",
        ),
        SetupStep::Complete => ("Setup Complete", "Kaze Shell is ready to use."),
    };
    canvas.glyph(
        rect(x, y, 44.0, 44.0),
        "moon-stars",
        38.0,
        canvas.color(Primary),
    );
    label(
        heading,
        18.0,
        canvas.color(OnSurface),
        700,
        TextAlign::Start,
    )
    .draw(canvas, rect(x + 56.0, y, width - 56.0, 26.0));
    label(
        subheading,
        14.0,
        canvas.color(OnSurfaceVariant),
        400,
        TextAlign::Start,
    )
    .draw(canvas, rect(x + 56.0, y + 26.0, width - 56.0, 24.0));
    let visible_indices: &[usize] = match step {
        SetupStep::Welcome => &[0, 1, 2, 3, 4],
        SetupStep::Appearance => &[0, 1, 2, 3],
        SetupStep::Bar => &[1, 2],
        SetupStep::Plugins => &[4],
        SetupStep::Complete => &[],
    };
    if visible_indices.is_empty() {
        let card = rect(x, y + 64.0, width, 160.0);
        frame(canvas, card, 9.0, SurfaceContainer);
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
            format!(
                "Telemetry: {}",
                if telemetry { "Enabled" } else { "Disabled" }
            ),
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
        ("Telemetry", "Share anonymous usage statistics"),
    ];
    let mut row_cursor_y = y + 64.0;
    for &index in visible_indices {
        let (title, description) = all_rows[index];
        let row_h = if index == 2 { 86.0 } else { 70.0 };
        let row = rect(x, row_cursor_y, width, row_h);
        row_cursor_y += row_h + 10.0;
        frame(canvas, row, 9.0, SurfaceContainer);
        label(title, 14.0, canvas.color(OnSurface), 700, TextAlign::Start)
            .draw(canvas, rect(row.x + 16.0, row.y + 10.0, 270.0, 22.0));
        let mut hint = label(
            description,
            12.0,
            canvas.color(OnSurfaceVariant),
            400,
            TextAlign::Start,
        );
        hint.ellipsis = true;
        hint.draw(canvas, rect(row.x + 16.0, row.y + 32.0, 270.0, 22.0));
        let right = row.x + row.width - 16.0;
        match index {
            0 => button(
                canvas,
                rect(right - 112.0, row.y + 16.0, 112.0, 38.0),
                "browse",
                "Browse",
                Some("folder"),
                ButtonVariant::Outline,
                true,
            ),
            1 => {
                for (index, (id, text)) in [("dark", "Dark"), ("light", "Light"), ("auto", "Auto")]
                    .into_iter()
                    .enumerate()
                {
                    button(
                        canvas,
                        rect(
                            right - 220.0 + index as f32 * 74.0,
                            row.y + 16.0,
                            72.0,
                            38.0,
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
                let palettes = kaze_theme::builtin_palettes::builtin_palettes();
                let mut chosen: Vec<_> = palettes.iter().take(4).collect();
                if !selected_palette.is_empty()
                    && !chosen
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(selected_palette))
                {
                    if let Some(active_preset) = palettes
                        .iter()
                        .find(|p| p.name.eq_ignore_ascii_case(selected_palette))
                    {
                        if chosen.len() == 4 {
                            chosen[3] = active_preset;
                        } else {
                            chosen.push(active_preset);
                        }
                    }
                }
                let chip_w = 128.0;
                let gap = 6.0;
                let start_x = row.x + 16.0;
                let chip_y = row.y + 52.0;
                for (p_idx, preset) in chosen.into_iter().enumerate() {
                    let chip = rect(
                        start_x + p_idx as f32 * (chip_w + gap),
                        chip_y,
                        chip_w,
                        26.0,
                    );
                    let active =
                        !wallpaper_colors && selected_palette.eq_ignore_ascii_case(preset.name);
                    let variant = if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    };
                    let colors =
                        variant.colors(canvas.palette, canvas.theme, ControlState::default(), None);
                    canvas.frame(
                        chip,
                        Radii::uniform(6.0),
                        colors.fill,
                        Some((colors.border, colors.border_width)),
                    );
                    let swatches = [
                        preset.dark.palette.primary,
                        preset.dark.palette.secondary,
                        preset.dark.palette.tertiary,
                    ]
                    .map(ControlPalette::convert);
                    let mut preview = ColorSwatchPreview::new(&swatches, 9.0);
                    preview.surface = Some(ControlPalette::convert(preset.dark.palette.surface));
                    let p_size = preview.measure();
                    preview.draw(
                        canvas,
                        rect(chip.x + 6.0, chip.y, p_size.width, chip.height),
                    );
                    let mut name_lbl =
                        label(preset.name, 11.0, colors.content, 600, TextAlign::Start);
                    name_lbl.ellipsis = true;
                    name_lbl.draw(
                        canvas,
                        rect(
                            chip.x + 10.0 + p_size.width,
                            chip.y,
                            (chip.width - 14.0 - p_size.width).max(20.0),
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
            _ => Toggle::new(
                ToggleSize::Md,
                if index == 3 {
                    wallpaper_colors
                } else {
                    telemetry
                },
            )
            .draw(
                canvas,
                if index == 3 {
                    "wallpaper-colors"
                } else {
                    "telemetry"
                },
                Point {
                    x: right - 40.0,
                    y: row.y + 23.0,
                },
                ControlState::default(),
            ),
        }
    }
    footer(
        canvas,
        rect(x, area.y, width, area.height - 12.0),
        "Finish",
        true,
    );
}
