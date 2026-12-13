use crate::{geometry::Rect, palette::ColorRole, HitRegion, Palette};
use kaze_render::core::styles::{
    ColorF, FillStyle, ImageStyle, Mat3, Radii, RectStyle, RingStyle, SpinnerStyle,
};
use kaze_render::core::{Rect as RenderRect, Texture};
use kaze_render::scene::graph::{GlyphPayload, PaintOp, TextPayload};
use kaze_render::text::exact::ExactTextEngine;
use kaze_theme::color::RgbaColor;

pub mod tokens {
    pub const ANIM_FAST_MS: f32 = 100.0;
    pub const ANIM_NORMAL_MS: f32 = 200.0;
    pub const RADIUS_SM: f32 = 3.0;
    pub const RADIUS_MD: f32 = 6.0;
    pub const RADIUS_LG: f32 = 9.0;
    pub const BORDER: f32 = 1.0;
    pub const EMPHASIZED_BORDER: f32 = 3.0;
    pub const FOCUS_RING: f32 = 2.0;
    pub const MARKER_WIDTH: f32 = 2.0;
    pub const DISABLED_ALPHA: f32 = 0.55;
    pub const DISABLED_OUTLINE_ALPHA: f32 = 0.5;
    pub const SPACE_XS: f32 = 4.0;
    pub const SPACE_SM: f32 = 8.0;
    pub const SPACE_MD: f32 = 12.0;
    pub const SPACE_LG: f32 = 16.0;
    pub const BASE_GLYPH: f32 = 16.0;
    pub const FONT_CAPTION: f32 = 13.0;
    pub const FONT_BODY: f32 = 14.0;
    pub const FONT_TITLE: f32 = 16.0;
    pub const HEIGHT_SM: f32 = 32.0;
    pub const HEIGHT: f32 = 38.0;
    pub const DRAG_THRESHOLD: f32 = 6.0;
    pub const MENU_MAX_WIDTH: f32 = 420.0;
}

#[derive(Clone, Copy, Debug)]
pub struct ControlPalette<'a>(pub &'a Palette);

