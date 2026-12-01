use kaze_core::design::{
    AccentPart, AccentRole, Alpha, BackgroundRole, BorderRole, ColorRole, ComponentId,
    ControlState, DesignTokens, ElevationLevel, ForegroundRole, TypeRole, ACTIVE_PILL_CLEARANCE,
    FOCUS_GAP, FOCUS_LINE, HAIRLINE, HIGH_TEXT_CONTRAST, MARK_CONTRAST, MIN_TARGET, TEXT_CONTRAST,
    THUMB, TRACK,
};
use kaze_core::surface::{DesignInputPaint, DesignPaint};
use kaze_core::{
    Color, CornerRadii, HitTarget, IconKind, PaintCmd, Rect, SurfaceSpec, TextAlign, ThemeMode,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlLayout {
    pub visual: Rect,
    pub content: Rect,
    pub hit: Option<Rect>,
    pub focus: Rect,
    pub clip: Rect,
}

impl ControlLayout {
    pub fn hit_target(&self, id: impl Into<String>) -> Option<HitTarget> {
        Some(HitTarget {
            rect: self.hit?,
            id: id.into(),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Control {
    pub rect: Rect,
    pub parent: BackgroundRole,
    pub state: ControlState,
}

impl Control {
    pub fn new(rect: Rect, parent: BackgroundRole) -> Self {
        Self {
            rect,
            parent,
            state: ControlState::default(),
        }
    }

    pub fn with_state(self, state: ControlState) -> Self {
        Self { state, ..self }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Content<'a> {
    pub text: &'a str,
    pub icon: Option<IconKind>,
}

#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    pub text: &'a str,
    pub preedit: &'a str,
    pub cursor_byte: usize,
    pub selection: Option<(usize, usize)>,
    pub placeholder: &'a str,
    pub password: bool,
    pub error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Ghost,
    Icon,
    CompactIcon,
    Pill,
    Danger,
    DangerArmed,
}

impl Button {
    fn component(self) -> ComponentId {
        match self {
            Self::Primary => ComponentId::PrimaryButton,
            Self::Secondary => ComponentId::SecondaryButton,
            Self::Ghost => ComponentId::GhostButton,
            Self::Icon => ComponentId::IconButton,
            Self::CompactIcon => ComponentId::CompactIconButton,
            Self::Pill => ComponentId::PillButton,
            Self::Danger | Self::DangerArmed => ComponentId::DangerButton,
        }
    }
}

fn inset(rect: Rect, x: f32, y: f32) -> Rect {
    let x = x.min(rect.w * 0.5);
    let y = y.min(rect.h * 0.5);
    Rect::new(rect.x + x, rect.y + y, rect.w - x * 2.0, rect.h - y * 2.0)
}

pub fn layout_control(
    tokens: &DesignTokens,
    control: Control,
    component: ComponentId,
) -> ControlLayout {
    let metrics = tokens.components.metrics(component);
    let visual = control.rect;
    let min_inset = if matches!(
        component,
        ComponentId::StatusDot | ComponentId::Progress | ComponentId::Scrollbar
    ) {
        0.0
    } else if control.state.keyboard_focus {
        FOCUS_GAP.0 + f32::from(FOCUS_LINE.0)
    } else {
        2.0
    };
    let max_pad_x = ((visual.w - 12.0) * 0.5).max(min_inset);
    let max_pad_y = ((visual.h - 12.0) * 0.5).max(min_inset);
    let pad_x = metrics.pad_x.0.min(max_pad_x).max(min_inset);
    let pad_y = metrics.pad_y.0.min(max_pad_y).max(min_inset);
    let content = inset(visual, pad_x, pad_y);
    let focus = inset(visual, FOCUS_GAP.0, FOCUS_GAP.0);
    let min_x = (MIN_TARGET.0 - visual.w).max(0.0) * 0.5;
    let min_y = (MIN_TARGET.0 - visual.h).max(0.0) * 0.5;
    ControlLayout {
        visual,
        content,
        hit: (!control.state.disabled).then(|| inset(visual, -min_x, -min_y)),
        focus,
        clip: visual,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    value: impl Into<String>,
    color: Color,
    role: TypeRole,
    align: TextAlign,
    max_lines: u8,
) {
    commands.push(text(tokens, rect, value, color, role, align, max_lines));
}

pub fn text(
    tokens: &DesignTokens,
    rect: Rect,
    value: impl Into<String>,
    color: Color,
    role: TypeRole,
    align: TextAlign,
    max_lines: u8,
) -> PaintCmd {
    PaintCmd::Design(DesignPaint::Text {
        rect,
        text: value.into(),
        color,
        style: tokens.typography.style(role),
        align,
        max_lines,
    })
}

pub fn draw_icon(
    commands: &mut Vec<PaintCmd>,
    rect: Rect,
    icon: IconKind,
    color: Color,
    filled: bool,
    level: Option<u8>,
) {
    commands.push(PaintCmd::Design(DesignPaint::Icon {
        rect,
        kind: icon,
        color,
        filled,
        level,
    }));
}

pub fn draw_hairline(commands: &mut Vec<PaintCmd>, rect: Rect, vertical: bool, color: Color) {
    commands.push(PaintCmd::Design(DesignPaint::Hairline {
        rect,
        vertical,
        color,
    }));
}

pub fn draw_frame(
    commands: &mut Vec<PaintCmd>,
    rect: Rect,
    radii: CornerRadii,
    fill: Color,
    border: Color,
    border_pixels: u8,
    specular: Color,
) {
    commands.push(PaintCmd::Design(DesignPaint::Frame {
        rect,
        radii,
        fill,
        border,
        border_pixels,
        specular,
    }));
}

pub fn hover_feedback(rect: Rect, radius: f32, backing: Color, progress: f32) -> PaintCmd {
    let white = Color::rgba(255, 255, 255, 255);
    let black = Color::rgba(0, 0, 0, 255);
    let ink = if kaze_core::design::contrast_ratio(backing, white)
        >= kaze_core::design::contrast_ratio(backing, black)
    {
        white
    } else {
        black
    };
    PaintCmd::Design(DesignPaint::Frame {
        rect,
        radii: CornerRadii::uniform(radius),
        fill: ink.with_opacity(kaze_core::design::Alpha::A08.0 * progress),
        border: Color::TRANSPARENT,
        border_pixels: 0,
        specular: Color::TRANSPARENT,
    })
}

pub fn fill_rect(commands: &mut Vec<PaintCmd>, rect: Rect, radius: f32, fill: Color) {
    draw_frame(
        commands,
        rect,
        CornerRadii::uniform(radius),
        fill,
        Color::TRANSPARENT,
        0,
        Color::TRANSPARENT,
    );
}

fn outline(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    layout: ControlLayout,
    control: Control,
    radius: f32,
    fill: Color,
    rest_border: Option<BorderRole>,
) {
    let state = control.state;
    let backing = tokens
        .color(ColorRole::Background(control.parent))
        .blend_over(fill, 1.0);
    let emphasized = !state.disabled && tokens.high_contrast;
    let border = rest_border.map(|role| {
        if role == BorderRole::ControlEmphasis || (emphasized && role == BorderRole::Control) {
            tokens.foreground_for(
                ColorRole::Border(BorderRole::ControlEmphasis),
                backing,
                MARK_CONTRAST,
            )
        } else {
            tokens.color(ColorRole::Border(role))
        }
    });
    let width = if emphasized && rest_border != Some(BorderRole::Decorative) {
        FOCUS_LINE.0
    } else {
        HAIRLINE.0
    };
    draw_frame(
        commands,
        layout.visual,
        CornerRadii::uniform(radius),
        fill,
        border.unwrap_or(Color::TRANSPARENT),
        if border.is_some() { width } else { 0 },
        Color::TRANSPARENT,
    );
    if state.keyboard_focus && !state.disabled {
        let focus =
            tokens.foreground_for(ColorRole::Border(BorderRole::Focus), backing, MARK_CONTRAST);
        draw_frame(
            commands,
            layout.focus,
            CornerRadii::uniform((radius - FOCUS_GAP.0).max(0.0)),
            Color::TRANSPARENT,
            focus,
            FOCUS_LINE.0,
            Color::TRANSPARENT,
        );
    }
}

fn text_foreground(
    tokens: &DesignTokens,
    color: ColorRole,
    background: Color,
    state: ControlState,
) -> Color {
    if state.disabled {
        tokens.color(ColorRole::Foreground(ForegroundRole::Disabled))
    } else {
        let threshold =
            if tokens.high_contrast && color == ColorRole::Foreground(ForegroundRole::Primary) {
                HIGH_TEXT_CONTRAST
            } else {
                TEXT_CONTRAST
            };
        tokens.foreground_for(color, background, threshold)
    }
}

#[allow(clippy::too_many_arguments)]
fn control_content(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    content: Content<'_>,
    component: ComponentId,
    color: Color,
    selected: bool,
    align: TextAlign,
) {
    let metrics = tokens.components.metrics(component);
    let mut text_rect = rect;
    if let Some(icon) = content.icon {
        let side = metrics.icon_size.0.min(rect.w).min(rect.h);
        let x = if content.text.is_empty() {
            rect.x + (rect.w - side) * 0.5
        } else {
            rect.x
        };
        draw_icon(
            commands,
            Rect::new(x, rect.y + (rect.h - side) * 0.5, side, side),
            icon,
            color,
            selected,
            None,
        );
        let leading = side + metrics.icon_gap.0;
        text_rect.x += leading;
        text_rect.w = (text_rect.w - leading).max(0.0);
    }
    if !content.text.is_empty() {
        draw_text(
            commands,
            tokens,
            text_rect,
            content.text,
            color,
            if component == ComponentId::PillButton {
                TypeRole::LabelSm
            } else {
                TypeRole::LabelMd
            },
            align,
            1,
        );
    }
}

pub fn draw_button(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    variant: Button,
    content: Content<'_>,
) -> ControlLayout {
    let component = variant.component();
    let metrics = tokens.components.metrics(component);
    let layout = layout_control(tokens, control, component);
    let state = control.state;
    let tint = if matches!(variant, Button::Danger | Button::DangerArmed) {
        AccentRole::Danger
    } else {
        AccentRole::Accent
    };
    let solid = matches!(variant, Button::Primary | Button::DangerArmed);
    let raised = matches!(variant, Button::Secondary | Button::Pill);
    let background = if raised {
        BackgroundRole::Card
    } else {
        control.parent
    };
    let parent = tokens.color(ColorRole::Background(control.parent));
    let fill = if solid && !state.disabled {
        tokens.solid_background(tint, state)
    } else if !raised
        && matches!(variant, Button::Ghost | Button::Icon | Button::CompactIcon)
        && (state.disabled || !(state.hovered || state.pressed || state.selected))
    {
        Color::TRANSPARENT
    } else {
        tokens.tonal_background(background, state, tint)
    };
    let ink = if solid {
        ColorRole::Accent(tint, AccentPart::OnFill)
    } else if state.selected || variant == Button::Danger {
        ColorRole::Accent(tint, AccentPart::Ink)
    } else {
        ColorRole::Foreground(ForegroundRole::Primary)
    };
    let ink = text_foreground(tokens, ink, if fill.a > 0 { fill } else { parent }, state);
    let border = if tokens.high_contrast || variant == Button::Danger {
        Some(BorderRole::Control)
    } else if raised && !state.disabled && (state.hovered || state.pressed) {
        Some(BorderRole::Decorative)
    } else {
        None
    };
    let paint_fill = if raised {
        raised_panel_fill(tokens, control.parent, fill)
    } else {
        fill
    };
    outline(
        commands,
        tokens,
        layout,
        control,
        metrics.radius.0,
        paint_fill,
        border,
    );
    control_content(
        commands,
        tokens,
        layout.content,
        content,
        component,
        ink,
        state.selected,
        TextAlign::Center,
    );
    layout
}

pub fn draw_list_row(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    content: Content<'_>,
) -> ControlLayout {
    let component = ComponentId::ListRow;
    let mut layout = layout_control(tokens, control, component);
    let state = control.state;
    let backing = tokens.color(ColorRole::Background(control.parent));
    let tint = tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Tint));
    let selected = state.selected && !state.disabled;
    let hover = !state.disabled && (state.hovered || state.pressed);
    let fill = if hover {
        tokens.tonal_background(control.parent, state, AccentRole::Accent)
    } else if selected {
        tint
    } else {
        Color::TRANSPARENT
    };
    let background = backing.blend_over(fill, 1.0);
    let foreground = text_foreground(
        tokens,
        ColorRole::Foreground(ForegroundRole::Primary),
        background,
        state,
    );
    let radius = if control.parent == BackgroundRole::Popover {
        let menu = tokens.components.metrics(ComponentId::ContextMenu);
        tokens
            .radius
            .concentric(menu.radius, menu.pad_x)
            .0
            .min(tokens.components.metrics(component).radius.0)
    } else {
        tokens.components.metrics(component).radius.0
    };
    outline(commands, tokens, layout, control, radius, fill, None);
    if selected {
        draw_active_indicator(commands, tokens, layout.visual, background);
        let min_x = layout.visual.x + ACTIVE_PILL_CLEARANCE.0;
        if layout.content.x < min_x {
            let shift = min_x - layout.content.x;
            layout.content.x = min_x;
            layout.content.w = (layout.content.w - shift).max(0.0);
        }
    }
    control_content(
        commands,
        tokens,
        layout.content,
        content,
        component,
        foreground,
        control.state.selected,
        TextAlign::Left,
    );
    layout
}

pub fn draw_active_indicator(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    row: Rect,
    background: Color,
) {
    let height = (row.h * 0.48).clamp(12.0, 20.0).min(row.h);
    let mark = tokens.foreground_for(
        ColorRole::Accent(AccentRole::Accent, AccentPart::Mark),
        background,
        MARK_CONTRAST,
    );
    fill_rect(
        commands,
        Rect::new(row.x + 4.0, row.y + (row.h - height) * 0.5, 3.0, height),
        1.5,
        mark,
    );
}

pub fn draw_input(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    value: Input<'_>,
) -> ControlLayout {
    draw_editor(commands, tokens, control, value, ComponentId::TextInput)
}

pub fn draw_search(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    value: Input<'_>,
) -> ControlLayout {
    draw_editor(commands, tokens, control, value, ComponentId::SearchInput)
}

fn draw_editor(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    value: Input<'_>,
    component: ComponentId,
) -> ControlLayout {
    let mut layout = layout_control(tokens, control, component);
    let state = control.state;
    let metrics = tokens.components.metrics(component);
    let fill = tokens.tonal_background(BackgroundRole::Inset, state, AccentRole::Accent);
    let foreground = text_foreground(
        tokens,
        ColorRole::Foreground(ForegroundRole::Primary),
        fill,
        state,
    );
    let placeholder = text_foreground(
        tokens,
        ColorRole::Foreground(ForegroundRole::Muted),
        fill,
        state,
    );
    outline(
        commands,
        tokens,
        layout,
        control,
        metrics.radius.0,
        fill,
        Some(BorderRole::Decorative),
    );
    if value.error {
        let error = tokens.foreground_for(
            ColorRole::Accent(AccentRole::Danger, AccentPart::Mark),
            fill,
            MARK_CONTRAST,
        );
        draw_hairline(
            commands,
            Rect::new(
                layout.visual.x,
                layout.visual.y + layout.visual.h - 1.0,
                layout.visual.w,
                1.0,
            ),
            false,
            error,
        );
    }
    if component == ComponentId::SearchInput {
        let side = metrics.icon_size.0.min(layout.content.h);
        draw_icon(
            commands,
            Rect::new(
                layout.content.x,
                layout.content.y + (layout.content.h - side) * 0.5,
                side,
                side,
            ),
            IconKind::Search,
            foreground,
            false,
            None,
        );
        let leading = side + metrics.icon_gap.0;
        layout.content.x += leading;
        layout.content.w = (layout.content.w - leading).max(0.0);
    }
    commands.push(PaintCmd::Design(DesignPaint::Input(Box::new(
        DesignInputPaint {
            rect: layout.content,
            text: value.text.into(),
            preedit: value.preedit.into(),
            cursor_byte: value.cursor_byte,
            selection: value.selection,
            placeholder: value.placeholder.into(),
            password: value.password,
            focused: !state.disabled && state.keyboard_focus,
            color: foreground,
            preedit_color: tokens.foreground_for(
                ColorRole::Accent(AccentRole::Accent, AccentPart::Mark),
                fill,
                MARK_CONTRAST,
            ),
            selection_color: tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Tint)),
            placeholder_color: placeholder,
            style: tokens.typography.style(TypeRole::BodyMd),
        },
    ))));
    layout
}

pub fn draw_toggle(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    mut control: Control,
    on: bool,
) -> ControlLayout {
    control.state.selected = on && !control.state.disabled;
    let layout = layout_control(tokens, control, ComponentId::Toggle);
    let state = control.state;
    let track = inset(control.rect, 2.0, 2.0);
    let radius = track.h * 0.5;
    let fill = if on && !state.disabled {
        tokens.solid_background(AccentRole::Accent, state)
    } else {
        tokens.tonal_background(BackgroundRole::Track, state, AccentRole::Accent)
    };
    let part = ControlLayout {
        visual: track,
        ..layout
    };
    outline(
        commands,
        tokens,
        part,
        control,
        radius,
        fill,
        if tokens.high_contrast {
            Some(BorderRole::Control)
        } else if !state.disabled && (state.hovered || state.pressed) {
            Some(BorderRole::Decorative)
        } else {
            None
        },
    );
    let side = (track.h - 4.0).max(0.0);
    let x = if on {
        track.x + track.w - side - 2.0
    } else {
        track.x + 2.0
    };
    let thumb = if on {
        ColorRole::Accent(AccentRole::Accent, AccentPart::OnFill)
    } else {
        ColorRole::Foreground(ForegroundRole::Secondary)
    };
    fill_rect(
        commands,
        Rect::new(x, track.y + 2.0, side, side),
        side * 0.5,
        text_foreground(tokens, thumb, fill, state),
    );
    layout
}

pub fn draw_progress(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    track: Rect,
    ratio: f32,
    role: AccentRole,
) {
    let fill = tokens.color(ColorRole::Background(BackgroundRole::Track));
    let track_radius = track.h * 0.5;
    draw_frame(
        commands,
        track,
        CornerRadii::uniform(track_radius),
        fill,
        tokens
            .color(ColorRole::Border(BorderRole::Control))
            .with_opacity(if tokens.high_contrast { 1.0 } else { 0.0 }),
        if tokens.high_contrast { HAIRLINE.0 } else { 0 },
        Color::TRANSPARENT,
    );
    let mark = tokens.foreground_for(
        ColorRole::Accent(role, AccentPart::Mark),
        fill,
        MARK_CONTRAST,
    );
    fill_rect(
        commands,
        Rect::new(track.x, track.y, track.w * ratio.clamp(0.0, 1.0), track.h),
        track_radius,
        mark,
    );
}

pub fn draw_slider(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    ratio: f32,
) -> ControlLayout {
    draw_slider_with_accent(commands, tokens, control, ratio, AccentRole::Accent)
}

pub fn draw_slider_with_accent(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    ratio: f32,
    accent: AccentRole,
) -> ControlLayout {
    let layout = layout_control(tokens, control, ComponentId::Slider);
    let track = Rect::new(
        layout.content.x,
        layout.visual.y + (layout.visual.h - TRACK.0) * 0.5,
        layout.content.w,
        TRACK.0,
    );
    draw_progress(commands, tokens, track, ratio, accent);
    let thumb = Rect::new(
        track.x + track.w * ratio.clamp(0.0, 1.0) - THUMB.0 * 0.5,
        track.y + (track.h - THUMB.0) * 0.5,
        THUMB.0,
        THUMB.0,
    );
    let fill = tokens.color(ColorRole::Background(BackgroundRole::Track));
    let thumb_color = text_foreground(
        tokens,
        ColorRole::Foreground(ForegroundRole::Primary),
        fill,
        control.state,
    );
    let halo = if tokens.high_contrast {
        tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::OnLight),
            thumb_color,
            MARK_CONTRAST,
        )
    } else if control.state.hovered || control.state.pressed {
        tokens
            .color(ColorRole::Foreground(ForegroundRole::OnLight))
            .with_opacity(Alpha::A12.0)
    } else {
        Color::TRANSPARENT
    };
    draw_frame(
        commands,
        thumb,
        CornerRadii::uniform(THUMB.0 * 0.5),
        thumb_color,
        halo,
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
    if control.state.keyboard_focus && !control.state.disabled {
        let focus = tokens.foreground_for(
            ColorRole::Border(BorderRole::Focus),
            tokens.color(ColorRole::Background(control.parent)),
            MARK_CONTRAST,
        );
        draw_frame(
            commands,
            layout.focus,
            CornerRadii::uniform(tokens.geometry.control_radius.0),
            Color::TRANSPARENT,
            focus,
            FOCUS_LINE.0,
            Color::TRANSPARENT,
        );
    }
    layout
}

pub fn panel_background(
    tokens: &DesignTokens,
    elevation: ElevationLevel,
    opacity: Option<f32>,
) -> Color {
    tokens
        .color(ColorRole::Background(
            tokens.elevation.style(elevation).background,
        ))
        .with_opacity(tokens.elevation.opacity(elevation, opacity))
}

pub fn draw_panel_frame(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    radius: f32,
    elevation: ElevationLevel,
    fill: Color,
    bordered: bool,
) {
    let style = tokens.elevation.style(elevation);
    draw_frame(
        commands,
        rect,
        CornerRadii::uniform(radius),
        fill,
        panel_border(tokens, fill),
        if bordered { style.border_width.0 } else { 0 },
        tokens.color(ColorRole::Border(BorderRole::Specular(elevation))),
    );
}

fn panel_border(tokens: &DesignTokens, fill: Color) -> Color {
    if tokens.high_contrast {
        tokens.foreground_for(
            ColorRole::Border(BorderRole::ControlEmphasis),
            fill,
            MARK_CONTRAST,
        )
    } else {
        tokens.color(ColorRole::Border(BorderRole::Decorative))
    }
}

pub fn draw_panel(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    radius: f32,
    elevation: ElevationLevel,
) {
    draw_panel_frame(
        commands,
        tokens,
        rect,
        radius,
        elevation,
        panel_background(tokens, elevation, None),
        true,
    );
}

pub fn draw_opaque_panel(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    radius: f32,
    elevation: ElevationLevel,
) {
    draw_panel_frame(
        commands,
        tokens,
        rect,
        radius,
        elevation,
        panel_background(tokens, elevation, Some(1.0)),
        true,
    );
}

pub fn draw_surface_frame(
    spec: &mut SurfaceSpec,
    tokens: &DesignTokens,
    elevation: ElevationLevel,
) {
    let mut frame = Vec::with_capacity(1);
    let rect = Rect::new(0.0, 0.0, spec.width as f32, spec.height as f32);
    let radius = if spec.corner_radius > 0.0 {
        spec.corner_radius.min(tokens.geometry.panel_radius.0)
    } else {
        tokens.geometry.panel_radius.0
    };
    draw_panel(&mut frame, tokens, rect, radius, elevation);
    spec.background = Color::TRANSPARENT;
    spec.border_color = Color::TRANSPARENT;
    spec.border_width = 0.0;
    spec.commands.splice(0..0, frame);
}

pub fn draw_notch(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    bottom_radius: f32,
    flare_radius: f32,
) {
    let elevation = ElevationLevel::Level1;
    let style = tokens.elevation.style(elevation);
    let fill = panel_background(tokens, elevation, None);
    commands.push(PaintCmd::NotchPill {
        rect,
        bottom_radius,
        flare_radius,
        fill,
        stroke: Some(panel_border(tokens, fill)),
        stroke_width: f32::from(style.border_width.0),
        specular: tokens.color(ColorRole::Border(BorderRole::Specular(elevation))),
    });
}

pub fn draw_card(commands: &mut Vec<PaintCmd>, tokens: &DesignTokens, rect: Rect, radius: f32) {
    draw_tonal_card(
        commands,
        tokens,
        Control::new(rect, BackgroundRole::Panel),
        radius,
    );
}

pub fn draw_tonal_card(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    control: Control,
    radius: f32,
) {
    let fill = tokens.tonal_background(BackgroundRole::Card, control.state, AccentRole::Accent);
    let radius = radius.min(tokens.geometry.card_radius.0);
    if tokens.high_contrast {
        draw_frame(
            commands,
            control.rect,
            CornerRadii::uniform(radius),
            fill,
            panel_border(tokens, fill),
            HAIRLINE.0,
            Color::TRANSPARENT,
        );
    } else {
        fill_rect(
            commands,
            control.rect,
            radius,
            raised_panel_fill(tokens, control.parent, fill),
        );
    }
}

fn raised_panel_fill(tokens: &DesignTokens, parent: BackgroundRole, fill: Color) -> Color {
    if parent != BackgroundRole::Panel
        || tokens.mode != ThemeMode::Dark
        || tokens.elevation.opacity(ElevationLevel::Level1, None) >= 1.0
    {
        return fill;
    }
    let backing = tokens.color(ColorRole::Background(parent));
    let base = [backing.r, backing.g, backing.b].map(f32::from);
    let target = [fill.r, fill.g, fill.b].map(f32::from);
    let delta: [f32; 3] = std::array::from_fn(|i| target[i] - base[i]);
    let coverage = (0..3)
        .map(|i| {
            if delta[i] > 0.0 {
                delta[i] / (255.0 - base[i])
            } else if delta[i] < 0.0 {
                -delta[i] / base[i]
            } else {
                0.0
            }
        })
        .fold(0.0_f32, f32::max);
    let alpha = (coverage * 255.0).ceil().max(1.0);
    let [r, g, b] = std::array::from_fn(|i| (base[i] + delta[i] * 255.0 / alpha).round() as u8);
    Color::rgba(r, g, b, alpha as u8)
}

pub fn draw_popover(commands: &mut Vec<PaintCmd>, tokens: &DesignTokens, rect: Rect) {
    let radius = tokens.components.metrics(ComponentId::Popover).radius.0;
    draw_opaque_panel(commands, tokens, rect, radius, ElevationLevel::Level2);
}

pub fn draw_badge(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    text: &str,
    role: AccentRole,
) {
    let metrics = tokens.components.metrics(ComponentId::LabelBadge);
    let (fill, ink) = if role == AccentRole::Danger && tokens.mode == ThemeMode::Dark {
        let base = tokens.tonal_background(BackgroundRole::Card, ControlState::default(), role);
        let fill = base.blend_over(
            tokens.color(ColorRole::Accent(role, AccentPart::Fill)),
            0.24,
        );
        let ink = tokens.foreground_for(
            ColorRole::Accent(role, AccentPart::Ink),
            fill,
            TEXT_CONTRAST,
        );
        (fill, ink)
    } else {
        let fill = tokens.tonal_background(
            BackgroundRole::Card,
            ControlState {
                selected: true,
                ..ControlState::default()
            },
            role,
        );
        let ink = tokens.foreground_for(
            ColorRole::Accent(role, AccentPart::Ink),
            fill,
            TEXT_CONTRAST,
        );
        (fill, ink)
    };
    fill_rect(commands, rect, metrics.radius.0.min(rect.h * 0.5), fill);
    draw_text(
        commands,
        tokens,
        inset(rect, metrics.pad_x.0, metrics.pad_y.0),
        text,
        ink,
        TypeRole::Micro,
        TextAlign::Center,
        1,
    );
}

pub fn draw_concave_corner(
    tokens: &DesignTokens,
    corner: kaze_core::CornerPos,
    radius: f32,
) -> PaintCmd {
    PaintCmd::ConcaveCorner {
        corner,
        radius,
        color: tokens.color(ColorRole::Background(BackgroundRole::Base)),
    }
}

pub fn draw_tooltip(commands: &mut Vec<PaintCmd>, tokens: &DesignTokens, rect: Rect, label: &str) {
    let background = tokens.color(ColorRole::Background(BackgroundRole::Top));
    let border = tokens.color(ColorRole::Border(BorderRole::Decorative));
    let metrics = tokens.components.metrics(ComponentId::Tooltip);
    draw_frame(
        commands,
        rect,
        CornerRadii::uniform(metrics.radius.0),
        background,
        border,
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
    let ink = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        background,
        TEXT_CONTRAST,
    );
    draw_text(
        commands,
        tokens,
        inset(rect, metrics.pad_x.0, metrics.pad_y.0),
        label,
        ink,
        TypeRole::Caption,
        TextAlign::Center,
        1,
    );
}

pub fn draw_status_dot(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    parent: BackgroundRole,
    role: AccentRole,
) {
    let background = tokens.color(ColorRole::Background(parent));
    let mark = tokens.foreground_for(
        ColorRole::Accent(role, AccentPart::Mark),
        background,
        MARK_CONTRAST,
    );
    fill_rect(commands, rect, rect.w.min(rect.h) * 0.5, mark);
}

pub fn draw_swatch(commands: &mut Vec<PaintCmd>, tokens: &DesignTokens, rect: Rect, sample: Color) {
    let radius = tokens.components.metrics(ComponentId::Swatch).radius.0;
    let edge = tokens.foreground_for(
        ColorRole::Border(BorderRole::ControlEmphasis),
        sample,
        MARK_CONTRAST,
    );
    draw_frame(
        commands,
        rect,
        CornerRadii::uniform(radius),
        sample,
        edge,
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
}

pub fn draw_thumbnail(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    image: PaintCmd,
) {
    let radius = tokens.components.metrics(ComponentId::Thumbnail).radius.0;
    let radii = CornerRadii::uniform(radius);
    let background = tokens.color(ColorRole::Background(BackgroundRole::ImageWell));
    fill_rect(commands, rect, radius, background);
    commands.push(PaintCmd::ClipPush { rect, radii });
    commands.push(image);
    commands.push(PaintCmd::ClipPop);
    draw_frame(
        commands,
        rect,
        radii,
        Color::TRANSPARENT,
        tokens.color(ColorRole::Border(BorderRole::Decorative)),
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
}

pub fn draw_avatar(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    image: Option<PaintCmd>,
    initials: &str,
) {
    let radius = rect.w.min(rect.h) * 0.5;
    let background = tokens.color(ColorRole::Background(BackgroundRole::Card));
    let radii = CornerRadii::uniform(radius);
    fill_rect(commands, rect, radius, background);
    if let Some(image) = image {
        commands.push(PaintCmd::ClipPush { rect, radii });
        commands.push(image);
        commands.push(PaintCmd::ClipPop);
    } else {
        let ink = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Primary),
            background,
            TEXT_CONTRAST,
        );
        draw_text(
            commands,
            tokens,
            rect,
            initials,
            ink,
            TypeRole::TitleMd,
            TextAlign::Center,
            1,
        );
    }
    draw_frame(
        commands,
        rect,
        radii,
        Color::TRANSPARENT,
        tokens.color(ColorRole::Border(BorderRole::Decorative)),
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
}

pub fn draw_chart(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    values: &[f32],
    parent: BackgroundRole,
    role: AccentRole,
) {
    if values.len() < 2 {
        return;
    }
    let background = tokens.color(ColorRole::Background(parent));
    let mark = tokens.foreground_for(
        ColorRole::Accent(role, AccentPart::Mark),
        background,
        MARK_CONTRAST,
    );
    let dx = rect.w / (values.len() - 1) as f32;
    let points = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            (
                rect.x + dx * index as f32,
                rect.y + rect.h * (1.0 - value.clamp(0.0, 1.0)),
            )
        })
        .collect();
    commands.push(PaintCmd::Polyline {
        points,
        color: mark,
        width: kaze_core::design::GRAPH_LINE.0,
        closed: false,
        fill: None,
    });
}

