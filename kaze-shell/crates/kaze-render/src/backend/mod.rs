pub mod analytic;
pub mod paint_scene;

use crate::codecs::rasterize_svg;
use crate::core::{Color, DamageRegion, Point, Rect};
use crate::scene::{FramePixmap, RenderCommand, Scene, SurfaceTransition};
use std::sync::{Arc, Mutex, OnceLock};
use thiserror::Error;
use tiny_skia::{BlendMode, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Transform};

static TEXT_ENGINE: OnceLock<Mutex<crate::text::TextEngine>> = OnceLock::new();

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("invalid render dimensions")]
    InvalidDimensions,
    #[error("SVG rendering failed")]
    Svg(#[from] crate::codecs::CodecError),
    #[error("PNG export failed: {0}")]
    Png(String),
    #[error("shared memory export failed")]
    Shm(#[from] crate::core::ShmError),
}

pub struct SoftwareRenderer {
    pub scale: f32,
}

impl SoftwareRenderer {
    pub fn new(scale: f32) -> Self {
        Self { scale }
    }
    pub fn render_frame(&self, scene: &Scene) -> Result<FramePixmap, RenderError> {
        Ok(Arc::new(self.render(scene, None)?))
    }
    pub fn render(
        &self,
        scene: &Scene,
        damage: Option<&DamageRegion>,
    ) -> Result<Pixmap, RenderError> {
        let width = ((scene.width as f32) * self.scale)
            .ceil()
            .clamp(1.0, 16384.0) as u32;
        let height = ((scene.height as f32) * self.scale)
            .ceil()
            .clamp(1.0, 16384.0) as u32;
        if let Some(transition) = &scene.transition {
            if !transition.is_identity() {
                if !self.scale.is_finite() || self.scale <= 0.0 {
                    return Err(RenderError::InvalidDimensions);
                }
                let cached = transition
                    .cached_frame
                    .as_ref()
                    .filter(|frame| frame.width() == width && frame.height() == height)
                    .cloned();
                let owned_source;
                let source = if let Some(frame) = cached.as_ref() {
                    frame.as_ref()
                } else {
                    owned_source = self.render_base(scene, damage)?;
                    &owned_source
                };
                return composite_transition(source, width, height, self.scale, transition);
            }
        }
        self.render_base(scene, damage)
    }
    fn render_base(
        &self,
        scene: &Scene,
        damage: Option<&DamageRegion>,
    ) -> Result<Pixmap, RenderError> {
        if let Some(paint_scene) = &scene.paint_scene {
            if !self.scale.is_finite() || self.scale <= 0.0 {
                return Err(RenderError::InvalidDimensions);
            }
            let mut scaled = paint_scene.clone();
            scaled.scale = self.scale;
            return paint_scene::render_paint_scene(&scaled);
        }
        let width = ((scene.width as f32) * self.scale)
            .ceil()
            .clamp(1.0, 16384.0) as u32;
        let height = ((scene.height as f32) * self.scale)
            .ceil()
            .clamp(1.0, 16384.0) as u32;
        if !self.scale.is_finite() || self.scale <= 0.0 || !scene_geometry_valid(scene) {
            return Err(RenderError::InvalidDimensions);
        }
        let mut pixmap = Pixmap::new(width, height).ok_or(RenderError::InvalidDimensions)?;
        if damage.is_some_and(DamageRegion::is_empty) {
            return Ok(pixmap);
        }
        let mut clips = vec![Rect::new(0.0, 0.0, width as f32, height as f32)];
        let mut transforms = vec![(0.0, 0.0, 1.0, 1.0)];
        let mut opacities = vec![1.0_f32];
        for command in &scene.commands {
            match command {
                RenderCommand::ClipPush(rect) => {
                    let current = *clips.last().unwrap_or(&Rect::default());
                    let next = scaled_rect(*rect, self.scale);
                    clips.push(current.intersect(next).unwrap_or_default());
                }
                RenderCommand::ClipPop => {
                    if clips.len() > 1 {
                        clips.pop();
                    }
                }
                RenderCommand::TransformPush { translate, scale } => {
                    let (x, y, sx, sy) = *transforms.last().unwrap_or(&(0.0, 0.0, 1.0, 1.0));
                    transforms.push((
                        x + translate.x * sx,
                        y + translate.y * sy,
                        sx * scale.x,
                        sy * scale.y,
                    ));
                }
                RenderCommand::TransformPop => {
                    if transforms.len() > 1 {
                        transforms.pop();
                    }
                }
                RenderCommand::OpacityPush(value) => {
                    opacities
                        .push(opacities.last().copied().unwrap_or(1.0) * value.clamp(0.0, 1.0));
                }
                RenderCommand::OpacityPop => {
                    if opacities.len() > 1 {
                        opacities.pop();
                    }
                }
                _ => {
                    let (tx, ty, sx, sy) = *transforms.last().unwrap_or(&(0.0, 0.0, 1.0, 1.0));
                    let opacity = opacities.last().copied().unwrap_or(1.0);
                    draw_command(
                        &mut pixmap,
                        command,
                        self.scale,
                        tx,
                        ty,
                        sx,
                        sy,
                        opacity,
                        clips.last().copied().unwrap_or_default(),
                        damage,
                    )?;
                }
            }
        }
        Ok(pixmap)
    }
    pub fn render_argb8888(
        &self,
        scene: &Scene,
        damage: Option<&DamageRegion>,
    ) -> Result<Vec<u8>, RenderError> {
        let pixmap = self.render(scene, damage)?;
        let mut result = Vec::with_capacity(pixmap.data().len());
        for pixel in pixmap.data().as_chunks::<4>().0 {
            result.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
        Ok(result)
    }
    pub fn save_png(
        &self,
        scene: &Scene,
        path: impl AsRef<std::path::Path>,
    ) -> Result<(), RenderError> {
        self.render(scene, None)?
            .save_png(path)
            .map_err(|error| RenderError::Png(error.to_string()))
    }
}

fn composite_transition(
    source: &Pixmap,
    width: u32,
    height: u32,
    scale: f32,
    transition: &SurfaceTransition,
) -> Result<Pixmap, RenderError> {
    let mut out = Pixmap::new(width, height).ok_or(RenderError::InvalidDimensions)?;
    if let Some(prev) = &transition.crossfade_from {
        let prev_alpha = transition.crossfade_alpha.clamp(0.0, 1.0);
        if prev_alpha > 0.001 && prev.width() == width && prev.height() == height {
            out.draw_pixmap(
                0,
                0,
                Pixmap::as_ref(prev),
                &PixmapPaint {
                    opacity: prev_alpha,
                    blend_mode: BlendMode::SourceOver,
                    quality: FilterQuality::Nearest,
                },
                Transform::identity(),
                None,
            );
        }
    }
    let opacity = transition.opacity.clamp(0.0, 1.0);
    if opacity > 0.001 {
        let sx = transition.scale_x.clamp(0.05, 4.0);
        let sy = transition.scale_y.clamp(0.05, 4.0);
        let px = transition.pivot_x * scale;
        let py = transition.pivot_y * scale;
        let tx = transition.translate_x * scale + px * (1.0 - sx);
        let ty = transition.translate_y * scale + py * (1.0 - sy);
        let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx, ty);
        out.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &PixmapPaint {
                opacity,
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Bilinear,
            },
            transform,
            None,
        );
    }
    Ok(out)
}

