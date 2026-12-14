use std::sync::{Mutex, OnceLock};

use tiny_skia::{IntSize, Pixmap};

use crate::backend::analytic::{
    draw_glyph_mask, draw_glyph_mask_transformed, draw_image_exact, draw_rect_sdf, draw_rgba_blit,
    draw_ring_sdf, draw_spinner_sdf, gaussian_blur_rgba,
};
use crate::backend::RenderError;
use crate::core::styles::{
    ColorF, FillStyle, Gradient4, GradientStop, ImageFitMode, ImageStyle, Mat3, Radii, RectStyle,
};
use crate::core::{Color, CornerRadius, Rect};
use crate::scene::graph::{
    GlyphPayload, PaintOp, PaintScene, TextAlign, TextBaselineMode, TextPayload, TextWrap,
};
use crate::scene::{RenderCommand, Scene};
use crate::text::exact::{ExactTextEngine, TextSpec};

static EXACT_TEXT: OnceLock<Mutex<ExactTextEngine>> = OnceLock::new();

pub fn with_exact_text<T>(f: impl FnOnce(&mut ExactTextEngine) -> T) -> T {
    let lock = EXACT_TEXT.get_or_init(|| Mutex::new(ExactTextEngine::new()));
    let mut guard = match lock.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    f(&mut guard)
}

pub fn trim_exact_text_caches() {
    if let Some(lock) = EXACT_TEXT.get() {
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.trim_idle();
    }
}

fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn rect_finite(rect: Rect) -> bool {
    rect.x.is_finite() && rect.y.is_finite() && rect.width.is_finite() && rect.height.is_finite()
}

