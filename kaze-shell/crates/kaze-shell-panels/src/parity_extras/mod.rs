#![deny(clippy::unwrap_used)]

mod clipboard;
mod osd_toast_cal_switcher;
mod wallpaper;

pub use clipboard::{render_clipboard_parity, ClipboardEntry, ClipboardState};
pub use osd_toast_cal_switcher::{
    render_calendar_parity, render_osd_parity, render_switcher_parity, render_toast_parity,
    CalendarEvent, CalendarState, LockKey, OsdKind, OsdState, PrivacyDevice, SwitcherItem,
    SwitcherMode, SwitcherState, ToastAction, ToastState, ToastUrgency,
};
pub use wallpaper::{render_wallpaper_parity, WallpaperState, WallpaperTile};

use kaze_render::core::styles::{ColorF, Radii, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintScene, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, ControlTheme, Label, TextInput,
    TextInputStyle,
};
use kaze_ui::kit_layout::{
    ColorSpec, OverlayScrollbar, PopupChrome, RuntimeStyle, ScrollState, Style,
};
use kaze_ui::{Axis, ColorRole, HitRegion, Palette, Point, Rect, Size};

pub type ParitySurface = (Scene, Vec<HitRegion>);

#[derive(Clone, Debug)]
pub struct ExtraStyle {
    pub runtime: RuntimeStyle,
    pub font_family: String,
    pub ui_scale: f32,
    pub buffer_scale: f32,
    pub panel_opacity: f32,
    pub card_opacity: f32,
    pub shadow: ShadowStyle,
}

impl Default for ExtraStyle {
    fn default() -> Self {
        Self {
            runtime: RuntimeStyle::default(),
            font_family: String::new(),
            ui_scale: 1.0,
            buffer_scale: 1.0,
            panel_opacity: 1.0,
            card_opacity: 1.0,
            shadow: ShadowStyle::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Interaction<'a> {
    pub hovered: Option<&'a str>,
    pub pressed: Option<&'a str>,
    pub focused: Option<&'a str>,
}

impl Interaction<'_> {
    fn control(self, id: &str) -> ControlState {
        ControlState {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused == Some(id),
            ..ControlState::default()
        }
    }
}

#[derive(Clone, Copy)]
struct Draw<'a> {
    style: &'a ExtraStyle,
    input: Interaction<'a>,
}

impl Draw<'_> {
    fn px(self, value: f32) -> f32 {
        value * positive(self.style.ui_scale)
    }

    fn label<'a>(
        self,
        canvas: &ControlCanvas<'_>,
        text: &'a str,
        font: f32,
        weight: u16,
        role: ColorRole,
    ) -> Label<'a>
    where
        Self: 'a,
    {
        Label {
            family: &self.style.font_family,
            size: self.px(font),
            weight,
            color: Some(canvas.color(role)),
            ellipsis: true,
            ..Label::new(text)
        }
    }

    fn button(self, canvas: &mut ControlCanvas<'_>, mut button: Button<'_>, bounds: Rect) {
        button.state = self.input.control(button.id);
        let start = canvas.ops.len();
        button.draw(canvas, bounds);
        for op in &mut canvas.ops[start..] {
            if let kaze_render::PaintOp::Text { payload, .. } = op {
                payload.font_family.clone_from(&self.style.font_family);
            }
        }
    }

    fn icon(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        glyph: &str,
        bounds: Rect,
        variant: ButtonVariant,
        size: f32,
    ) {
        self.button(
            canvas,
            Button {
                leading: Some(glyph),
                glyph_size: Some(self.px(size)),
                padding_x: Some(self.px(Style::SPACE_XS)),
                ..Button::new(id, "", variant)
            },
            bounds,
        );
    }

    fn search(
        self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        query: &str,
        placeholder: &str,
        autofocus: bool,
        clear_button: bool,
    ) {
        let mut input = TextInput::new(query);
        input.placeholder = placeholder.to_owned();
        let mut state = self.input.control("filter");
        state.focused |= autofocus && self.input.focused.is_none();
        input.draw(
            canvas,
            "filter",
            bounds,
            TextInputStyle {
                font_family: &self.style.font_family,
                clear_button,
                clear_hovered: self.input.hovered == Some("filter/clear"),
                surface_opacity: self.style.card_opacity,
                ..TextInputStyle::default()
            },
            state,
            1200,
        );
    }

    fn scroll(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        extent: f32,
        offset: f32,
        draw: impl FnOnce(&mut ControlCanvas<'_>, f32),
    ) {
        let mut scroll = ScrollState::default();
        scroll.set_extents(bounds.height, extent);
        scroll.set_offset(offset);
        canvas.clipped(bounds, 0.0, |canvas| {
            draw(canvas, scroll.offset());
            let mut bar = OverlayScrollbar::default();
            bar.set_hovered(self.input.hovered == Some(id), true);
            let x = if canvas.rtl {
                bounds.x
            } else {
                right(bounds) - self.px(Style::SCROLLBAR_WIDTH)
            };
            if let Some(bar) = bar.geometry(
                &scroll,
                Axis::Vertical,
                Point { x, y: bounds.y },
                canvas.rtl,
                self.px(1.0),
            ) {
                canvas.rect(
                    bar.track,
                    bar.radius,
                    ColorSpec::SCROLLBAR_TRACK.resolve(canvas.palette.0),
                );
                canvas.rect(
                    bar.thumb,
                    bar.radius,
                    ColorSpec::SCROLLBAR_THUMB.resolve(canvas.palette.0),
                );
                canvas.hit(id, bar.thumb_hit, self.input.control(id));
            }
        });
    }
}