fn scene_geometry_valid(scene: &Scene) -> bool {
    scene.commands.iter().all(|command| {
        let valid_rect = |rect: Rect| {
            rect.x.is_finite()
                && rect.y.is_finite()
                && rect.width.is_finite()
                && rect.height.is_finite()
                && rect.width >= 0.0
                && rect.height >= 0.0
        };
        let valid_radius = |radius: crate::core::CornerRadius| {
            [
                radius.top_left,
                radius.top_right,
                radius.bottom_right,
                radius.bottom_left,
            ]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.0)
        };
        match command {
            RenderCommand::Rect { rect, .. }
            | RenderCommand::Glyph { rect, .. }
            | RenderCommand::Image { rect, .. }
            | RenderCommand::Svg { rect, .. }
            | RenderCommand::BlurRegion { rect, .. } => valid_rect(*rect),
            RenderCommand::LinearGradient { rect, angle, .. } => {
                valid_rect(*rect) && angle.is_finite()
            }
            RenderCommand::RoundedRect { rect, radius, .. }
            | RenderCommand::Border { rect, radius, .. } => {
                valid_rect(*rect) && valid_radius(*radius)
            }
            RenderCommand::Shadow {
                rect,
                radius,
                blur,
                offset,
                ..
            } => {
                valid_rect(*rect)
                    && valid_radius(*radius)
                    && blur.is_finite()
                    && *blur >= 0.0
                    && offset.x.is_finite()
                    && offset.y.is_finite()
            }
            RenderCommand::Text { position, size, .. } => {
                position.x.is_finite() && position.y.is_finite() && size.is_finite() && *size >= 0.0
            }
            RenderCommand::ClipPush(rect) => valid_rect(*rect),
            RenderCommand::TransformPush { translate, scale } => {
                translate.x.is_finite()
                    && translate.y.is_finite()
                    && scale.x.is_finite()
                    && scale.y.is_finite()
                    && scale.x >= 0.0
                    && scale.y >= 0.0
            }
            RenderCommand::OpacityPush(value) => value.is_finite(),
            _ => true,
        }
    })
}