impl ControlPalette<'_> {
    pub const fn convert(color: RgbaColor) -> ColorF {
        ColorF::rgba(color.r, color.g, color.b, color.a)
    }

    pub fn color(self, role: ColorRole) -> ColorF {
        Self::convert(self.0.color(role))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlTheme {
    pub button_borders: bool,
    pub card_borders: bool,
    pub input_borders: bool,
    pub popup_borders: bool,
    pub corner_radius_scale: f32,
    pub content_scale: f32,
    pub font_scale: f32,
}

impl Default for ControlTheme {
    fn default() -> Self {
        Self {
            button_borders: true,
            card_borders: true,
            input_borders: true,
            popup_borders: true,
            corner_radius_scale: 1.0,
            content_scale: 1.0,
            font_scale: 1.0,
        }
    }
}

impl ControlTheme {
    pub fn px(self, value: f32) -> f32 {
        value * positive_scale(self.content_scale)
    }

    pub fn font_px(self, value: f32) -> f32 {
        value * positive_scale(self.font_scale)
    }

    pub fn radius(self, value: f32) -> f32 {
        self.px(value) * self.corner_radius_scale.max(0.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlState {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub disabled: bool,
    pub active: bool,
    pub selected: bool,
}

pub struct ControlCanvas<'a> {
    pub ops: &'a mut Vec<PaintOp>,
    pub hits: &'a mut Vec<HitRegion>,
    pub palette: ControlPalette<'a>,
    pub theme: ControlTheme,
    pub text_engine: &'a mut ExactTextEngine,
    pub text_scale: f32,
    pub font_family: String,
    pub rtl: bool,
    hit_clip: Option<Rect>,
}

impl<'a> ControlCanvas<'a> {
    pub fn new(
        ops: &'a mut Vec<PaintOp>,
        hits: &'a mut Vec<HitRegion>,
        palette: &'a Palette,
        theme: ControlTheme,
        text_engine: &'a mut ExactTextEngine,
    ) -> Self {
        Self {
            ops,
            hits,
            palette: ControlPalette(palette),
            theme,
            text_engine,
            text_scale: 1.0,
            font_family: String::new(),
            rtl: false,
            hit_clip: None,
        }
    }

    pub fn color(&self, role: ColorRole) -> ColorF {
        self.palette.color(role)
    }

    pub fn hit(&mut self, id: &str, bounds: Rect, state: ControlState) {
        let bounds = self.hit_clip.map_or(bounds, |clip| intersect(clip, bounds));
        if !state.disabled && !id.is_empty() && valid(bounds) {
            self.hits.push(HitRegion {
                id: id.to_owned(),
                rect: bounds,
            });
        }
    }

    pub fn sdf_rect(&mut self, rect: Rect, style: RectStyle) {
        if valid(rect) {
            self.ops.push(PaintOp::Rect {
                rect: render_rect(rect),
                style,
                transform: Mat3::identity(),
            });
        }
    }

    pub fn rect(&mut self, rect: Rect, radius: f32, fill: ColorF) {
        self.frame(rect, Radii::uniform(radius), fill, None);
    }

    pub fn border(&mut self, rect: Rect, radius: f32, color: ColorF, width: f32) {
        self.frame(
            rect,
            Radii::uniform(radius),
            ColorF::transparent(),
            Some((color, width)),
        );
    }

    pub fn frame(&mut self, rect: Rect, radii: Radii, fill: ColorF, border: Option<(ColorF, f32)>) {
        let (border_color, border_width) = border.unwrap_or((ColorF::transparent(), 0.0));
        if fill.a <= 0.0 && (border_color.a <= 0.0 || border_width <= 0.0) {
            return;
        }
        self.sdf_rect(
            rect,
            RectStyle {
                fill: if fill.a > 0.0 {
                    FillStyle::Solid(fill)
                } else {
                    FillStyle::None
                },
                radii: radii.clamped_for(rect.width, rect.height),
                border_color,
                border_width: border_width.max(0.0),
                ..RectStyle::default()
            },
        );
    }

    pub fn clipped(&mut self, rect: Rect, radius: f32, draw: impl FnOnce(&mut Self)) {
        if !valid(rect) {
            return;
        }
        let previous = self.hit_clip;
        self.hit_clip = Some(previous.map_or(rect, |clip| intersect(clip, rect)));
        self.ops.push(PaintOp::PushClip {
            rect: render_rect(rect),
            radius: radius.max(0.0),
        });
        draw(self);
        self.ops.push(PaintOp::PopClip);
        self.hit_clip = previous;
    }

    pub fn opacity(&mut self, opacity: f32, draw: impl FnOnce(&mut Self)) {
        let opacity = unit(opacity);
        if opacity == 0.0 {
            return;
        }
        if opacity < 1.0 {
            self.ops.push(PaintOp::PushOpacity(opacity));
        }
        draw(self);
        if opacity < 1.0 {
            self.ops.push(PaintOp::PopOpacity);
        }
    }

    pub fn translated(&mut self, dx: f32, dy: f32, draw: impl FnOnce(&mut Self)) {
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let dy = if dy.is_finite() { dy } else { 0.0 };
        if dx.abs() <= 0.01 && dy.abs() <= 0.01 {
            draw(self);
            return;
        }
        let op_start = self.ops.len();
        let hit_start = self.hits.len();
        let prev_clip = self.hit_clip;
        self.hit_clip = prev_clip.map(|clip| Rect {
            x: clip.x - dx,
            y: clip.y - dy,
            width: clip.width,
            height: clip.height,
        });
        draw(self);
        self.hit_clip = prev_clip;
        kaze_render::scene::graph::translate_paint_ops(&mut self.ops[op_start..], dx, dy);
        for hit in &mut self.hits[hit_start..] {
            hit.rect.x += dx;
            hit.rect.y += dy;
        }
    }

    pub fn text(&mut self, rect: Rect, mut payload: TextPayload) {
        if payload.font_family.is_empty() && !self.font_family.is_empty() {
            payload.font_family.clone_from(&self.font_family);
        }
        if valid(rect) && !payload.text.is_empty() && payload.color.a > 0.0 {
            self.ops.push(PaintOp::Text {
                rect: render_rect(rect),
                payload,
                transform: Mat3::identity(),
            });
        }
    }

    pub fn glyph(&mut self, rect: Rect, name: &str, size: f32, color: ColorF) {
        self.rotated_glyph(rect, name, size, color, 0.0);
    }

    pub fn rotated_glyph(
        &mut self,
        rect: Rect,
        name: &str,
        size: f32,
        color: ColorF,
        radians: f32,
    ) {
        if valid(rect) && !name.is_empty() && size.is_finite() && size > 0.0 && color.a > 0.0 {
            let (x, y) = center(rect);
            let angle = if radians.is_finite() { radians } else { 0.0 };
            let transform = Mat3::rotate_about(x, y, angle);
            self.ops.push(PaintOp::Glyph {
                rect: render_rect(rect),
                payload: GlyphPayload {
                    name: name.to_owned(),
                    size,
                    color,
                },
                transform,
            });
        }
    }

    pub fn image(&mut self, rect: Rect, texture: &Texture, style: ImageStyle) {
        if valid(rect) {
            self.ops.push(PaintOp::Image {
                rect: render_rect(rect),
                texture: texture.clone(),
                style,
                transform: Mat3::identity(),
            });
        }
    }

    pub fn ring(&mut self, rect: Rect, style: RingStyle) {
        if valid(rect) && style.thickness.is_finite() && style.thickness > 0.0 {
            self.ops.push(PaintOp::Ring {
                rect: render_rect(rect),
                style,
                transform: Mat3::identity(),
            });
        }
    }

    pub fn spinner(&mut self, rect: Rect, style: SpinnerStyle, radians: f32) {
        if valid(rect) && style.thickness.is_finite() && style.thickness > 0.0 {
            let (x, y) = center(rect);
            let angle = if radians.is_finite() { radians } else { 0.0 };
            self.ops.push(PaintOp::Spinner {
                rect: render_rect(rect),
                style,
                transform: Mat3::rotate_about(x, y, angle),
            });
        }
    }
}

pub(crate) fn render_rect(rect: Rect) -> RenderRect {
    RenderRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

pub(crate) fn valid(rect: Rect) -> bool {
    rect.width > 0.0
        && rect.height > 0.0
        && [rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .all(f32::is_finite)
}

pub(crate) const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub(crate) fn center(bounds: Rect) -> (f32, f32) {
    (
        bounds.x + bounds.width * 0.5,
        bounds.y + bounds.height * 0.5,
    )
}

pub(crate) fn centered(bounds: Rect, width: f32, height: f32) -> Rect {
    let (x, y) = center(bounds);
    rect(x - width * 0.5, y - height * 0.5, width, height)
}

pub(crate) fn inset(bounds: Rect, x: f32, y: f32) -> Rect {
    rect(
        bounds.x + x,
        bounds.y + y,
        (bounds.width - 2.0 * x).max(0.0),
        (bounds.height - 2.0 * y).max(0.0),
    )
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    rect(
        x,
        y,
        (a.x + a.width).min(b.x + b.width) - x,
        (a.y + a.height).min(b.y + b.height) - y,
    )
}

pub(crate) fn unit(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

pub(crate) fn positive_scale(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.1)
    } else {
        1.0
    }
}

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - unit(t)).powi(3)
}

pub(crate) fn child_id(parent: &str, child: impl std::fmt::Display) -> String {
    format!("{parent}/{child}")
}
