use std::f32::consts::FRAC_PI_2;

use kaze_render::core::styles::{
    ColorF, FillStyle, Gradient4, GradientStop, ImageFitMode, Radii, RectStyle, ShadowStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, Image, Label, Slider, TextInput,
    TextInputStyle, Toggle, ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::{PopupChrome, RuntimeStyle};
use kaze_ui::{ColorRole, Palette, Point, Rect, Size};

use super::{centered, frame, label, rect, render_rect, surface, Surface, ORACLE_FONT};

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
    let card_w = (screen.width - 32.0).clamp(320.0, 384.0);
    let card_h = 396.0 + if has_error { 42.0 } else { 0.0 };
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
        canvas.kds_surface_frame(
            card,
            12.0,
            canvas.color(SurfaceContainer).multiply_alpha(0.92),
            true,
        );
        let region = |y, h| rect(card.x + 20.0, card.y + y, (card.width - 40.0).max(1.0), h);
        let mut clock = label(
            state.clock,
            64.0,
            canvas.color(OnSurface),
            700,
            TextAlign::Center,
        );
        clock.family = kaze_ui::TABULAR_FONT_FAMILY;
        clock.draw(canvas, region(14.0, 68.0));
        label(
            state.date,
            13.0,
            canvas.color(OnSurfaceVariant),
            400,
            TextAlign::Center,
        )
        .draw(canvas, region(84.0, 22.0));
        let avatar = centered(region(112.0, 72.0), 72.0, 72.0);
        canvas.rect(avatar, 36.0, canvas.color(PrimaryContainer));
        canvas.glyph(avatar, "user", 36.0, canvas.color(OnPrimaryContainer));

        let mut top = 196.0;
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
            top += 44.0;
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
            top += 42.0;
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
        top += 54.0;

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
    pub password_focused: bool,
    pub authenticating: bool,
    pub caps_lock: bool,
    pub pam_error: Option<&'a str>,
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
            password_focused: true,
            authenticating: false,
            caps_lock: false,
            pam_error: None,
            compact: false,
            show_session_buttons: true,
            now_ms: 0,
        }
    }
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
    let box_height =
        296.0 + f32::from(u8::from(has_error)) * 44.0 + f32::from(u8::from(show_actions)) * 54.0;
    let card = centered(screen, (screen.width - 32.0).clamp(1.0, 384.0), box_height);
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
        canvas.kds_surface_frame(
            card,
            12.0,
            canvas.color(SurfaceContainer).multiply_alpha(0.90),
            true,
        );
        canvas.clipped(screen, 0.0, |canvas| {
            let region = |y, h| rect(card.x + 20.0, card.y + y, (card.width - 40.0).max(0.0), h);
            let mut clock = label(
                state.clock,
                64.0,
                canvas.color(OnSurface),
                700,
                TextAlign::Center,
            );
            clock.family = kaze_ui::TABULAR_FONT_FAMILY;
            clock.draw(canvas, region(14.0, 68.0));
            label(
                state.date,
                14.0,
                canvas.color(OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, region(84.0, 22.0));
            let avatar = centered(region(114.0, 72.0), 72.0, 72.0);
            if let Some(texture) = state.avatar {
                image(canvas, avatar, texture, 36.0, ImageFitMode::Cover);
            } else {
                canvas.rect(avatar, 36.0, canvas.color(PrimaryContainer));
                canvas.glyph(avatar, "user", 36.0, canvas.color(OnPrimaryContainer));
            }
            label(
                state.username,
                18.0,
                canvas.color(OnSurface),
                700,
                TextAlign::Center,
            )
            .draw(canvas, region(192.0, 26.0));
            let mut top = 228.0;
            let auth_width = (card.width - 40.0).clamp(1.0, 344.0);
            if let Some(message) = state.pam_error.filter(|text| !text.is_empty()) {
                let banner = centered(region(top, 34.0), auth_width, 34.0);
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
            let row = centered(region(top, 38.0), auth_width, 38.0);
            let prefix = if state.caps_lock && row.width >= 306.0 {
                78.0
            } else {
                0.0
            };
            let unlock = row.width.min(100.0);
            password(
                canvas,
                rect(row.x, row.y, row.width - 8.0 - unlock - prefix, row.height),
                state.password_chars,
                TextInputStyle {
                    font_family: ORACLE_FONT,
                    invalid: has_error,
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
            if show_actions {
                let bar = centered(region(top + 54.0, 38.0), 340.0, 38.0);
                for (i, (text, icon, variant)) in [
                    ("Suspend", "player-pause", ButtonVariant::Outline),
                    ("Reboot", "refresh", ButtonVariant::Outline),
                    ("Shut Down", "power", ButtonVariant::Danger),
                ]
                .into_iter()
                .enumerate()
                {
                    button(
                        canvas,
                        rect(bar.x + i as f32 * 116.0, bar.y, 108.0, bar.height),
                        &format!("session:{i}"),
                        text,
                        Some(icon),
                        variant,
                        !state.authenticating,
                    );
                }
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
        false,
        &RuntimeStyle::default(),
    )
}

pub fn render_polkit_parity(state: &PolkitParity<'_>, palette: &Palette) -> Surface {
    use ColorRole::*;
    let width = state
        .viewport
        .map_or(448.0, |(width, _)| (width as f32 - 28.0).clamp(1.0, 448.0));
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
    surface((w.max(1), h.max(1)), palette, Vec::new(), |canvas| {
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
                    canvas.color(OnSurfaceVariant),
                    400,
                    TextAlign::Start,
                )
                .multiline(TextWrap::Word, 4, true)
                .draw(canvas, rect(x, top, text_width, detail_height));
                top += detail_height + 8.0;
            }
            let right = x + text_width;
            if state.response_required {
                button(
                    canvas,
                    rect(right - 136.0, top, 136.0, 38.0),
                    "authenticate",
                    "Authenticate",
                    None,
                    ButtonVariant::Primary,
                    state.password_chars > 0,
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
        DialogParity::ColorPicker { .. } => (340.0, 422.0, "Choose Color"),
        DialogParity::GlyphPicker { .. } => (540.0, 540.0, "Choose Glyph"),
        DialogParity::SetupWizard { .. } => (620.0, 580.0, "Welcome to Kaze Shell"),
    };
    let chrome = popup(width, height);
    let panel = chrome.content_rect();
    surface(chrome.surface_size(), palette, Vec::new(), |canvas| {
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
            } => color_picker(canvas, content, *color, *hue, *saturation, *value),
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
            } => setup_wizard(
                canvas,
                content,
                wallpaper,
                *telemetry,
                theme,
                *use_wallpaper_colors,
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
    if extent > bounds.height {
        let thumb = (bounds.height * bounds.height / extent).max(24.0);
        let y = bounds.y + (bounds.height - thumb) * offset / (extent - bounds.height);
        let x = bounds.x + bounds.width - 3.0;
        canvas.rect(
            rect(x, y, 3.0, thumb),
            1.5,
            canvas
                .color(ColorRole::OnSurfaceVariant)
                .multiply_alpha(0.65),
        );
        canvas.hit(
            "scroll",
            rect(x - 3.0, bounds.y, 6.0, bounds.height),
            ControlState::default(),
        );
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

fn color_picker(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    color: ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
) {
    let x = area.x;
    let y = area.y;
    let plane = rect(x, y + 42.0, area.width, 188.0);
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
    let bar = rect(x, y + 240.0, area.width, 16.0);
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
    let hex = format!(
        "#{:02X}{:02X}{:02X}",
        byte(color.r),
        byte(color.g),
        byte(color.b)
    );
    canvas.rect(rect(x, y + 266.0, 38.0, 38.0), 6.0, color.with_alpha(1.0));
    field(
        canvas,
        rect(x + 46.0, y + 266.0, area.width - 46.0, 38.0),
        "hex",
        &hex,
        "#RRGGBB",
        ControlState::default(),
    );
    label(
        "Opacity",
        13.0,
        canvas.color(ColorRole::OnSurface),
        400,
        TextAlign::Start,
    )
    .draw(canvas, rect(x, y + 314.0, 78.0, 32.0));
    Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(color.a)).draw(
        canvas,
        "opacity",
        rect(x + 80.0, y + 314.0, area.width - 80.0, 32.0),
        ControlState::default(),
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

fn setup_wizard(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    wallpaper: &str,
    telemetry: bool,
    theme: &str,
    wallpaper_colors: bool,
) {
    use ColorRole::*;
    let x = area.x + 16.0;
    let y = area.y + 12.0;
    let width = area.width - 32.0;
    canvas.glyph(
        rect(x, y, 44.0, 44.0),
        "moon-stars",
        38.0,
        canvas.color(Primary),
    );
    label(
        "Welcome to Kaze Shell",
        18.0,
        canvas.color(OnSurface),
        700,
        TextAlign::Start,
    )
    .draw(canvas, rect(x + 56.0, y, width - 56.0, 26.0));
    label(
        "Make the shell your own before getting started.",
        14.0,
        canvas.color(OnSurfaceVariant),
        400,
        TextAlign::Start,
    )
    .draw(canvas, rect(x + 56.0, y + 26.0, width - 56.0, 24.0));
    for (index, (title, description)) in [
        (
            "Wallpaper",
            if wallpaper.is_empty() {
                "No wallpaper selected"
            } else {
                wallpaper
            },
        ),
        ("Theme Mode", "Choose dark, light, or automatic appearance"),
        (
            "Wallpaper Colors",
            "Generate the palette from your wallpaper",
        ),
        ("Telemetry", "Share anonymous usage statistics"),
    ]
    .into_iter()
    .enumerate()
    {
        let row = rect(x, y + 68.0 + index as f32 * 90.0, width, 74.0);
        frame(canvas, row, 9.0, SurfaceContainer);
        label(title, 14.0, canvas.color(OnSurface), 700, TextAlign::Start)
            .draw(canvas, rect(row.x + 16.0, row.y + 12.0, 270.0, 22.0));
        let mut hint = label(
            description,
            12.0,
            canvas.color(OnSurfaceVariant),
            400,
            TextAlign::Start,
        );
        hint.ellipsis = true;
        hint.draw(canvas, rect(row.x + 16.0, row.y + 34.0, 270.0, 22.0));
        let right = row.x + row.width - 16.0;
        match index {
            0 => button(
                canvas,
                rect(right - 112.0, row.y + 18.0, 112.0, 38.0),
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
                            row.y + 18.0,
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
            _ => Toggle::new(
                ToggleSize::Md,
                if index == 2 {
                    wallpaper_colors
                } else {
                    telemetry
                },
            )
            .draw(
                canvas,
                if index == 2 {
                    "wallpaper-colors"
                } else {
                    "telemetry"
                },
                Point {
                    x: right - 40.0,
                    y: row.y + 25.0,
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