pub fn draw_gauge(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    ratio: f32,
    color: Color,
) {
    let stroke = kaze_core::design::TRACK.0;
    let radius = (rect.w.min(rect.h) - stroke).max(0.0) * 0.5;
    if radius == 0.0 {
        return;
    }
    let track = tokens.color(ColorRole::Background(BackgroundRole::Track));
    for (sweep, ink) in [(360.0, track), (360.0 * ratio.clamp(0.0, 1.0), color)] {
        if sweep > 0.0 {
            commands.push(PaintCmd::Arc {
                cx: rect.x + rect.w * 0.5,
                cy: rect.y + rect.h * 0.5,
                radius,
                start_deg: -90.0,
                sweep_deg: sweep,
                color: ink,
                width: stroke,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{
        design::{DesignOverrides, ThemeSeed},
        LayoutPreset,
    };

    #[test]
    fn raised_card_stays_lighter_over_a_bright_blurred_backdrop() {
        let tokens = DesignTokens::resolve(
            ThemeMode::Dark,
            LayoutPreset::Island,
            ThemeSeed::Wallpaper(Color::rgba(234, 209, 169, 255)),
            false,
            &DesignOverrides::default(),
        );
        let parent = BackgroundRole::Panel;
        let base = tokens.color(ColorRole::Background(parent));
        let card = tokens.color(ColorRole::Background(BackgroundRole::Card));
        let paint = raised_panel_fill(&tokens, parent, card);
        assert_eq!(base.blend_over(paint, 1.0), card);
        for shade in [0, 128, 255] {
            let backdrop = Color::rgba(shade, shade, shade, 255);
            let panel = backdrop.blend_over(base.with_opacity(0.90), 1.0);
            let raised = panel.blend_over(paint, 1.0);
            assert!(raised.r > panel.r && raised.g > panel.g && raised.b > panel.b);
        }
    }

    #[test]
    fn controls_preserve_border_and_focus_insets_and_popover_concentricity() {
        let interactive = [
            ComponentId::PrimaryButton,
            ComponentId::SecondaryButton,
            ComponentId::GhostButton,
            ComponentId::DangerButton,
            ComponentId::IconButton,
            ComponentId::CompactIconButton,
            ComponentId::PillButton,
            ComponentId::TextInput,
            ComponentId::SearchInput,
            ComponentId::ListRow,
            ComponentId::Tab,
            ComponentId::SidebarItem,
            ComponentId::Toggle,
            ComponentId::Slider,
        ];
        for preset in [
            LayoutPreset::Island,
            LayoutPreset::Zentui,
            LayoutPreset::Swiss,
            LayoutPreset::Ghost,
        ] {
            let tokens = DesignTokens::resolve(
                ThemeMode::Dark,
                preset,
                ThemeSeed::Default,
                false,
                &DesignOverrides::default(),
            );
            assert!(
                tokens.geometry.panel_radius.0 - tokens.geometry.card_radius.0
                    <= tokens.geometry.panel_inset.0
            );
            for focused in [false, true] {
                let min_inset = if focused {
                    FOCUS_GAP.0 + FOCUS_LINE.0 as f32
                } else {
                    2.0
                };
                for component in interactive {
                    let metrics = tokens.components.metrics(component);
                    let rect = Rect::new(
                        0.0,
                        0.0,
                        metrics.min_width.0.max(120.0),
                        metrics.height.0.max(24.0),
                    );
                    let control =
                        Control::new(rect, BackgroundRole::Panel).with_state(ControlState {
                            keyboard_focus: focused,
                            ..ControlState::default()
                        });
                    let layout = layout_control(&tokens, control, component);
                    assert!(layout.content.x >= layout.visual.x + min_inset);
                    assert!(layout.content.y >= layout.visual.y + min_inset);
                    assert!(
                        layout.content.x + layout.content.w
                            <= layout.visual.x + layout.visual.w - min_inset
                    );
                    assert!(
                        layout.content.y + layout.content.h
                            <= layout.visual.y + layout.visual.h - min_inset
                    );
                }
            }
            for input_id in [ComponentId::TextInput, ComponentId::SearchInput] {
                let metrics = tokens.components.metrics(input_id);
                assert!(metrics.pad_x.0 >= 12.0);
                assert!(metrics.pad_y.0 >= 4.0);
            }
            let narrow = layout_control(
                &tokens,
                Control::new(Rect::new(0.0, 0.0, 24.0, 22.0), BackgroundRole::Card),
                ComponentId::SecondaryButton,
            );
            assert!(narrow.content.w >= 12.0);
            assert!(narrow.content.x >= narrow.visual.x + 2.0);
            let mut row_cmds = Vec::new();
            let row_layout = draw_list_row(
                &mut row_cmds,
                &tokens,
                Control::new(Rect::new(0.0, 0.0, 200.0, 36.0), BackgroundRole::Popover).with_state(
                    ControlState {
                        selected: true,
                        ..ControlState::default()
                    },
                ),
                Content {
                    text: "Active",
                    icon: None,
                },
            );
            assert!(row_layout.content.x >= row_layout.visual.x + ACTIVE_PILL_CLEARANCE.0);
            let inner_radius = row_cmds
                .iter()
                .find_map(|cmd| match cmd {
                    PaintCmd::Design(DesignPaint::Frame { radii, .. }) => Some(radii.tl),
                    _ => None,
                })
                .expect("list row frame");
            for container in [ComponentId::ContextMenu, ComponentId::Popover] {
                let menu = tokens.components.metrics(container);
                let pad = menu.pad_x.0.min(menu.pad_y.0);
                assert!(menu.radius.0 - inner_radius <= pad);
            }
        }
    }
}