fn render_surface(
    palette: &Palette,
    style: &ExtraStyle,
    size: Size,
    draw: impl FnOnce(&mut ControlCanvas<'_>),
) -> ParitySurface {
    let mut ops = Vec::new();
    let mut hits = Vec::new();
    let scale = positive(style.buffer_scale);
    let theme = ControlTheme {
        preset: style.runtime.preset,
        button_borders: style.runtime.button_borders,
        card_borders: style.runtime.card_borders,
        input_borders: style.runtime.input_borders,
        popup_borders: style.runtime.popup_borders,
        corner_radius_scale: style.runtime.corner_radius_scale(),
        content_scale: positive(style.ui_scale),
    };
    with_exact_text(|engine| {
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, engine);
        canvas.text_scale = scale;
        canvas.rtl = style.runtime.rtl;
        draw(&mut canvas);
    });
    (
        Scene::from_paint_scene(PaintScene {
            width: size.width.ceil() as u32,
            height: size.height.ceil() as u32,
            scale,
            ops,
        }),
        hits,
    )
}

struct PopupFrame {
    radius: f32,
    opacity: f32,
    border: Option<(ColorRole, f32)>,
}

fn render_popup(
    palette: &Palette,
    style: &ExtraStyle,
    width: f32,
    height: f32,
    frame: PopupFrame,
    draw: impl FnOnce(&mut ControlCanvas<'_>, Rect),
) -> ParitySurface {
    let popup = PopupChrome::new(Size { width, height }, style.shadow, true, &style.runtime);
    let (w, h) = popup.surface_size();
    let bounds = popup.content_rect();
    render_surface(
        palette,
        style,
        Size {
            width: w as f32,
            height: h as f32,
        },
        |canvas| {
            let radius = canvas
                .theme
                .radius(frame.radius)
                .min(bounds.height.min(bounds.width) * 0.5);
            let fill = canvas
                .color(ColorRole::Surface)
                .multiply_alpha(frame.opacity);
            canvas.kds_surface_frame(bounds, radius, fill, frame.border.is_some());
            canvas.clipped(bounds, radius, |canvas| draw(canvas, bounds));
        },
    )
}

fn panel_frame(style: &ExtraStyle) -> PopupFrame {
    PopupFrame {
        opacity: style.panel_opacity,
        radius: Style::RADIUS_XL,
        border: style.runtime.popup_borders.then_some((
            ColorRole::OutlineVariant,
            Style::BORDER_WIDTH * positive(style.ui_scale),
        )),
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
    }
}

fn inset(bounds: Rect, x: f32, y: f32) -> Rect {
    rect(
        bounds.x + x,
        bounds.y + y,
        bounds.width - 2.0 * x,
        bounds.height - 2.0 * y,
    )
}

fn center(bounds: Rect, width: f32, height: f32) -> Rect {
    inset(
        bounds,
        (bounds.width - width) * 0.5,
        (bounds.height - height) * 0.5,
    )
}

fn centered(label: Label<'_>) -> Label<'_> {
    Label {
        align: TextAlign::Center,
        ..label
    }
}

fn right(bounds: Rect) -> f32 {
    bounds.x + bounds.width
}
fn bottom(bounds: Rect) -> f32 {
    bounds.y + bounds.height
}
fn positive(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}
fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn color_frame(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    radius: f32,
    role: ColorRole,
    opacity: f32,
    border: Option<(ColorF, f32)>,
) {
    canvas.frame(
        bounds,
        Radii::uniform(canvas.theme.radius(radius)),
        canvas.color(role).multiply_alpha(opacity),
        border,
    );
}

#[cfg(test)]
mod tests;