fn scaled_rect(rect: Rect, scale: f32) -> Rect {
    Rect::new(
        rect.x * scale,
        rect.y * scale,
        rect.width * scale,
        rect.height * scale,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_command(
    pixmap: &mut Pixmap,
    command: &RenderCommand,
    scale: f32,
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    opacity: f32,
    clip: Rect,
    damage: Option<&DamageRegion>,
) -> Result<(), RenderError> {
    let geometry = match command {
        RenderCommand::Rect { rect, .. }
        | RenderCommand::RoundedRect { rect, .. }
        | RenderCommand::Border { rect, .. }
        | RenderCommand::Shadow { rect, .. }
        | RenderCommand::LinearGradient { rect, .. }
        | RenderCommand::Glyph { rect, .. }
        | RenderCommand::Image { rect, .. }
        | RenderCommand::Svg { rect, .. }
        | RenderCommand::BlurRegion { rect, .. } => *rect,
        RenderCommand::Text {
            position,
            text,
            size,
            ..
        } => Rect::new(
            position.x,
            position.y - size,
            text.chars().count() as f32 * size * 0.7,
            size * 1.3,
        ),
        _ => return Ok(()),
    };
    let mut bounds = Rect::new(
        (geometry.x * sx + tx) * scale,
        (geometry.y * sy + ty) * scale,
        geometry.width * sx * scale,
        geometry.height * sy * scale,
    );
    let clip = clip.intersect(bounds).unwrap_or_default();
    bounds = clip;
    if let Some(region) = damage {
        if !region.rects().iter().any(|rect| {
            let expansion = match command {
                RenderCommand::Shadow { blur, offset, .. } => {
                    blur * scale + offset.x.abs().max(offset.y.abs()) * scale
                }
                _ => 0.0,
            };
            let target = Rect::new(
                bounds.x - expansion,
                bounds.y - expansion,
                bounds.width + 2.0 * expansion,
                bounds.height + 2.0 * expansion,
            );
            scaled_rect(*rect, scale).intersect(target).is_some()
        }) {
            return Ok(());
        }
    }
    let canvas = Transform::from_translate(0.0, 0.0);
    let _ = canvas;
    match command {
        RenderCommand::Rect { color, .. } => {
            fill_rect(pixmap, bounds, apply_opacity(*color, opacity))
        }
        RenderCommand::RoundedRect { radius, color, .. } => fill_round(
            pixmap,
            bounds,
            *radius,
            scale * sx,
            apply_opacity(*color, opacity),
        ),
        RenderCommand::Border {
            radius,
            color,
            width,
            ..
        } => stroke_round(
            pixmap,
            bounds,
            *radius,
            scale * sx,
            *width * scale * sx,
            apply_opacity(*color, opacity),
        ),
        RenderCommand::Shadow {
            radius,
            color,
            blur,
            offset,
            ..
        } => {
            for pass in (1..=6).rev() {
                let spread = blur * scale * pass as f32 / 6.0;
                let expanded = Rect::new(
                    bounds.x + offset.x * scale - spread,
                    bounds.y + offset.y * scale - spread,
                    bounds.width + spread * 2.0,
                    bounds.height + spread * 2.0,
                );
                let base = apply_opacity(*color, opacity);
                let alpha =
                    ((1.0 - pass as f32 / 7.0).powi(2) * base.alpha() * 255.0 * 0.45).round() as u8;
                fill_round(
                    pixmap,
                    expanded,
                    *radius,
                    scale,
                    tiny_skia::Color::from_rgba8(color.r, color.g, color.b, alpha),
                );
            }
        }
        RenderCommand::LinearGradient {
            start, end, angle, ..
        } => gradient(pixmap, bounds, *start, *end, *angle, opacity),
        RenderCommand::Image { texture, .. } => {
            if let Some(image) = Pixmap::from_vec(
                texture.pixels.to_vec(),
                tiny_skia::IntSize::from_wh(texture.width, texture.height)
                    .ok_or(RenderError::InvalidDimensions)?,
            ) {
                pixmap.draw_pixmap(
                    0,
                    0,
                    image.as_ref(),
                    &PixmapPaint {
                        opacity,
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..PixmapPaint::default()
                    },
                    Transform::from_scale(
                        bounds.width / texture.width as f32,
                        bounds.height / texture.height as f32,
                    )
                    .post_translate(bounds.x, bounds.y),
                    None,
                );
            }
        }
        RenderCommand::Svg { svg, .. } => {
            let texture = rasterize_svg(svg, scale)?;
            if let Some(image) = Pixmap::from_vec(
                texture.pixels.to_vec(),
                tiny_skia::IntSize::from_wh(texture.width, texture.height)
                    .ok_or(RenderError::InvalidDimensions)?,
            ) {
                pixmap.draw_pixmap(
                    0,
                    0,
                    image.as_ref(),
                    &PixmapPaint {
                        opacity,
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..PixmapPaint::default()
                    },
                    Transform::from_scale(
                        bounds.width / texture.width as f32,
                        bounds.height / texture.height as f32,
                    )
                    .post_translate(bounds.x, bounds.y),
                    None,
                );
            }
        }
        RenderCommand::Text {
            position,
            text,
            color,
            size,
        } => draw_text_blocks(pixmap, *position, text, *color, *size * scale, opacity),
        RenderCommand::Glyph { rect, name, color } => {
            let engine = TEXT_ENGINE.get_or_init(|| Mutex::new(crate::text::TextEngine::new()));
            if let Ok(mut engine) = engine.lock() {
                engine.draw_glyph(
                    pixmap,
                    name,
                    Rect::new(
                        (rect.x * sx + tx) * scale,
                        (rect.y * sy + ty) * scale,
                        rect.width * sx * scale,
                        rect.height * sy * scale,
                    ),
                    color.with_opacity(opacity),
                );
            }
        }
        RenderCommand::BlurRegion { radius, .. } => blur_region(
            pixmap,
            bounds,
            (*radius as f32 * scale).round().clamp(1.0, 32.0) as usize,
            opacity,
        ),
        _ => {}
    }
    Ok(())
}

fn paint(color: tiny_skia::Color) -> Paint<'static> {
    let mut value = Paint::default();
    value.set_color(color);
    value.anti_alias = true;
    value
}

fn apply_opacity(color: Color, opacity: f32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(
        color.r,
        color.g,
        color.b,
        (f32::from(color.a) * opacity).round() as u8,
    )
}
fn blur_region(pixmap: &mut Pixmap, rect: Rect, radius: usize, opacity: f32) {
    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let left = (rect.x.floor() as i32).clamp(0, width as i32) as usize;
    let top = (rect.y.floor() as i32).clamp(0, height as i32) as usize;
    let right = (rect.right().ceil() as i32).clamp(0, width as i32) as usize;
    let bottom = (rect.bottom().ceil() as i32).clamp(0, height as i32) as usize;
    if left >= right || top >= bottom {
        return;
    }
    let source = pixmap.data().to_vec();
    let mut horizontal = source.clone();
    for y in top..bottom {
        for x in left..right {
            let start = x.saturating_sub(radius).max(left);
            let end = x.saturating_add(radius).min(right.saturating_sub(1));
            let count = end - start + 1;
            for channel in 0..4 {
                let sum: usize = (start..=end)
                    .map(|sample| usize::from(source[(y * width + sample) * 4 + channel]))
                    .sum();
                horizontal[(y * width + x) * 4 + channel] = (sum / count) as u8;
            }
        }
    }
    let target = pixmap.data_mut();
    for y in top..bottom {
        for x in left..right {
            let start = y.saturating_sub(radius).max(top);
            let end = y.saturating_add(radius).min(bottom.saturating_sub(1));
            let count = end - start + 1;
            for channel in 0..4 {
                let sum: usize = (start..=end)
                    .map(|sample| usize::from(horizontal[(sample * width + x) * 4 + channel]))
                    .sum();
                let blurred = (sum / count) as f32;
                let index = (y * width + x) * 4 + channel;
                target[index] =
                    (f32::from(source[index]) * (1.0 - opacity) + blurred * opacity).round() as u8;
            }
        }
    }
}

fn fill_rect(pixmap: &mut Pixmap, rect: Rect, color: tiny_skia::Color) {
    let Some(rect) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) else {
        return;
    };
    let mut path = PathBuilder::new();
    path.push_rect(rect);
    if let Some(path) = path.finish() {
        pixmap.fill_path(
            &path,
            &paint(color),
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}
fn fill_round(
    pixmap: &mut Pixmap,
    rect: Rect,
    radius: crate::core::CornerRadius,
    scale: f32,
    color: tiny_skia::Color,
) {
    let Some(r) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) else {
        return;
    };
    if let Some(path) = rounded_path(r, radius, scale) {
        pixmap.fill_path(
            &path,
            &paint(color),
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}
fn stroke_round(
    pixmap: &mut Pixmap,
    rect: Rect,
    radius: crate::core::CornerRadius,
    scale: f32,
    width: f32,
    color: tiny_skia::Color,
) {
    let rect = snap_rect(rect);
    let Some(r) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) else {
        return;
    };
    let Some(outer) = rounded_path(r, radius, scale) else {
        return;
    };
    let inset = width.max(0.0);
    let inner_rect = Rect::new(
        rect.x + inset,
        rect.y + inset,
        (rect.width - inset * 2.0).max(0.0),
        (rect.height - inset * 2.0).max(0.0),
    );
    let mut ring = PathBuilder::new();
    ring.push_path(&outer);
    if let Some(inner_r) = tiny_skia::Rect::from_xywh(
        inner_rect.x,
        inner_rect.y,
        inner_rect.width,
        inner_rect.height,
    ) {
        let inner_radius = crate::core::CornerRadius {
            top_left: (radius.top_left * scale - inset).max(0.0) / scale.max(f32::MIN_POSITIVE),
            top_right: (radius.top_right * scale - inset).max(0.0) / scale.max(f32::MIN_POSITIVE),
            bottom_right: (radius.bottom_right * scale - inset).max(0.0)
                / scale.max(f32::MIN_POSITIVE),
            bottom_left: (radius.bottom_left * scale - inset).max(0.0)
                / scale.max(f32::MIN_POSITIVE),
        };
        if let Some(inner) = rounded_path(inner_r, inner_radius, scale) {
            ring.push_path(&inner);
        }
    }
    if let Some(path) = ring.finish() {
        pixmap.fill_path(
            &path,
            &paint(color),
            tiny_skia::FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
    }
    if radius.top_left * scale >= 6.0 && width <= 1.5 && rect.height >= 20.0 {
        let left = rect.x + (radius.top_left * scale).max(width);
        let right = rect.right() - (radius.top_right * scale).max(width);
        let y = rect.y + width.max(0.0);
        if let Some(shader) = tiny_skia::LinearGradient::new(
            tiny_skia::Point::from_xy(left, y),
            tiny_skia::Point::from_xy(right, y),
            vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(255, 255, 255, 0)),
                tiny_skia::GradientStop::new(0.15, tiny_skia::Color::from_rgba8(255, 255, 255, 13)),
                tiny_skia::GradientStop::new(0.85, tiny_skia::Color::from_rgba8(255, 255, 255, 13)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(255, 255, 255, 0)),
            ],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        ) {
            if let Some(strip) = tiny_skia::Rect::from_xywh(left, y, right - left, 1.0) {
                let sheen = Paint {
                    shader,
                    anti_alias: true,
                    ..Paint::default()
                };
                pixmap.fill_rect(strip, &sheen, Transform::identity(), None);
            }
        }
    }
}
fn snap_rect(rect: Rect) -> Rect {
    let x = rect.x.round();
    let y = rect.y.round();
    Rect::new(
        x,
        y,
        (rect.x + rect.width).round() - x,
        (rect.y + rect.height).round() - y,
    )
}

fn snap_skia_rect(rect: tiny_skia::Rect) -> tiny_skia::Rect {
    let snapped = snap_rect(Rect::new(
        rect.left(),
        rect.top(),
        rect.width(),
        rect.height(),
    ));
    tiny_skia::Rect::from_xywh(snapped.x, snapped.y, snapped.width, snapped.height).unwrap_or(rect)
}

fn rounded_path(
    rect: tiny_skia::Rect,
    radius: crate::core::CornerRadius,
    scale: f32,
) -> Option<tiny_skia::Path> {
    let rect = snap_skia_rect(rect);
    let limit = rect.width().min(rect.height()) * 0.5;
    let tl = (radius.top_left * scale).clamp(0.0, limit);
    let tr = (radius.top_right * scale).clamp(0.0, limit);
    let br = (radius.bottom_right * scale).clamp(0.0, limit);
    let bl = (radius.bottom_left * scale).clamp(0.0, limit);
    const KAPPA: f32 = 0.552_284_8;
    let mut p = PathBuilder::new();
    p.move_to(rect.left() + tl, rect.top());
    p.line_to(rect.right() - tr, rect.top());
    p.cubic_to(
        rect.right() - tr + tr * KAPPA,
        rect.top(),
        rect.right(),
        rect.top() + tr - tr * KAPPA,
        rect.right(),
        rect.top() + tr,
    );
    p.line_to(rect.right(), rect.bottom() - br);
    p.cubic_to(
        rect.right(),
        rect.bottom() - br + br * KAPPA,
        rect.right() - br + br * KAPPA,
        rect.bottom(),
        rect.right() - br,
        rect.bottom(),
    );
    p.line_to(rect.left() + bl, rect.bottom());
    p.cubic_to(
        rect.left() + bl - bl * KAPPA,
        rect.bottom(),
        rect.left(),
        rect.bottom() - bl + bl * KAPPA,
        rect.left(),
        rect.bottom() - bl,
    );
    p.line_to(rect.left(), rect.top() + tl);
    p.cubic_to(
        rect.left(),
        rect.top() + tl - tl * KAPPA,
        rect.left() + tl - tl * KAPPA,
        rect.top(),
        rect.left() + tl,
        rect.top(),
    );
    p.close();
    p.finish()
}
fn gradient(pixmap: &mut Pixmap, rect: Rect, start: Color, end: Color, angle: f32, opacity: f32) {
    let direction = tiny_skia::Point::from_xy(angle.cos(), angle.sin());
    let center = tiny_skia::Point::from_xy(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    let length = angle.cos().abs() * rect.width * 0.5 + angle.sin().abs() * rect.height * 0.5;
    let from = tiny_skia::Point::from_xy(
        center.x - direction.x * length,
        center.y - direction.y * length,
    );
    let to = tiny_skia::Point::from_xy(
        center.x + direction.x * length,
        center.y + direction.y * length,
    );
    let stops = vec![
        tiny_skia::GradientStop::new(0.0, apply_opacity(start, opacity)),
        tiny_skia::GradientStop::new(1.0, apply_opacity(end, opacity)),
    ];
    if let Some(shader) = tiny_skia::LinearGradient::new(
        from,
        to,
        stops,
        tiny_skia::SpreadMode::Pad,
        Transform::identity(),
    ) {
        if let Some(r) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) {
            let mut builder = PathBuilder::new();
            builder.push_rect(r);
            if let Some(path) = builder.finish() {
                pixmap.fill_path(
                    &path,
                    &Paint {
                        shader,
                        ..Paint::default()
                    },
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}
fn draw_text_blocks(
    pixmap: &mut Pixmap,
    position: Point,
    text: &str,
    color: Color,
    size: f32,
    opacity: f32,
) {
    let engine = TEXT_ENGINE.get_or_init(|| Mutex::new(crate::text::TextEngine::new()));
    let Ok(mut engine) = engine.lock() else {
        return;
    };
    engine.draw(
        pixmap,
        text,
        size,
        pixmap.width() as f32,
        (position.x as i32, position.y as i32),
        color.with_opacity(opacity),
    );
}