fn scale_clip_to_buffer(clip: Rect, scale: f32, width: u32, height: u32) -> Rect {
    if !rect_finite(clip) || clip.is_empty() || !scale.is_finite() || scale <= 0.0 {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    }
    let sample_edge = |edge: f32, limit: u32| (edge * scale - 0.5).ceil().clamp(0.0, limit as f32);
    let x0 = sample_edge(clip.x, width);
    let y0 = sample_edge(clip.y, height);
    let x1 = sample_edge(clip.right(), width);
    let y1 = sample_edge(clip.bottom(), height);
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    if !rect_finite(a) || !rect_finite(b) || a.is_empty() || b.is_empty() {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    }
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

struct RoundedClipCorner {
    x0: u32,
    y0: u32,
    rw: u32,
    rh: u32,
    saved: Vec<u8>,
}

struct RoundedClipLayer {
    rect: Rect,
    radius: f32,
    corners: [RoundedClipCorner; 4],
}

fn save_rounded_clip_layer(
    buf: &[u8],
    width: u32,
    height: u32,
    scale: f32,
    clip_rect: Rect,
    radius: f32,
    scissor: Rect,
) -> Option<RoundedClipLayer> {
    if !radius.is_finite()
        || radius <= 0.0
        || scissor.is_empty()
        || clip_rect.is_empty()
        || !clip_rect.x.is_finite()
        || !clip_rect.y.is_finite()
        || !clip_rect.width.is_finite()
        || !clip_rect.height.is_finite()
        || !scissor.x.is_finite()
        || !scissor.y.is_finite()
        || !scissor.width.is_finite()
        || !scissor.height.is_finite()
    {
        return None;
    }
    let max_r = (clip_rect.width.min(clip_rect.height) * 0.5).max(0.0);
    let r = radius.clamp(0.0, max_r);
    if r <= 0.0 {
        return None;
    }
    let sx0 = (scissor.x * scale).floor().clamp(0.0, width as f32) as u32;
    let sy0 = (scissor.y * scale).floor().clamp(0.0, height as f32) as u32;
    let sx1 = (scissor.right() * scale).ceil().clamp(0.0, width as f32) as u32;
    let sy1 = (scissor.bottom() * scale).ceil().clamp(0.0, height as f32) as u32;
    if sx1 <= sx0 || sy1 <= sy0 {
        return None;
    }
    let mid_x = ((clip_rect.x + clip_rect.width * 0.5) * scale)
        .round()
        .clamp(sx0 as f32, sx1 as f32) as u32;
    let mid_y = ((clip_rect.y + clip_rect.height * 0.5) * scale)
        .round()
        .clamp(sy0 as f32, sy1 as f32) as u32;
    let left_end = (((clip_rect.x + r) * scale).ceil().max(0.0) as u32)
        .saturating_add(2)
        .clamp(sx0, mid_x);
    let right_start = (((clip_rect.right() - r) * scale).floor().max(0.0) as u32)
        .saturating_sub(2)
        .clamp(mid_x, sx1);
    let top_end = (((clip_rect.y + r) * scale).ceil().max(0.0) as u32)
        .saturating_add(2)
        .clamp(sy0, mid_y);
    let bottom_start = (((clip_rect.bottom() - r) * scale).floor().max(0.0) as u32)
        .saturating_sub(2)
        .clamp(mid_y, sy1);
    let boxes = [
        (sx0, sy0, left_end, top_end),
        (right_start, sy0, sx1, top_end),
        (sx0, bottom_start, left_end, sy1),
        (right_start, bottom_start, sx1, sy1),
    ];
    let corners = boxes.map(|(x0, y0, x1, y1)| {
        let rw = x1.saturating_sub(x0);
        let rh = y1.saturating_sub(y0);
        let mut saved = vec![0u8; (rw as usize) * (rh as usize) * 4];
        if rw > 0 && rh > 0 {
            let row_bytes = rw as usize * 4;
            for row in 0..rh {
                let src = (((y0 + row) as usize) * (width as usize) + x0 as usize) * 4;
                let dst = row as usize * row_bytes;
                saved[dst..dst + row_bytes].copy_from_slice(&buf[src..src + row_bytes]);
            }
        }
        RoundedClipCorner {
            x0,
            y0,
            rw,
            rh,
            saved,
        }
    });
    Some(RoundedClipLayer {
        rect: clip_rect,
        radius: r,
        corners,
    })
}

fn apply_rounded_clip_layer(buf: &mut [u8], width: u32, scale: f32, layer: &RoundedClipLayer) {
    let r = layer.radius;
    let rw = layer.rect.width;
    let rh = layer.rect.height;
    for (idx, corner) in layer.corners.iter().enumerate() {
        if corner.rw == 0 || corner.rh == 0 {
            continue;
        }
        for row in 0..corner.rh {
            let py = corner.y0 + row;
            let ly = (py as f32 + 0.5) / scale - layer.rect.y;
            for col in 0..corner.rw {
                let px = corner.x0 + col;
                let lx = (px as f32 + 0.5) / scale - layer.rect.x;
                let d = match idx {
                    0 if lx < r && ly < r => (r - lx).hypot(r - ly) - r,
                    1 if lx > rw - r && ly < r => (lx - (rw - r)).hypot(r - ly) - r,
                    2 if lx < r && ly > rh - r => (r - lx).hypot(ly - (rh - r)) - r,
                    3 if lx > rw - r && ly > rh - r => (lx - (rw - r)).hypot(ly - (rh - r)) - r,
                    _ => continue,
                };
                let cov = (0.5 - d * scale).clamp(0.0, 1.0);
                if cov >= 1.0 {
                    continue;
                }
                let dst = (py as usize * width as usize + px as usize) * 4;
                let src = (row as usize * corner.rw as usize + col as usize) * 4;
                if cov <= 0.0 {
                    buf[dst..dst + 4].copy_from_slice(&corner.saved[src..src + 4]);
                } else {
                    let inv = 1.0 - cov;
                    for c in 0..4 {
                        let s = f32::from(corner.saved[src + c]);
                        let cur = f32::from(buf[dst + c]);
                        buf[dst + c] = (s * inv + cur * cov).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

fn color_to_f(c: Color) -> ColorF {
    ColorF::rgba(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0,
    )
}

fn radii_from_corner(r: CornerRadius, sx: f32) -> Radii {
    Radii {
        tl: (r.top_left * sx).max(0.0),
        tr: (r.top_right * sx).max(0.0),
        br: (r.bottom_right * sx).max(0.0),
        bl: (r.bottom_left * sx).max(0.0),
    }
}

pub fn scene_commands_to_paint_scene(scene: &Scene, scale: f32) -> Option<PaintScene> {
    convert_scene_commands(scene, scale, false).ok()
}

pub(crate) fn try_scene_commands_to_paint_scene(
    scene: &Scene,
    scale: f32,
) -> Result<PaintScene, RenderError> {
    convert_scene_commands(scene, scale, true)
}

fn convert_scene_commands(
    scene: &Scene,
    scale: f32,
    strict_svg: bool,
) -> Result<PaintScene, RenderError> {
    if scene.width == 0 || scene.height == 0 || !scale.is_finite() || scale <= 0.0 {
        return Err(RenderError::InvalidDimensions);
    }
    let valid_rect = |r: Rect| {
        r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.height.is_finite()
            && r.width >= 0.0
            && r.height >= 0.0
    };
    let valid_radius = |r: CornerRadius| {
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
            .into_iter()
            .all(|v| v.is_finite() && v >= 0.0)
    };
    let mut ops = Vec::with_capacity(scene.commands.len());
    let mut transforms = vec![(0.0_f32, 0.0_f32, 1.0_f32, 1.0_f32)];
    for command in &scene.commands {
        let (tx, ty, sx, sy) = *transforms.last().unwrap_or(&(0.0, 0.0, 1.0, 1.0));
        let xform = |r: Rect| Rect::new(r.x * sx + tx, r.y * sy + ty, r.width * sx, r.height * sy);
        match command {
            RenderCommand::ClipPush(rect) => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::PushClip {
                    rect: *rect,
                    radius: 0.0,
                });
            }
            RenderCommand::ClipPop => ops.push(PaintOp::PopClip),
            RenderCommand::TransformPush {
                translate,
                scale: sc,
            } => {
                if !translate.x.is_finite()
                    || !translate.y.is_finite()
                    || !sc.x.is_finite()
                    || !sc.y.is_finite()
                    || sc.x < 0.0
                    || sc.y < 0.0
                {
                    return Err(RenderError::InvalidDimensions);
                }
                let next_tx = tx + translate.x * sx;
                let next_ty = ty + translate.y * sy;
                let next_sx = sx * sc.x;
                let next_sy = sy * sc.y;
                if !next_tx.is_finite()
                    || !next_ty.is_finite()
                    || !next_sx.is_finite()
                    || !next_sy.is_finite()
                {
                    return Err(RenderError::InvalidDimensions);
                }
                transforms.push((next_tx, next_ty, next_sx, next_sy));
            }
            RenderCommand::TransformPop => {
                if transforms.len() > 1 {
                    transforms.pop();
                }
            }
            RenderCommand::OpacityPush(value) => {
                if !value.is_finite() {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::PushOpacity(value.clamp(0.0, 1.0)));
            }
            RenderCommand::OpacityPop => ops.push(PaintOp::PopOpacity),
            RenderCommand::Rect { rect, color } => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::Rect {
                    rect: xform(*rect),
                    style: RectStyle {
                        fill: FillStyle::Solid(color_to_f(*color)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::RoundedRect {
                rect,
                radius,
                color,
            } => {
                if !valid_rect(*rect) || !valid_radius(*radius) {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::Rect {
                    rect: xform(*rect),
                    style: RectStyle {
                        fill: FillStyle::Solid(color_to_f(*color)),
                        radii: radii_from_corner(*radius, sx),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::Border {
                rect,
                radius,
                color,
                width,
            } => {
                if !valid_rect(*rect)
                    || !valid_radius(*radius)
                    || !width.is_finite()
                    || *width < 0.0
                {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::Rect {
                    rect: xform(*rect),
                    style: RectStyle {
                        fill: FillStyle::None,
                        border_color: color_to_f(*color),
                        border_width: (*width * sx).max(0.0),
                        radii: radii_from_corner(*radius, sx),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::Shadow {
                rect,
                radius,
                color,
                blur,
                offset,
            } => {
                if !valid_rect(*rect)
                    || !valid_radius(*radius)
                    || !blur.is_finite()
                    || *blur < 0.0
                    || !offset.x.is_finite()
                    || !offset.y.is_finite()
                {
                    return Err(RenderError::InvalidDimensions);
                }
                let base = xform(*rect);
                let base_color = color_to_f(*color);
                let radii = radii_from_corner(*radius, sx);
                for pass in (1..=6).rev() {
                    let spread = *blur * pass as f32 / 6.0;
                    let expanded = Rect::new(
                        base.x + offset.x * sx - spread,
                        base.y + offset.y * sy - spread,
                        base.width + spread * 2.0,
                        base.height + spread * 2.0,
                    );
                    let alpha =
                        ((1.0 - pass as f32 / 7.0).powi(2) * base_color.a * 0.45).clamp(0.0, 1.0);
                    ops.push(PaintOp::Rect {
                        rect: expanded,
                        style: RectStyle {
                            fill: FillStyle::Solid(ColorF::rgba(
                                base_color.r,
                                base_color.g,
                                base_color.b,
                                alpha,
                            )),
                            radii,
                            ..RectStyle::default()
                        },
                        transform: Mat3::identity(),
                    });
                }
            }
            RenderCommand::LinearGradient {
                rect,
                start,
                end,
                angle,
            } => {
                if !valid_rect(*rect) || !angle.is_finite() {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::Rect {
                    rect: xform(*rect),
                    style: RectStyle {
                        fill: FillStyle::LinearGradient(Gradient4 {
                            stops: [
                                GradientStop {
                                    position: 0.0,
                                    color: color_to_f(*start),
                                },
                                GradientStop {
                                    position: 1.0,
                                    color: color_to_f(*end),
                                },
                                GradientStop::default(),
                                GradientStop::default(),
                            ],
                            count: 2,
                            angle_rad: *angle,
                        }),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::Image { rect, texture } => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::Image {
                    rect: xform(*rect),
                    texture: texture.clone(),
                    style: ImageStyle {
                        fit_mode: ImageFitMode::Stretch,
                        ..ImageStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::Svg { rect, svg } => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                match crate::codecs::rasterize_svg(svg, scale) {
                    Ok(texture) => {
                        ops.push(PaintOp::Image {
                            rect: xform(*rect),
                            texture,
                            style: ImageStyle {
                                fit_mode: ImageFitMode::Stretch,
                                ..ImageStyle::default()
                            },
                            transform: Mat3::identity(),
                        });
                    }
                    Err(error) if strict_svg => return Err(RenderError::Svg(error)),
                    Err(_) => {}
                }
            }
            RenderCommand::Text {
                position,
                text,
                color,
                size,
            } => {
                if !position.x.is_finite()
                    || !position.y.is_finite()
                    || !size.is_finite()
                    || *size < 0.0
                {
                    return Err(RenderError::InvalidDimensions);
                }
                if text.is_empty() || *size <= 0.0 {
                    continue;
                }
                let rx = position.x * sx + tx;
                let ry = position.y * sy + ty;
                let font_size = (*size * sx).max(1.0);
                let box_w = (scene.width as f32 - rx).max(1.0);
                let box_h = (font_size * 1.3).max(1.0);
                ops.push(PaintOp::Text {
                    rect: Rect::new(rx, ry, box_w, box_h),
                    payload: TextPayload {
                        text: text.clone(),
                        font_family: String::new(),
                        font_size,
                        font_weight: 600,
                        italic: false,
                        color: color_to_f(*color),
                        align: TextAlign::Start,
                        wrap: TextWrap::None,
                        max_lines: 0,
                        ellipsis: false,
                        baseline_mode: TextBaselineMode::Multiline,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::identity(),
                });
            }
            RenderCommand::Glyph { rect, name, color } => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                let r = xform(*rect);
                if crate::icons::has_icon_glyph(name) {
                    ops.push(PaintOp::Glyph {
                        rect: r,
                        payload: GlyphPayload {
                            name: name.clone(),
                            size: r.width.min(r.height).max(1.0),
                            color: color_to_f(*color),
                        },
                        transform: Mat3::identity(),
                    });
                } else {
                    let glyph = name
                        .chars()
                        .find(|c| c.is_ascii_alphabetic())
                        .map(|c| c.to_ascii_uppercase())
                        .unwrap_or('?');
                    ops.push(PaintOp::Text {
                        rect: r,
                        payload: TextPayload {
                            text: glyph.to_string(),
                            font_family: String::new(),
                            font_size: (r.width.min(r.height) * 0.85).max(1.0),
                            font_weight: 600,
                            italic: false,
                            color: color_to_f(*color),
                            align: TextAlign::Center,
                            wrap: TextWrap::None,
                            max_lines: 1,
                            ellipsis: false,
                            baseline_mode: TextBaselineMode::CapCentered,
                            single_pua_ink_center: false,
                        },
                        transform: Mat3::identity(),
                    });
                }
            }
            RenderCommand::BlurRegion { rect, radius } => {
                if !valid_rect(*rect) {
                    return Err(RenderError::InvalidDimensions);
                }
                ops.push(PaintOp::BlurRegion {
                    rect: xform(*rect),
                    radius: (*radius as f32).clamp(0.0, 20.0),
                });
            }
        }
    }
    Ok(PaintScene {
        width: scene.width,
        height: scene.height,
        scale,
        ops,
    })
}

pub fn render_paint_scene(scene: &PaintScene) -> Result<Pixmap, RenderError> {
    if !scene.scale.is_finite() || scene.scale <= 0.0 || scene.width == 0 || scene.height == 0 {
        return Err(RenderError::InvalidDimensions);
    }
    let scale = scene.scale.clamp(0.01, 16.0);
    let width = ((scene.width as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
    let height = ((scene.height as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
    let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut clip_stack: Vec<Rect> = Vec::new();
    let mut rounded_clips: Vec<Option<RoundedClipLayer>> = Vec::new();
    let mut opacity_stack: Vec<f32> = vec![1.0];

    for op in &scene.ops {
        let active_clip = clip_stack.last().copied();
        let scaled_clip = active_clip.map(|c| scale_clip_to_buffer(c, scale, width, height));
        let active_opacity = opacity_stack.last().copied().unwrap_or(1.0);
        match op {
            PaintOp::PushClip { rect, radius } => {
                let next = if !rect_finite(*rect) || rect.is_empty() {
                    Rect::new(0.0, 0.0, 0.0, 0.0)
                } else {
                    match active_clip {
                        Some(prev) => intersect_rect(prev, *rect),
                        None => *rect,
                    }
                };
                clip_stack.push(next);
                rounded_clips.push(save_rounded_clip_layer(
                    &buf, width, height, scale, *rect, *radius, next,
                ));
            }
            PaintOp::PopClip => {
                clip_stack.pop();
                if let Some(Some(layer)) = rounded_clips.pop() {
                    apply_rounded_clip_layer(&mut buf, width, scale, &layer);
                }
            }
            PaintOp::PushOpacity(value) => {
                let v = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                opacity_stack.push((active_opacity * v).clamp(0.0, 1.0));
            }
            PaintOp::PopOpacity => {
                if opacity_stack.len() > 1 {
                    opacity_stack.pop();
                }
            }
            PaintOp::SetBlend(_) => {}
            PaintOp::Rect {
                rect,
                style,
                transform,
            } => {
                draw_rect_sdf(
                    &mut buf,
                    width,
                    height,
                    scale,
                    *rect,
                    *style,
                    *transform,
                    active_clip,
                    active_opacity,
                );
            }
            PaintOp::Ring {
                rect,
                style,
                transform,
            } => {
                draw_ring_sdf(
                    &mut buf,
                    width,
                    height,
                    scale,
                    *rect,
                    *style,
                    *transform,
                    active_clip,
                    clamp01(active_opacity * clamp01(style.opacity)),
                );
            }
            PaintOp::Spinner {
                rect,
                style,
                transform,
            } => {
                draw_spinner_sdf(
                    &mut buf,
                    width,
                    height,
                    scale,
                    *rect,
                    *style,
                    *transform,
                    active_clip,
                    clamp01(active_opacity * clamp01(style.opacity)),
                );
            }
            PaintOp::Image {
                rect,
                texture,
                style,
                transform,
            } => {
                let mut adjusted = *style;
                let base_opacity = if adjusted.opacity.is_finite() {
                    adjusted.opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                adjusted.opacity = (base_opacity * active_opacity).clamp(0.0, 1.0);
                draw_image_exact(
                    &mut buf,
                    width,
                    height,
                    scale,
                    *rect,
                    texture,
                    adjusted,
                    *transform,
                    active_clip,
                );
            }
            PaintOp::Text {
                rect,
                payload,
                transform,
            } => {
                if active_opacity <= 0.0
                    || !rect.x.is_finite()
                    || !rect.y.is_finite()
                    || transform.inverse().is_none()
                {
                    continue;
                }
                let (tx, ty) = transform.transform_point(rect.x, rect.y);
                if !tx.is_finite() || !ty.is_finite() {
                    continue;
                }
                let align = match payload.align {
                    TextAlign::Start => 0,
                    TextAlign::Center => 1,
                    TextAlign::End => 2,
                };
                let baseline_mode = match payload.baseline_mode {
                    TextBaselineMode::CapCentered => 0,
                    TextBaselineMode::FixedHeight => 1,
                    TextBaselineMode::Pictographic => 2,
                    TextBaselineMode::Multiline => 3,
                };
                let wrap = !matches!(payload.wrap, TextWrap::None);
                let word_wrap = matches!(payload.wrap, TextWrap::Word);
                let spec = TextSpec {
                    text: payload.text.clone(),
                    font_family: payload.font_family.clone(),
                    font_size: payload.font_size,
                    font_weight: payload.font_weight,
                    italic: payload.italic,
                    scale,
                    max_width: if wrap || payload.ellipsis {
                        Some(rect.width)
                    } else {
                        None
                    },
                    max_lines: payload.max_lines,
                    wrap,
                    word_wrap,
                    ellipsis: payload.ellipsis,
                    single_pua_ink_center: payload.single_pua_ink_center,
                };
                let color = ColorF::rgba(
                    clamp01(payload.color.r),
                    clamp01(payload.color.g),
                    clamp01(payload.color.b),
                    clamp01(clamp01(payload.color.a) * active_opacity),
                );
                let run = with_exact_text(|engine| {
                    engine.rasterize_text(
                        &spec,
                        rect.width,
                        rect.height,
                        align,
                        baseline_mode,
                        color,
                    )
                });
                if run.width == 0 || run.height == 0 {
                    continue;
                }
                let dst_x = ((tx * scale).round() as i32).saturating_add(run.offset_x);
                let dst_y = ((ty * scale).round() as i32).saturating_add(run.offset_y);
                if run.is_rgba {
                    draw_rgba_blit(
                        &mut buf,
                        width,
                        height,
                        dst_x,
                        dst_y,
                        run.width,
                        run.height,
                        &run.data,
                        1.0,
                        scaled_clip,
                    );
                } else {
                    draw_glyph_mask(
                        &mut buf,
                        width,
                        height,
                        dst_x,
                        dst_y,
                        run.width,
                        run.height,
                        &run.data,
                        color.to_premultiplied(),
                        scaled_clip,
                    );
                }
            }
            PaintOp::Glyph {
                rect,
                payload,
                transform,
            } => {
                if active_opacity <= 0.0
                    || !rect.x.is_finite()
                    || !rect.y.is_finite()
                    || transform.inverse().is_none()
                {
                    continue;
                }
                let run = crate::icons::rasterize_icon_mask(
                    &payload.name,
                    payload.size,
                    scale,
                    rect.width,
                    rect.height,
                );
                if let Some(run) = run {
                    if run.width == 0 || run.height == 0 {
                        continue;
                    }
                    let color = ColorF::rgba(
                        clamp01(payload.color.r),
                        clamp01(payload.color.g),
                        clamp01(payload.color.b),
                        clamp01(clamp01(payload.color.a) * active_opacity),
                    );
                    if transform.is_unit_axis_aligned()
                        && transform.m[0] > 0.0
                        && transform.m[4] > 0.0
                    {
                        let (tx, ty) = transform.transform_point(rect.x, rect.y);
                        if !tx.is_finite() || !ty.is_finite() {
                            continue;
                        }
                        let dst_x = ((tx * scale).round() as i32).saturating_add(run.offset_x);
                        let dst_y = ((ty * scale).round() as i32).saturating_add(run.offset_y);
                        draw_glyph_mask(
                            &mut buf,
                            width,
                            height,
                            dst_x,
                            dst_y,
                            run.width,
                            run.height,
                            &run.data,
                            color.to_premultiplied(),
                            scaled_clip,
                        );
                    } else {
                        let glyph_rect = Rect::new(
                            rect.x + run.offset_x as f32 / scale,
                            rect.y + run.offset_y as f32 / scale,
                            run.width as f32 / scale,
                            run.height as f32 / scale,
                        );
                        draw_glyph_mask_transformed(
                            &mut buf,
                            width,
                            height,
                            scale,
                            glyph_rect,
                            run.width,
                            run.height,
                            &run.data,
                            color.to_premultiplied(),
                            *transform,
                            active_clip,
                        );
                    }
                }
            }
            PaintOp::BlurRegion { rect, radius } => {
                let effective = if !rect_finite(*rect) || rect.is_empty() {
                    Rect::new(0.0, 0.0, 0.0, 0.0)
                } else {
                    match active_clip {
                        Some(c) => intersect_rect(*rect, c),
                        None => *rect,
                    }
                };
                if radius.is_finite()
                    && *radius > 0.0
                    && rect_finite(effective)
                    && !effective.is_empty()
                    && active_opacity > 0.0
                {
                    let x0 = (effective.x * scale).floor().clamp(0.0, width as f32) as u32;
                    let y0 = (effective.y * scale).floor().clamp(0.0, height as f32) as u32;
                    let x1 = (effective.right() * scale).ceil().clamp(0.0, width as f32) as u32;
                    let y1 = (effective.bottom() * scale)
                        .ceil()
                        .clamp(0.0, height as f32) as u32;
                    let rw = x1.saturating_sub(x0);
                    let rh = y1.saturating_sub(y0);
                    if rw > 0 && rh > 0 {
                        let mut region = vec![0u8; (rw as usize) * (rh as usize) * 4];
                        for row in 0..rh {
                            let src_off =
                                (((y0 + row) as usize) * (width as usize) + x0 as usize) * 4;
                            let dst_off = (row as usize) * (rw as usize) * 4;
                            region[dst_off..dst_off + (rw as usize) * 4]
                                .copy_from_slice(&buf[src_off..src_off + (rw as usize) * 4]);
                        }
                        let blurred = gaussian_blur_rgba(&region, rw, rh, *radius * scale);
                        for row in 0..rh {
                            let dst_off =
                                (((y0 + row) as usize) * (width as usize) + x0 as usize) * 4;
                            let src_off = (row as usize) * (rw as usize) * 4;
                            if active_opacity >= 0.999 {
                                buf[dst_off..dst_off + (rw as usize) * 4].copy_from_slice(
                                    &blurred[src_off..src_off + (rw as usize) * 4],
                                );
                            } else {
                                let inv = 1.0 - active_opacity;
                                for i in 0..(rw as usize) * 4 {
                                    let b = f32::from(blurred[src_off + i]);
                                    let o = f32::from(buf[dst_off + i]);
                                    buf[dst_off + i] =
                                        (b * active_opacity + o * inv).round().clamp(0.0, 255.0)
                                            as u8;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    while let Some(entry) = rounded_clips.pop() {
        if let Some(layer) = entry {
            apply_rounded_clip_layer(&mut buf, width, scale, &layer);
        }
    }

    let size = IntSize::from_wh(width, height).ok_or(RenderError::InvalidDimensions)?;
    Pixmap::from_vec(buf, size).ok_or(RenderError::InvalidDimensions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::styles::{FillStyle, Radii, RectStyle};
    use crate::scene::graph::{NodeKind, SceneGraph};

    #[test]
    fn fractional_text_and_icon_clips_follow_pixel_centers() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for left in [1.0, 2.0, 3.0] {
                let rect = Rect::new(left, 2.0, 7.0, 8.0);
                let clip = Some(scale_clip_to_buffer(rect, scale, 20, 20));
                let mut mask = [0; 1600];
                let mut rgba = [0; 1600];
                draw_glyph_mask(&mut mask, 20, 20, 0, 0, 20, 20, &[255; 400], [1.0; 4], clip);
                draw_rgba_blit(&mut rgba, 20, 20, 0, 0, 20, 20, &[255; 1600], 1.0, clip);
                assert_eq!(mask, rgba);
                for (i, pixel) in mask.as_chunks::<4>().0.iter().enumerate() {
                    let x = (i % 20) as f32 + 0.5;
                    let y = (i / 20) as f32 + 0.5;
                    let inside = x >= rect.x * scale
                        && x < rect.right() * scale
                        && y >= rect.y * scale
                        && y < rect.bottom() * scale;
                    assert_eq!(
                        pixel[3] != 0,
                        inside,
                        "scale {scale}, rect {rect:?}, sample {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn renders_scene_graph_with_rounded_rect_and_text() {
        let mut graph = SceneGraph::default();
        let root = graph.create_node(NodeKind::Rect(RectStyle {
            fill: FillStyle::Solid(ColorF::rgba(0.12, 0.12, 0.16, 1.0)),
            radii: Radii::uniform(8.0),
            ..RectStyle::default()
        }));
        graph.set_rect(root, Rect::new(0.0, 0.0, 120.0, 40.0));
        let label = graph.create_node(NodeKind::Text(crate::scene::graph::TextPayload {
            text: "Hello".into(),
            font_family: String::new(),
            font_size: 14.0,
            font_weight: 400,
            italic: false,
            color: ColorF::white(),
            align: TextAlign::Start,
            wrap: TextWrap::None,
            max_lines: 1,
            ellipsis: false,
            baseline_mode: TextBaselineMode::CapCentered,
            single_pua_ink_center: false,
        }));
        graph.set_rect(label, Rect::new(10.0, 0.0, 100.0, 40.0));
        graph.append_child(root, label);
        let paint = graph.flatten(120, 40, 1.0);
        let pixmap = render_paint_scene(&paint);
        assert!(pixmap.is_ok());
        if let Ok(pm) = pixmap {
            assert_eq!(pm.width(), 120);
            assert_eq!(pm.height(), 40);
            assert!(pm.data().iter().any(|b| *b > 0));
        }
    }

    #[test]
    fn fill_none_leaves_interior_transparent_and_rotated_spinner_and_glyph_render() {
        use crate::core::styles::{Mat3, SpinnerStyle};
        use crate::scene::graph::{GlyphPayload, TextPayload};

        let mut scene = PaintScene {
            width: 120,
            height: 120,
            scale: 2.0,
            ops: Vec::new(),
        };
        scene.ops.push(PaintOp::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 40.0),
            style: RectStyle {
                fill: FillStyle::None,
                border_color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                border_width: 2.0,
                radii: Radii::uniform(4.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        scene.ops.push(PaintOp::Spinner {
            rect: Rect::new(60.0, 10.0, 24.0, 24.0),
            style: SpinnerStyle {
                fill_color: ColorF::rgba(0.0, 1.0, 0.0, 1.0),
                track_color: ColorF::transparent(),
                thickness: 2.5,
                opacity: 1.0,
            },
            transform: Mat3::rotate_about(72.0, 22.0, std::f32::consts::FRAC_PI_4),
        });
        scene.ops.push(PaintOp::Glyph {
            rect: Rect::new(60.0, 60.0, 24.0, 24.0),
            payload: GlyphPayload {
                name: "close".to_owned(),
                size: 16.0,
                color: ColorF::rgba(0.0, 0.0, 1.0, 1.0),
            },
            transform: Mat3::rotate_about(72.0, 72.0, std::f32::consts::PI),
        });
        scene.ops.push(PaintOp::PushClip {
            rect: Rect::new(0.0, 80.0, 100.0, 30.0),
            radius: 0.0,
        });
        scene.ops.push(PaintOp::Text {
            rect: Rect::new(60.0, 80.0, 40.0, 30.0),
            payload: TextPayload {
                text: "HI".to_owned(),
                font_family: String::new(),
                font_size: 14.0,
                font_weight: 400,
                italic: false,
                color: ColorF::white(),
                align: TextAlign::Start,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        scene.ops.push(PaintOp::PopClip);

        let pixmap = render_paint_scene(&scene).expect("render");
        let w = pixmap.width() as usize;
        let data = pixmap.data();
        let center_idx = (60 * w + 60) * 4;
        assert_eq!(data[center_idx + 3], 0);
        let spinner_has_green = (20..68).any(|y| {
            (120..168).any(|x| {
                let i = (y * w + x) * 4;
                data[i + 1] > 50 && data[i + 3] > 50
            })
        });
        assert!(spinner_has_green);
        let glyph_has_blue = (120..168).any(|y| {
            (120..168).any(|x| {
                let i = (y * w + x) * 4;
                data[i + 2] > 50 && data[i + 3] > 50
            })
        });
        assert!(glyph_has_blue);
        let hidpi_text_visible = (160..220).any(|y| {
            (120..200).any(|x| {
                let i = (y * w + x) * 4;
                data[i + 3] > 50
            })
        });
        assert!(hidpi_text_visible);
    }

    #[test]
    fn legacy_render_commands_adapt_to_paint_scene_and_crossfade_scene_renders() {
        use crate::backend::SoftwareRenderer;
        use crate::core::Point;
        use crate::scene::SurfaceTransition;
        use std::sync::Arc;

        let mut legacy = Scene::new(80, 40);
        legacy.push(RenderCommand::RoundedRect {
            rect: Rect::new(4.0, 4.0, 72.0, 32.0),
            radius: CornerRadius::uniform(6.0),
            color: Color::rgba(30, 80, 160, 255),
        });
        legacy.push(RenderCommand::Border {
            rect: Rect::new(4.0, 4.0, 72.0, 32.0),
            radius: CornerRadius::uniform(6.0),
            color: Color::rgba(255, 255, 255, 200),
            width: 1.0,
        });
        legacy.push(RenderCommand::Glyph {
            rect: Rect::new(10.0, 10.0, 20.0, 20.0),
            name: "close".to_owned(),
            color: Color::rgba(255, 255, 255, 255),
        });
        legacy.push(RenderCommand::Text {
            position: Point::new(36.0, 12.0),
            text: "OK".to_owned(),
            color: Color::rgba(255, 255, 255, 255),
            size: 12.0,
        });
        let adapted = scene_commands_to_paint_scene(&legacy, 1.0).expect("adapted");
        assert_eq!(adapted.ops.len(), 4);
        let pm = render_paint_scene(&adapted).expect("render adapted");
        let center = pm.pixel(20, 20).expect("center");
        assert!(center.alpha() > 200);

        let mut prev = Scene::new(32, 32);
        prev.push(RenderCommand::Rect {
            rect: Rect::new(0.0, 0.0, 32.0, 32.0),
            color: Color::rgba(200, 0, 0, 255),
        });
        let mut next = Scene::new(32, 32);
        next.push(RenderCommand::Rect {
            rect: Rect::new(0.0, 0.0, 32.0, 32.0),
            color: Color::rgba(0, 0, 200, 255),
        });
        next.transition = Some(SurfaceTransition {
            opacity: 0.5,
            crossfade_from_scene: Some(Arc::new(prev)),
            crossfade_alpha: 1.0,
            ..SurfaceTransition::default()
        });
        let blended = SoftwareRenderer::new(1.0)
            .render(&next, None)
            .expect("crossfade");
        let px = blended.pixel(16, 16).expect("px");
        assert!(px.red() > 80 && px.blue() > 80);
    }

    #[test]
    fn rounded_push_clip_masks_corners_and_preserves_background() {
        let scene = PaintScene {
            width: 40,
            height: 40,
            scale: 1.0,
            ops: vec![
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(0.0, 0.0, 1.0, 1.0)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    radius: 12.0,
                },
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(1.0, 0.0, 0.0, 1.0)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopClip,
            ],
        };
        let pm = render_paint_scene(&scene).expect("rounded clip render");
        let corner = pm.pixel(0, 0).expect("corner");
        assert_eq!(corner.red(), 0);
        assert_eq!(corner.blue(), 255);
        let center = pm.pixel(20, 20).expect("center");
        assert_eq!(center.red(), 255);
        assert_eq!(center.blue(), 0);
    }

    #[test]
    fn surface_transition_droplet_clip_masks_exterior_and_preserves_interior() {
        use crate::backend::SoftwareRenderer;
        use crate::scene::SurfaceTransition;

        let mut scene = Scene::new(100, 100);
        scene.push(RenderCommand::Rect {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            color: Color::rgba(40, 140, 220, 255),
        });
        scene.transition = Some(SurfaceTransition {
            clip_rect: Some(Rect::new(0.0, 20.0, 40.0, 60.0)),
            clip_radii: [6.0, 20.0, 20.0, 6.0],
            clip_border_color: Some(ColorF::rgba(1.0, 1.0, 1.0, 0.8)),
            clip_border_width: 1.5,
            ..SurfaceTransition::default()
        });
        let pm = SoftwareRenderer::new(1.0)
            .render(&scene, None)
            .expect("droplet mask render");
        assert_eq!(pm.pixel(80, 50).expect("right exterior").alpha(), 0);
        assert_eq!(pm.pixel(10, 5).expect("top exterior").alpha(), 0);
        assert_eq!(pm.pixel(39, 21).expect("curved tip corner").alpha(), 0);
        let inside = pm.pixel(18, 50).expect("droplet interior");
        assert_eq!(inside.alpha(), 255);
        assert!(inside.blue() > 180);
    }

    #[test]
    fn nan_opacity_nan_clip_singular_text_and_extreme_blit_offsets_are_safe() {
        let scene = PaintScene {
            width: 40,
            height: 40,
            scale: 1.0,
            ops: vec![
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(0.0, 1.0, 0.0, 1.0)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    radius: 0.0,
                },
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, f32::NAN, f32::NAN),
                    radius: 8.0,
                },
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(1.0, 0.0, 0.0, 1.0)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Text {
                    rect: Rect::new(2.0, 2.0, 36.0, 20.0),
                    payload: TextPayload {
                        text: "LEAK".to_owned(),
                        font_family: String::new(),
                        font_size: 16.0,
                        font_weight: 700,
                        italic: false,
                        color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                        align: TextAlign::Start,
                        wrap: TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Glyph {
                    rect: Rect::new(4.0, 4.0, 20.0, 20.0),
                    payload: GlyphPayload {
                        name: "close".to_owned(),
                        size: 16.0,
                        color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopClip,
                PaintOp::PopClip,
                PaintOp::Text {
                    rect: Rect::new(1.0e12, 1.0e12, 36.0, 20.0),
                    payload: TextPayload {
                        text: "FAR".to_owned(),
                        font_family: String::new(),
                        font_size: 16.0,
                        font_weight: 700,
                        italic: false,
                        color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                        align: TextAlign::Start,
                        wrap: TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PushOpacity(f32::NAN),
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(1.0, 0.0, 0.0, 1.0)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopOpacity,
                PaintOp::Text {
                    rect: Rect::new(2.0, 2.0, 36.0, 20.0),
                    payload: TextPayload {
                        text: "MMMM".to_owned(),
                        font_family: String::new(),
                        font_size: 16.0,
                        font_weight: 700,
                        italic: false,
                        color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                        align: TextAlign::Start,
                        wrap: TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::scale_about(0.0, 0.0, 0.0, 1.0),
                },
            ],
        };
        let baseline_scene = PaintScene {
            width: 40,
            height: 40,
            scale: 1.0,
            ops: vec![PaintOp::Rect {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(0.0, 1.0, 0.0, 1.0)),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            }],
        };
        let baseline = render_paint_scene(&baseline_scene).expect("render baseline");
        let pm = render_paint_scene(&scene).expect("render edge cases");
        assert_eq!(pm.data(), baseline.data());
        let center = pm.pixel(20, 20).expect("center pixel");
        assert_eq!(
            (center.red(), center.green(), center.blue(), center.alpha()),
            (0, 255, 0, 255)
        );
        let mut buf = vec![0u8; 8 * 8 * 4];
        draw_glyph_mask(
            &mut buf,
            8,
            8,
            i32::MIN,
            i32::MIN,
            4,
            4,
            &[255; 16],
            [1.0; 4],
            None,
        );
        draw_rgba_blit(
            &mut buf,
            8,
            8,
            i32::MAX,
            i32::MAX,
            4,
            4,
            &[255; 64],
            1.0,
            None,
        );
        assert!(buf.iter().all(|&b| b == 0));

        let huge_clip_scene = PaintScene {
            width: 32,
            height: 32,
            scale: 2.0,
            ops: vec![
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, 1.0e38, 1.0e38),
                    radius: 0.0,
                },
                PaintOp::Glyph {
                    rect: Rect::new(4.0, 4.0, 20.0, 20.0),
                    payload: GlyphPayload {
                        name: "close".to_owned(),
                        size: 16.0,
                        color: ColorF::rgba(1.0, 1.0, 1.0, 1.0),
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopClip,
            ],
        };
        let huge_pm = render_paint_scene(&huge_clip_scene).expect("huge finite clip");
        assert!(huge_pm
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] > 100));

        let ring_scene = PaintScene {
            width: 32,
            height: 32,
            scale: 1.0,
            ops: vec![
                PaintOp::PushOpacity(0.5),
                PaintOp::Ring {
                    rect: Rect::new(2.0, 2.0, 28.0, 28.0),
                    style: crate::core::styles::RingStyle {
                        fill_color: ColorF::white(),
                        track_color: ColorF::white(),
                        thickness: 6.0,
                        progress: 1.0,
                        opacity: 2.0,
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopOpacity,
            ],
        };
        let ring_pm = render_paint_scene(&ring_scene).expect("clamped ring opacity");
        let max_alpha = ring_pm
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .max()
            .unwrap_or(0);
        assert!((120..=135).contains(&max_alpha));
    }
}
