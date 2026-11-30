use kaze_core::{
    greeter::GreeterColors,
    ui::{self, M3Theme, ShapeScale},
    ClockTime, Color, CornerRadii, FontWeight, PaintCmd, PaletteColors, Rect, TextAlign,
    TextInputState,
};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

pub fn mask_password_bullets(input: &str) -> String {
    "•".repeat(input.graphemes(true).count())
}

pub struct AuthView<'a> {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub dx: f32,
    pub clock: ClockTime,
    pub display_name: &'a str,
    pub initials: &'a str,
    pub avatar: Option<&'a (u32, Arc<[u8]>)>,
    pub input: &'a TextInputState,
    pub placeholder: &'a str,
    pub message: &'a str,
    pub error: bool,
    pub colors: &'a GreeterColors,
}

pub fn paint_auth(commands: &mut Vec<PaintCmd>, view: AuthView<'_>) -> Rect {
    let to = Color::from_hex_or;
    let foreground = to(&view.colors.on_surface, Color::rgba(235, 238, 245, 255));
    let muted = to(&view.colors.on_surface_variant, foreground);
    let accent = to(&view.colors.accent, Color::rgba(122, 162, 247, 255));
    let card_color = to(&view.colors.surface_container, Color::rgba(22, 22, 30, 255));
    let error = to(&view.colors.error, Color::rgba(243, 139, 168, 255));
    let clock_y = (view.height * 0.13).max(12.0);
    commands.push(PaintCmd::TabularText {
        rect: Rect::new(0.0, clock_y, view.width, 96.0),
        text: view.clock.format_hh_mm(),
        color: foreground,
        size: 84.0,
        bold: true,
        align: TextAlign::Center,
    });
    let (year, month, day) = ClockTime::local_ymd();
    commands.push(ui::label(
        Rect::new(0.0, clock_y + 90.0, view.width, 27.0),
        format!("{year:04}-{month:02}-{day:02}"),
        muted,
        16.0,
        FontWeight::Medium,
        TextAlign::Center,
    ));
    let card_w = 380.0_f32.min((view.width - 32.0).max(200.0));
    let card = Rect::new(
        (view.width - card_w) * 0.5 + view.dx,
        ((view.height - 250.0) * 0.52)
            .max(clock_y + 122.0)
            .min((view.height - 252.0).max(0.0)),
        card_w,
        250.0,
    );
    let palette = PaletteColors {
        surface_container_low: view.colors.surface_container.clone(),
        on_surface: view.colors.on_surface.clone(),
        outline_variant: view.colors.on_surface_variant.clone(),
        ..PaletteColors::default()
    };
    ui::panel_shell(
        commands,
        card,
        CornerRadii::uniform(view.corner_radius.max(28.0)),
        M3Theme {
            colors: &palette,
            opacity: 0.97,
            shapes: ShapeScale {
                panel: 28.0,
                card: 16.0,
                tile: 16.0,
                segmented: 16.0,
            },
            high_contrast: false,
        },
        true,
    );
    let avatar = Rect::new(card.x + (card.w - 56.0) * 0.5, card.y + 20.0, 56.0, 56.0);
    if let Some((size, rgba)) = view.avatar {
        commands.push(PaintCmd::ClipPush {
            rect: avatar,
            radii: CornerRadii::uniform(28.0),
        });
        commands.push(PaintCmd::Image {
            rect: avatar,
            width: *size,
            height: *size,
            rgba_premul: Arc::clone(rgba),
        });
        commands.push(PaintCmd::ClipPop);
    } else {
        commands.push(PaintCmd::Circle {
            cx: avatar.x + 28.0,
            cy: avatar.y + 28.0,
            radius: 28.0,
            fill: accent,
        });
        commands.push(PaintCmd::RichText {
            rect: avatar,
            text: view.initials.into(),
            color: to(&view.colors.on_accent, card_color),
            size: 20.0,
            bold: true,
            align: TextAlign::Center,
            max_lines: 1,
        });
    }
    commands.push(PaintCmd::RichText {
        rect: Rect::new(card.x + 16.0, card.y + 86.0, card.w - 32.0, 26.0),
        text: view.display_name.into(),
        color: foreground,
        size: 16.0,
        bold: true,
        align: TextAlign::Center,
        max_lines: 1,
    });
    let field = Rect::new(card.x + 24.0, card.y + 128.0, card.w - 48.0, 44.0);
    commands.push(PaintCmd::RoundedRect {
        rect: field,
        radius: 22.0,
        fill: Some(card_color.blend_over(foreground, 0.06)),
        stroke: Some(if view.error { error } else { accent }),
        stroke_width: 1.5,
    });
    let masked = if view.input.password_mode {
        mask_password_bullets(&view.input.text)
    } else {
        view.input.text.clone()
    };
    let cursor = if view.input.password_mode {
        view.input
            .text
            .get(..view.input.cursor)
            .unwrap_or_default()
            .graphemes(true)
            .count()
            * 3
    } else {
        view.input.cursor
    };
    commands.push(PaintCmd::TextInputField {
        rect: Rect::new(field.x + 12.0, field.y, field.w - 24.0, field.h),
        text: masked,
        preedit: String::new(),
        cursor_byte: cursor,
        selection: None,
        placeholder: view.placeholder.into(),
        password_mode: view.input.password_mode,
        color: foreground,
        preedit_color: accent,
        selection_color: accent.with_opacity(0.35),
        placeholder_color: muted.with_opacity(0.75),
        size: 15.0,
    });
    if !view.message.is_empty() {
        commands.push(PaintCmd::RichText {
            rect: Rect::new(card.x + 16.0, field.y + field.h + 9.0, card.w - 32.0, 39.0),
            text: view.message.into(),
            color: if view.error { error } else { muted },
            size: 12.5,
            bold: false,
            align: TextAlign::Center,
            max_lines: 2,
        });
    }
    card
}
