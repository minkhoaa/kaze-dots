use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ComponentId, ControlState, DesignTokens,
    ElevationLevel, ForegroundRole, TypeRole, HIGH_TEXT_CONTRAST, TEXT_CONTRAST,
};
use kaze_core::{ClockTime, PaintCmd, Rect, TextAlign, TextInputState};
use kaze_ui::primitives::{self, Control, Input};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

const CARD_MAX_WIDTH: f32 = 384.0;
const CLOCK_PLATE_WIDTH: f32 = 240.0;
const AVATAR_SIZE: f32 = 72.0;
const FIELD_HEIGHT: f32 = 40.0;
const MESSAGE_HEIGHT: f32 = 36.0;

pub fn mask_password(input: &str) -> String {
    "*".repeat(input.graphemes(true).count())
}

pub struct AuthView<'a> {
    pub width: f32,
    pub height: f32,
    pub top_reserve: f32,
    pub bottom_reserve: f32,
    pub dx: f32,
    pub clock: ClockTime,
    pub display_name: &'a str,
    pub initials: &'a str,
    pub avatar: Option<&'a (u32, Arc<[u8]>)>,
    pub input: &'a TextInputState,
    pub placeholder: &'a str,
    pub message: &'a str,
    pub error: bool,
    pub badge: Option<&'a str>,
    pub waiting: bool,
    pub design: &'a DesignTokens,
}

pub fn paint_auth(commands: &mut Vec<PaintCmd>, view: AuthView<'_>) -> Rect {
    let design = view.design;
    let modal = design.color(ColorRole::Background(BackgroundRole::Modal));
    let foreground = design.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        modal,
        if design.high_contrast {
            HIGH_TEXT_CONTRAST
        } else {
            TEXT_CONTRAST
        },
    );
    let muted = design.foreground_for(
        ColorRole::Foreground(ForegroundRole::Muted),
        modal,
        TEXT_CONTRAST,
    );

    let inset = design.geometry.panel_inset.0;
    let gap = design.geometry.item_gap.0;
    let clock_line = design.typography.style(TypeRole::DisplayXl).line_height.0;
    let title_line = design.typography.style(TypeRole::TitleMd).line_height.0;
    let clock_height = clock_line + title_line + inset;
    let preferred_card_height =
        inset * 2.0 + AVATAR_SIZE + title_line + FIELD_HEIGHT + MESSAGE_HEIGHT + gap * 3.0;
    let vertical_space =
        (view.height - view.top_reserve - view.bottom_reserve - gap * 3.0).max(0.0);
    let fit = (vertical_space / (clock_height + preferred_card_height)).clamp(0.0, 1.0);
    let clock_height = clock_height * fit;
    let card_height = preferred_card_height * fit;
    let clock_top = (view.height
        - card_height
        - clock_height
        - view.top_reserve
        - view.bottom_reserve
        - gap * 2.0)
        .max(0.0);
    let clock_y = (view.height * 0.13).min(clock_top);
    let clock_w = CLOCK_PLATE_WIDTH.min((view.width - inset * 2.0).max(0.0));
    let card_w = CARD_MAX_WIDTH.min((view.width - inset * 2.0).max(0.0));
    let clock = Rect::new((view.width - clock_w) * 0.5, clock_y, clock_w, clock_height);
    let radius = design.geometry.panel_radius.0;
    primitives::draw_panel(commands, design, clock, radius, ElevationLevel::Level3);
    primitives::draw_text(
        commands,
        design,
        Rect::new(clock.x, clock.y, clock.w, clock_line * fit),
        view.clock.format_hh_mm(),
        foreground,
        TypeRole::DisplayXl,
        TextAlign::Center,
        1,
    );
    let (year, month, day) = ClockTime::local_ymd();
    primitives::draw_text(
        commands,
        design,
        Rect::new(
            clock.x,
            clock.y + clock_line * fit,
            clock.w,
            title_line * fit,
        ),
        format!("{year:04}-{month:02}-{day:02}"),
        muted,
        TypeRole::TitleMd,
        TextAlign::Center,
        1,
    );

    let card_y = ((view.height - card_height) * 0.52)
        .max(clock.y + clock.h + view.top_reserve + gap * 2.0)
        .min((view.height - card_height - view.bottom_reserve).max(0.0));
    let card = Rect::new(
        (view.width - card_w) * 0.5 + view.dx,
        card_y,
        card_w,
        card_height,
    );
    primitives::draw_panel(commands, design, card, radius, ElevationLevel::Level3);

    let avatar_side = (AVATAR_SIZE * fit).min(card.w);
    let avatar = Rect::new(
        card.x + (card.w - avatar_side) * 0.5,
        card.y + inset * fit,
        avatar_side,
        avatar_side,
    );
    let image = view.avatar.map(|(size, pixels)| PaintCmd::Image {
        rect: avatar,
        width: *size,
        height: *size,
        rgba_premul: Arc::clone(pixels),
    });
    primitives::draw_avatar(commands, design, avatar, image, view.initials);
    if let Some(label) = view.badge {
        let badge = design.components.metrics(ComponentId::LabelBadge);
        let width = (inset * 6.0).min(card.w * 0.35);
        primitives::draw_badge(
            commands,
            design,
            Rect::new(
                card.x + card.w - inset - width,
                avatar.y,
                width,
                badge.height.0,
            ),
            label,
            AccentRole::Warning,
        );
    }

    let text_x = card.x + inset.min(card.w * 0.5);
    let text_w = (card.w - inset * 2.0).max(0.0);
    let title_y = avatar.y + avatar.h + gap * fit;
    primitives::draw_text(
        commands,
        design,
        Rect::new(text_x, title_y, text_w, title_line * fit),
        view.display_name,
        foreground,
        TypeRole::TitleMd,
        TextAlign::Center,
        1,
    );
    let field = Rect::new(
        text_x,
        title_y + (title_line + gap) * fit,
        text_w,
        FIELD_HEIGHT * fit,
    );
    let focused = Control::new(field, BackgroundRole::Modal).with_state(ControlState {
        keyboard_focus: !view.waiting,
        disabled: view.waiting,
        ..ControlState::default()
    });
    let masked = view
        .input
        .password_mode
        .then(|| mask_password(&view.input.text));
    let cursor = if masked.is_some() {
        view.input
            .text
            .get(..view.input.cursor)
            .unwrap_or_default()
            .graphemes(true)
            .count()
    } else {
        view.input.cursor
    };
    primitives::draw_input(
        commands,
        design,
        focused,
        Input {
            text: masked.as_deref().unwrap_or(&view.input.text),
            preedit: "",
            cursor_byte: cursor,
            selection: None,
            placeholder: view.placeholder,
            password: view.input.password_mode,
            error: view.error,
        },
    );
    if !view.message.is_empty() {
        let color = if view.error {
            design.foreground_for(
                ColorRole::Accent(AccentRole::Danger, AccentPart::Ink),
                modal,
                TEXT_CONTRAST,
            )
        } else {
            muted
        };
        primitives::draw_text(
            commands,
            design,
            Rect::new(
                text_x,
                field.y + field.h + gap * fit,
                text_w,
                MESSAGE_HEIGHT * fit,
            ),
            view.message,
            color,
            TypeRole::Caption,
            TextAlign::Center,
            2,
        );
    }
    card
}
