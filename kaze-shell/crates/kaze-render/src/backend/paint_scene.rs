use std::sync::{Mutex, OnceLock};

use tiny_skia::{IntSize, Pixmap};

use crate::backend::analytic::{
    draw_glyph_mask, draw_glyph_mask_transformed, draw_image_exact, draw_rect_sdf, draw_rgba_blit,
    draw_ring_sdf, draw_spinner_sdf, gaussian_blur_rgba,
};
use crate::backend::RenderError;
use crate::core::styles::ColorF;
use crate::core::Rect;
use crate::scene::graph::{PaintOp, PaintScene, TextAlign, TextBaselineMode, TextWrap};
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

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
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
    let mut opacity_stack: Vec<f32> = vec![1.0];

    for op in &scene.ops {
        let active_clip = clip_stack.last().copied();
        let scaled_clip = active_clip
            .map(|c| Rect::new(c.x * scale, c.y * scale, c.width * scale, c.height * scale));
        let active_opacity = opacity_stack.last().copied().unwrap_or(1.0);
        match op {
            PaintOp::PushClip { rect, .. } => {
                let next = match active_clip {
                    Some(prev) => intersect_rect(prev, *rect),
                    None => *rect,
                };
                clip_stack.push(next);
            }
            PaintOp::PopClip => {
                clip_stack.pop();
            }
            PaintOp::PushOpacity(value) => {
                opacity_stack.push((active_opacity * value.clamp(0.0, 1.0)).clamp(0.0, 1.0));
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
                    active_opacity * style.opacity,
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
                    active_opacity * style.opacity,
                );
            }
            PaintOp::Image {
                rect,
                texture,
                style,
                transform,
            } => {
                let mut adjusted = *style;
                adjusted.opacity = (adjusted.opacity * active_opacity).clamp(0.0, 1.0);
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
                let (tx, ty) = transform.transform_point(rect.x, rect.y);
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
                    payload.color.r,
                    payload.color.g,
                    payload.color.b,
                    (payload.color.a * active_opacity).clamp(0.0, 1.0),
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
                let dst_x = (tx * scale).round() as i32 + run.offset_x;
                let dst_y = (ty * scale).round() as i32 + run.offset_y;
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
                        payload.color.r,
                        payload.color.g,
                        payload.color.b,
                        (payload.color.a * active_opacity).clamp(0.0, 1.0),
                    );
                    if transform.is_unit_axis_aligned()
                        && transform.m[0] > 0.0
                        && transform.m[4] > 0.0
                    {
                        let (tx, ty) = transform.transform_point(rect.x, rect.y);
                        let dst_x = (tx * scale).round() as i32 + run.offset_x;
                        let dst_y = (ty * scale).round() as i32 + run.offset_y;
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
                let effective = match active_clip {
                    Some(c) => intersect_rect(*rect, c),
                    None => *rect,
                };
                if *radius > 0.0 && !effective.is_empty() && active_opacity > 0.0 {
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

    let size = IntSize::from_wh(width, height).ok_or(RenderError::InvalidDimensions)?;
    Pixmap::from_vec(buf, size).ok_or(RenderError::InvalidDimensions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::styles::{FillStyle, Radii, RectStyle};
    use crate::scene::graph::{NodeKind, SceneGraph};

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
}
