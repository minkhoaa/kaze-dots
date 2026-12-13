use crate::core::styles::*;
use crate::core::{Rect, Texture};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixmapBuffer {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn finite_nonneg(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_color(color: ColorF) -> ColorF {
    ColorF::rgba(
        clamp01(color.r),
        clamp01(color.g),
        clamp01(color.b),
        clamp01(color.a),
    )
}

fn sanitize_radii(radii: Radii) -> Radii {
    Radii {
        tl: finite_nonneg(radii.tl),
        tr: finite_nonneg(radii.tr),
        br: finite_nonneg(radii.br),
        bl: finite_nonneg(radii.bl),
    }
}

fn sanitize_insets(insets: RectInsets) -> RectInsets {
    RectInsets {
        left: finite_nonneg(insets.left),
        top: finite_nonneg(insets.top),
        right: finite_nonneg(insets.right),
        bottom: finite_nonneg(insets.bottom),
    }
}

fn rect_finite(rect: Rect) -> bool {
    rect.x.is_finite() && rect.y.is_finite() && rect.width.is_finite() && rect.height.is_finite()
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp01((x - a) / (b - a).max(f32::MIN_POSITIVE));
    t * t * (3.0 - 2.0 * t)
}

fn gradient_at(gradient: &Gradient4, position: f32) -> ColorF {
    let mut sanitized = *gradient;
    sanitized.sanitize();
    sanitized.evaluate(clamp01(position))
}

fn gradient_pos(lx: f32, ly: f32, width: f32, height: f32, dx: f32, dy: f32) -> f32 {
    let u = clamp01(lx / width.max(1.0));
    let v = clamp01(ly / height.max(1.0));
    let min_p = dx.min(0.0) + dy.min(0.0);
    let max_p = dx.max(0.0) + dy.max(0.0);
    let span = (max_p - min_p).max(1.0e-5);
    clamp01((u * dx + v * dy - min_p) / span)
}

fn buf_valid(buf: &[u8], width: u32, height: u32) -> bool {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .is_some_and(|need| buf.len() >= need)
}

fn extent(radius: f32, delta: f32) -> f32 {
    (radius * radius - delta * delta).max(0.0).sqrt()
}

pub fn rounded_box_sdf(
    px: f32,
    py: f32,
    rect: Rect,
    radii: Radii,
    corners: CornerShapes,
    insets: RectInsets,
) -> f32 {
    let insets = sanitize_insets(insets);
    let left = insets.left.min(rect.width);
    let top = insets.top.min(rect.height);
    let min_x = left;
    let min_y = top;
    let max_x = min_x.max(rect.width - insets.right);
    let max_y = min_y.max(rect.height - insets.bottom);
    let size_x = (max_x - min_x).max(0.0);
    let size_y = (max_y - min_y).max(0.0);
    let limit = (size_x.min(size_y) * 0.5).max(0.0);
    let r = [radii.tl, radii.tr, radii.br, radii.bl].map(|v| finite_nonneg(v).min(limit));
    let concave =
        [corners.tl, corners.tr, corners.br, corners.bl].map(|c| c == CornerShape::Concave);
    let mut x_l = min_x;
    let mut x_r = max_x;
    let mut y_t = min_y;
    let mut y_b = max_y;
    if !concave.iter().any(|v| *v) {
        let cx = px - min_x - size_x * 0.5;
        let cy = py - min_y - size_y * 0.5;
        let radius = if cx < 0.0 {
            if cy < 0.0 {
                r[0]
            } else {
                r[3]
            }
        } else if cy < 0.0 {
            r[1]
        } else {
            r[2]
        };
        let qx = cx.abs() - (size_x * 0.5 - radius);
        let qy = cy.abs() - (size_y * 0.5 - radius);
        return qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
    }
    let x = px;
    let y = py;
    let radius = r[0];
    if radius > 0.0 && y < min_y + radius {
        let dy = y.clamp(min_y, min_y + radius) - (min_y + radius);
        let e = extent(radius, dy);
        if concave[0] {
            x_l = x_l.min(min_x - radius + e)
        } else {
            x_l = x_l.max(min_x + radius - e)
        }
    }
    if radius > 0.0 && x < min_x + radius {
        let dx = x.clamp(min_x, min_x + radius) - (min_x + radius);
        let e = extent(radius, dx);
        if concave[0] {
            y_t = y_t.min(min_y - radius + e)
        } else {
            y_t = y_t.max(min_y + radius - e)
        }
    }
    let radius = r[1];
    if radius > 0.0 && y < min_y + radius {
        let dy = y.clamp(min_y, min_y + radius) - (min_y + radius);
        let e = extent(radius, dy);
        if concave[1] {
            x_r = x_r.max(max_x + radius - e)
        } else {
            x_r = x_r.min(max_x - radius + e)
        }
    }
    if radius > 0.0 && x > max_x - radius {
        let dx = x.clamp(max_x - radius, max_x) - (max_x - radius);
        let e = extent(radius, dx);
        if concave[1] {
            y_t = y_t.min(min_y - radius + e)
        } else {
            y_t = y_t.max(min_y + radius - e)
        }
    }
    let radius = r[2];
    if radius > 0.0 && y > max_y - radius {
        let dy = y.clamp(max_y - radius, max_y) - (max_y - radius);
        let e = extent(radius, dy);
        if concave[2] {
            x_r = x_r.max(max_x + radius - e)
        } else {
            x_r = x_r.min(max_x - radius + e)
        }
    }
    if radius > 0.0 && x > max_x - radius {
        let dx = x.clamp(max_x - radius, max_x) - (max_x - radius);
        let e = extent(radius, dx);
        if concave[2] {
            y_b = y_b.max(max_y + radius - e)
        } else {
            y_b = y_b.min(max_y - radius + e)
        }
    }
    let radius = r[3];
    if radius > 0.0 && y > max_y - radius {
        let dy = y.clamp(max_y - radius, max_y) - (max_y - radius);
        let e = extent(radius, dy);
        if concave[3] {
            x_l = x_l.min(min_x - radius + e)
        } else {
            x_l = x_l.max(min_x + radius - e)
        }
    }
    if radius > 0.0 && x < min_x + radius {
        let dx = x.clamp(min_x, min_x + radius) - (min_x + radius);
        let e = extent(radius, dx);
        if concave[3] {
            y_b = y_b.max(max_y + radius - e)
        } else {
            y_b = y_b.min(max_y - radius + e)
        }
    }
    let mut d = (x_l - x).max(x - x_r).max(y_t - y).max(y - y_b);
    for i in 0..4 {
        let (active, center_x, center_y, clip_x, clip_y) = match i {
            0 => (
                x < min_x + r[i] && y < min_y + r[i],
                min_x + r[i],
                min_y + r[i],
                x - max_x,
                y - max_y,
            ),
            1 => (
                x > max_x - r[i] && y < min_y + r[i],
                max_x - r[i],
                min_y + r[i],
                min_x - x,
                y - max_y,
            ),
            2 => (
                x > max_x - r[i] && y > max_y - r[i],
                max_x - r[i],
                max_y - r[i],
                min_x - x,
                min_y - y,
            ),
            _ => (
                x < min_x + r[i] && y > max_y - r[i],
                min_x + r[i],
                max_y - r[i],
                x - max_x,
                min_y - y,
            ),
        };
        if !concave[i] && r[i] > 0.0 && active {
            d = clip_x
                .max(clip_y)
                .max((x - center_x).hypot(y - center_y) - r[i]);
        }
    }
    d.max((-px).max(px - rect.width).max((-py).max(py - rect.height)))
}

fn coverage(d: f32, aa: f32, hard: bool) -> f32 {
    if hard {
        if d < 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        (0.5 - d / aa.max(1.0e-5)).clamp(0.0, 1.0)
    }
}

fn pixel_bounds(
    width: u32,
    height: u32,
    scale: f32,
    rect: Rect,
    transform: Mat3,
    clip: Option<Rect>,
) -> (i32, i32, i32, i32) {
    let corners = [
        transform.transform_point(rect.x, rect.y),
        transform.transform_point(rect.right(), rect.y),
        transform.transform_point(rect.right(), rect.bottom()),
        transform.transform_point(rect.x, rect.bottom()),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
        return (0, 0, 0, 0);
    }
    let mut x0 = (min_x * scale).floor() as i32;
    let mut y0 = (min_y * scale).floor() as i32;
    let mut x1 = (max_x * scale).ceil() as i32;
    let mut y1 = (max_y * scale).ceil() as i32;
    x0 = x0.clamp(0, width as i32);
    y0 = y0.clamp(0, height as i32);
    x1 = x1.clamp(0, width as i32);
    y1 = y1.clamp(0, height as i32);
    if let Some(c) = clip {
        if !rect_finite(c) || c.is_empty() {
            return (0, 0, 0, 0);
        }
        x0 = x0.max((c.x * scale).floor() as i32);
        y0 = y0.max((c.y * scale).floor() as i32);
        x1 = x1.min((c.right() * scale).ceil() as i32);
        y1 = y1.min((c.bottom() * scale).ceil() as i32);
    }
    (x0, y0, x1, y1)
}

fn output(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

fn over(buf: &mut [u8], index: usize, rgb: [f32; 3], alpha: f32) {
    let a = clamp01(alpha);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    for c in 0..3 {
        let ch = if rgb[c].is_finite() {
            rgb[c].clamp(0.0, 1.0)
        } else {
            0.0
        };
        buf[index + c] = output(ch * a + f32::from(buf[index + c]) / 255.0 * inv);
    }
    buf[index + 3] = output(a + f32::from(buf[index + 3]) / 255.0 * inv);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_rect_sdf(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    rect: Rect,
    style: RectStyle,
    transform: Mat3,
    clip_scissor: Option<Rect>,
    opacity: f32,
) {
    if !scale.is_finite()
        || scale <= 0.0
        || !rect_finite(rect)
        || rect.is_empty()
        || !buf_valid(buf, width, height)
    {
        return;
    }
    let opacity = clamp01(opacity);
    if opacity <= 0.0 {
        return;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let border_width = finite_nonneg(style.border_width);
    let softness = finite_nonneg(style.softness);
    let mut style = style;
    style.border_width = border_width;
    style.softness = softness;
    style.border_color = sanitize_color(style.border_color);
    style.radii = sanitize_radii(style.radii);
    style.insets = sanitize_insets(style.insets);
    style.cutout = style.cutout.filter(|c| rect_finite(c.rect)).map(|mut c| {
        c.radii = sanitize_radii(c.radii);
        c.insets = sanitize_insets(c.insets);
        c
    });
    style.exclusion = style
        .exclusion
        .filter(|c| style.cutout.is_some() && rect_finite(c.rect))
        .map(|mut c| {
            c.radii = sanitize_radii(c.radii);
            c.insets = sanitize_insets(c.insets);
            c
        });
    let pad = (border_width + softness + 2.0).max(2.0);
    let bounds = Rect::new(
        rect.x - pad,
        rect.y - pad,
        rect.width + 2.0 * pad,
        rect.height + 2.0 * pad,
    );
    if !rect_finite(bounds) {
        return;
    }
    let (x0, y0, x1, y1) = pixel_bounds(width, height, scale, bounds, transform, clip_scissor);
    let grad_direction = match &mut style.fill {
        FillStyle::LinearGradient(g) => {
            g.sanitize();
            (g.angle_rad.cos(), g.angle_rad.sin())
        }
        _ => (1.0, 0.0),
    };
    let is_concave = [
        style.corners.tl,
        style.corners.tr,
        style.corners.br,
        style.corners.bl,
    ]
    .contains(&CornerShape::Concave);
    let step = 1.0 / scale.max(0.01);
    for py in y0..y1 {
        for px in x0..x1 {
            let local =
                inverse.transform_point((px as f32 + 0.5) / scale, (py as f32 + 0.5) / scale);
            let lx = local.0 - rect.x;
            let ly = local.1 - rect.y;
            let d = rounded_box_sdf(lx, ly, rect, style.radii, style.corners, style.insets);
            let dx = rounded_box_sdf(
                lx + step,
                ly,
                rect,
                style.radii,
                style.corners,
                style.insets,
            ) - d;
            let dy = rounded_box_sdf(
                lx,
                ly + step,
                rect,
                style.radii,
                style.corners,
                style.insets,
            ) - d;
            let aa = dx.hypot(dy).max(1.0e-5);
            let outer = coverage(d, aa, style.hard_edges);
            let fill = match style.fill {
                FillStyle::None => ColorF::transparent(),
                FillStyle::Solid(c) | FillStyle::Inverted(c) => sanitize_color(c),
                FillStyle::LinearGradient(g) => sanitize_color(gradient_at(
                    &g,
                    gradient_pos(
                        lx,
                        ly,
                        rect.width,
                        rect.height,
                        grad_direction.0,
                        grad_direction.1,
                    ),
                )),
            };
            let inverted = matches!(style.fill, FillStyle::Inverted(_));
            let outer = if inverted { 1.0 - outer } else { outer };
            let index = (py as usize * width as usize + px as usize) * 4;
            if let Some(cutout) = style.cutout {
                let aa_shadow = style.softness.max(0.85);
                let shadow_outer = 1.0 - smoothstep(-aa_shadow, aa_shadow, d);
                let cut = rounded_box_sdf(
                    lx - cutout.rect.x,
                    ly - cutout.rect.y,
                    cutout.rect,
                    cutout.radii,
                    cutout.corners,
                    cutout.insets,
                );
                let mut shadow = shadow_outer * smoothstep(-0.85, 0.85, cut);
                if let Some(exclusion) = style.exclusion {
                    let ex = rounded_box_sdf(
                        lx - exclusion.rect.x,
                        ly - exclusion.rect.y,
                        exclusion.rect,
                        exclusion.radii,
                        exclusion.corners,
                        exclusion.insets,
                    );
                    shadow *= smoothstep(-0.85, 0.85, ex);
                }
                over(
                    buf,
                    index,
                    [fill.r, fill.g, fill.b],
                    fill.a * shadow * opacity,
                );
                continue;
            }
            if style.border_width > 0.0 && style.border_color.a > 0.0 {
                let inner = if is_concave {
                    coverage(d + style.border_width, aa, style.hard_edges)
                } else {
                    let inner_rect = Rect::new(
                        0.0,
                        0.0,
                        (rect.width - 2.0 * style.border_width).max(0.0),
                        (rect.height - 2.0 * style.border_width).max(0.0),
                    );
                    coverage(
                        rounded_box_sdf(
                            lx - style.border_width,
                            ly - style.border_width,
                            inner_rect,
                            Radii {
                                tl: (style.radii.tl - style.border_width).max(0.0),
                                tr: (style.radii.tr - style.border_width).max(0.0),
                                br: (style.radii.br - style.border_width).max(0.0),
                                bl: (style.radii.bl - style.border_width).max(0.0),
                            },
                            style.corners,
                            RectInsets {
                                left: (style.insets.left - style.border_width).max(0.0),
                                top: (style.insets.top - style.border_width).max(0.0),
                                right: (style.insets.right - style.border_width).max(0.0),
                                bottom: (style.insets.bottom - style.border_width).max(0.0),
                            },
                        ),
                        aa,
                        style.hard_edges,
                    )
                };
                if fill.a <= 0.0 {
                    let ring_cov = outer * (1.0 - inner);
                    let out_alpha = style.border_color.a * ring_cov * opacity;
                    if out_alpha > 0.0 {
                        over(
                            buf,
                            index,
                            [
                                style.border_color.r,
                                style.border_color.g,
                                style.border_color.b,
                            ],
                            out_alpha,
                        );
                    }
                } else {
                    let a = style.border_color.a + (fill.a - style.border_color.a) * inner;
                    let rgb = [
                        style.border_color.r * style.border_color.a
                            + (fill.r * fill.a - style.border_color.r * style.border_color.a)
                                * inner,
                        style.border_color.g * style.border_color.a
                            + (fill.g * fill.a - style.border_color.g * style.border_color.a)
                                * inner,
                        style.border_color.b * style.border_color.a
                            + (fill.b * fill.a - style.border_color.b * style.border_color.a)
                                * inner,
                    ];
                    over(
                        buf,
                        index,
                        [
                            rgb[0] / a.max(1.0e-7),
                            rgb[1] / a.max(1.0e-7),
                            rgb[2] / a.max(1.0e-7),
                        ],
                        a * outer * opacity,
                    );
                }
            } else {
                over(
                    buf,
                    index,
                    [fill.r, fill.g, fill.b],
                    fill.a * outer * opacity,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ring_sdf(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    rect: Rect,
    style: RingStyle,
    transform: Mat3,
    clip_scissor: Option<Rect>,
    opacity: f32,
) {
    let diameter = rect.width.min(rect.height);
    let opacity = clamp01(opacity);
    if !rect_finite(rect)
        || diameter <= 0.0
        || !style.thickness.is_finite()
        || style.thickness <= 0.0
        || opacity <= 0.0
        || !scale.is_finite()
        || scale <= 0.0
        || !buf_valid(buf, width, height)
    {
        return;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let mut style = style;
    style.fill_color = sanitize_color(style.fill_color);
    style.track_color = sanitize_color(style.track_color);
    let pad = 1.5;
    let bounds = Rect::new(
        rect.x - pad,
        rect.y - pad,
        rect.width + 2.0 * pad,
        rect.height + 2.0 * pad,
    );
    let (x0, y0, x1, y1) = pixel_bounds(width, height, scale, bounds, transform, clip_scissor);
    let thickness = style.thickness.min(diameter * 0.5);
    let radius = diameter * 0.5 - thickness * 0.5;
    let half = thickness * 0.5;
    let progress = clamp01(style.progress);
    let aa = 0.5 / scale.max(0.01);
    for y in y0..y1 {
        for x in x0..x1 {
            let point = inverse.transform_point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let lx = point.0 - rect.x - rect.width * 0.5;
            let ly = point.1 - rect.y - rect.height * 0.5;
            let ring = lx.hypot(ly);
            let ring_dist = (ring - radius).abs();
            let track = 1.0 - smoothstep(-aa, aa, ring_dist - half);
            let mut fill = 0.0;
            if progress >= 1.0 {
                fill = track
            } else if progress > 0.0 {
                let angle = lx.atan2(-ly).rem_euclid(std::f32::consts::TAU);
                let sweep = std::f32::consts::TAU * progress;
                let arc = if angle > sweep {
                    lx.hypot(ly + radius)
                        .min((lx - sweep.sin() * radius).hypot(ly + sweep.cos() * radius))
                } else {
                    ring_dist
                };
                fill = 1.0 - smoothstep(-aa, aa, arc - half);
            }
            let fa = fill * style.fill_color.a;
            let ta = track * style.track_color.a * (1.0 - fa);
            let alpha = (fa + ta) * opacity;
            let rgb = [
                (style.fill_color.r * fa + style.track_color.r * ta) / (fa + ta).max(1.0e-7),
                (style.fill_color.g * fa + style.track_color.g * ta) / (fa + ta).max(1.0e-7),
                (style.fill_color.b * fa + style.track_color.b * ta) / (fa + ta).max(1.0e-7),
            ];
            over(
                buf,
                (y as usize * width as usize + x as usize) * 4,
                rgb,
                alpha,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_spinner_sdf(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    rect: Rect,
    style: SpinnerStyle,
    transform: Mat3,
    clip_scissor: Option<Rect>,
    opacity: f32,
) {
    let opacity = clamp01(opacity);
    if !rect_finite(rect)
        || rect.is_empty()
        || opacity <= 0.0
        || !scale.is_finite()
        || scale <= 0.0
        || !buf_valid(buf, width, height)
    {
        return;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let mut style = style;
    style.fill_color = sanitize_color(style.fill_color);
    style.track_color = sanitize_color(style.track_color);
    let sw = finite_nonneg(style.thickness).max(0.5);
    let pad = sw * 2.5 + 2.0;
    let bounds = Rect::new(
        rect.x - pad,
        rect.y - pad,
        rect.width + 2.0 * pad,
        rect.height + 2.0 * pad,
    );
    if !rect_finite(bounds) {
        return;
    }
    let (x0, y0, x1, y1) = pixel_bounds(width, height, scale, bounds, transform, clip_scissor);
    let radius = (rect.width.min(rect.height) * 0.5 - sw * 0.5).max(sw * 0.5);
    let aa = 0.75_f32.max(1.25_f32.min(sw * 0.35));
    let trail_len = std::f32::consts::PI * 1.48;
    for y in y0..y1 {
        for x in x0..x1 {
            let point = inverse.transform_point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let px = point.0 - rect.x - rect.width * 0.5;
            let py = point.1 - rect.y - rect.height * 0.5;
            let dist = px.hypot(py);
            let ring = 1.0 - smoothstep(-aa, aa, (dist - radius).abs() - sw * 0.5);
            let theta = py.atan2(px);
            let travel = (-theta + std::f32::consts::TAU).rem_euclid(std::f32::consts::TAU);
            let angular_aa = aa / radius.max(1.0);
            let trail = 1.0 - smoothstep(trail_len - angular_aa, trail_len + angular_aa, travel);
            let tp = clamp01(1.0 - travel / trail_len);
            let trail_opacity = 0.08 + (0.88 - 0.08) * tp.powf(0.72);
            let mut cov = ring * (0.12 + 0.88 * trail * trail_opacity);
            let hd = (px - radius).hypot(py);
            let head = 1.0 - smoothstep(sw * 0.5 - aa, sw * 0.5 + aa, hd);
            let halo = (1.0 - smoothstep(sw * 0.45, sw * 2.1 + aa, hd)) * 0.24;
            cov = 1.0 - (1.0 - cov) * (1.0 - head);
            cov = 1.0 - (1.0 - cov) * (1.0 - halo);
            let alpha = clamp01(cov) * style.fill_color.a * opacity;
            let lit = head * 0.14;
            over(
                buf,
                (y as usize * width as usize + x as usize) * 4,
                [
                    style.fill_color.r + (1.0 - style.fill_color.r) * lit,
                    style.fill_color.g + (1.0 - style.fill_color.g) * lit,
                    style.fill_color.b + (1.0 - style.fill_color.b) * lit,
                ],
                alpha,
            );
        }
    }
}

fn sample(texture: &Texture, u: f32, v: f32) -> [f32; 4] {
    if texture.width == 0
        || texture.height == 0
        || !buf_valid(&texture.pixels, texture.width, texture.height)
    {
        return [0.0; 4];
    }
    let fx = u.clamp(0.0, 1.0) * texture.width as f32 - 0.5;
    let fy = v.clamp(0.0, 1.0) * texture.height as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let at = |x: i32, y: i32, c: usize| -> f32 {
        let x = x.clamp(0, texture.width as i32 - 1) as usize;
        let y = y.clamp(0, texture.height as i32 - 1) as usize;
        f32::from(texture.pixels[(y * texture.width as usize + x) * 4 + c]) / 255.0
    };
    std::array::from_fn(|c| {
        let a = at(x0, y0, c) * (1.0 - tx) + at(x0 + 1, y0, c) * tx;
        let b = at(x0, y0 + 1, c) * (1.0 - tx) + at(x0 + 1, y0 + 1, c) * tx;
        a * (1.0 - ty) + b * ty
    })
}

#[allow(clippy::too_many_arguments)]
pub fn draw_image_exact(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    rect: Rect,
    texture: &Texture,
    style: ImageStyle,
    transform: Mat3,
    clip_scissor: Option<Rect>,
) {
    let opacity = clamp01(style.opacity);
    if !rect_finite(rect)
        || rect.is_empty()
        || opacity <= 0.0
        || texture.width == 0
        || texture.height == 0
        || !scale.is_finite()
        || scale <= 0.0
        || !buf_valid(buf, width, height)
    {
        return;
    }
    let mut style = style;
    style.opacity = opacity;
    style.tint = sanitize_color(style.tint);
    style.border_color = sanitize_color(style.border_color);
    style.border_width = finite_nonneg(style.border_width);
    style.radius = finite_nonneg(style.radius);
    if !style.saturation.is_finite() {
        style.saturation = 1.0;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let ar = rect.width / rect.height;
    let tr = texture.width as f32 / texture.height.max(1) as f32;
    if !ar.is_finite() || ar <= 0.0 || !tr.is_finite() || tr <= 0.0 {
        return;
    }
    let (su, sv) = match style.fit_mode {
        ImageFitMode::Stretch => (1.0, 1.0),
        ImageFitMode::Cover if tr > ar => (ar / tr, 1.0),
        ImageFitMode::Cover => (1.0, tr / ar),
        ImageFitMode::Contain if tr > ar => (1.0, tr / ar),
        ImageFitMode::Contain => (ar / tr, 1.0),
    };
    if !su.is_finite() || !sv.is_finite() {
        return;
    }
    let (x0, y0, x1, y1) = pixel_bounds(width, height, scale, rect, transform, clip_scissor);
    let ou = (1.0 - su) * 0.5;
    let ov = (1.0 - sv) * 0.5;
    let radius = style.radius.max(0.0).min(rect.width.min(rect.height) * 0.5);
    for y in y0..y1 {
        for x in x0..x1 {
            let point = inverse.transform_point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let lx = point.0 - rect.x;
            let ly = point.1 - rect.y;
            let centered_x = lx - rect.width * 0.5;
            let centered_y = ly - rect.height * 0.5;
            let qx = centered_x.abs() - (rect.width * 0.5 - radius);
            let qy = centered_y.abs() - (rect.height * 0.5 - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let outer = if radius > 0.0 {
                1.0 - smoothstep(-0.85, 0.85, d)
            } else {
                let half_px = 0.5 / scale.max(0.01);
                1.0 - smoothstep(-half_px, half_px, d)
            };
            let u = ou + lx / rect.width * su;
            let v = ov + ly / rect.height * sv;
            let mut t = if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                sample(texture, u, v)
            } else {
                [0.0; 4]
            };
            let mut fill = if style.monochrome_tint {
                let cov = if style.alpha_mask_tint {
                    t[3]
                } else {
                    (t[0] * 0.299 + t[1] * 0.587 + t[2] * 0.114) * t[3]
                };
                [style.tint.r, style.tint.g, style.tint.b, cov * style.tint.a]
            } else {
                if style.saturation != 1.0 {
                    let lum = t[0] * 0.2126 + t[1] * 0.7152 + t[2] * 0.0722;
                    for channel in t.iter_mut().take(3) {
                        *channel = clamp01(lum + (*channel - lum) * style.saturation);
                    }
                }
                [
                    clamp01(t[0] * style.tint.r),
                    clamp01(t[1] * style.tint.g),
                    clamp01(t[2] * style.tint.b),
                    clamp01(t[3] * style.tint.a),
                ]
            };
            if let Some(g) = style.scrim {
                let mut scrim_grad = Gradient4 {
                    stops: g.stops,
                    count: g.count,
                    angle_rad: g.angle_rad,
                };
                scrim_grad.sanitize();
                let dx = scrim_grad.angle_rad.cos();
                let dy = scrim_grad.angle_rad.sin();
                let scrim = gradient_at(
                    &scrim_grad,
                    gradient_pos(lx, ly, rect.width, rect.height, dx, dy),
                );
                let a = clamp01(scrim.a);
                for (c, channel) in fill.iter_mut().take(3).enumerate() {
                    *channel = *channel * (1.0 - a) + scrim_color_component(scrim, c) * a;
                }
            }
            fill[3] *= style.opacity;
            let inner = if style.border_width > 0.0 {
                let ir = (radius - style.border_width).max(0.0);
                let ihw = (rect.width * 0.5 - style.border_width).max(0.0);
                let ihh = (rect.height * 0.5 - style.border_width).max(0.0);
                let qx = centered_x.abs() - (ihw - ir);
                let qy = centered_y.abs() - (ihh - ir);
                1.0 - smoothstep(
                    -0.85,
                    0.85,
                    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - ir,
                )
            } else {
                1.0
            };
            let b = style.border_color;
            let a = b.a * style.opacity + (fill[3] - b.a * style.opacity) * inner;
            let pm = [
                b.r * b.a * style.opacity + (fill[0] * fill[3] - b.r * b.a * style.opacity) * inner,
                b.g * b.a * style.opacity + (fill[1] * fill[3] - b.g * b.a * style.opacity) * inner,
                b.b * b.a * style.opacity + (fill[2] * fill[3] - b.b * b.a * style.opacity) * inner,
            ];
            let rgb = if style.border_width > 0.0 && b.a > 0.0 {
                [
                    pm[0] / a.max(1.0e-7),
                    pm[1] / a.max(1.0e-7),
                    pm[2] / a.max(1.0e-7),
                ]
            } else {
                [fill[0], fill[1], fill[2]]
            };
            over(
                buf,
                (y as usize * width as usize + x as usize) * 4,
                rgb,
                (if style.border_width > 0.0 && b.a > 0.0 {
                    a
                } else {
                    fill[3]
                }) * outer,
            );
        }
    }
}

fn scrim_color_component(color: ColorF, index: usize) -> f32 {
    match index {
        0 => color.r,
        1 => color.g,
        _ => color.b,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_glyph_mask(
    buf: &mut [u8],
    width: u32,
    height: u32,
    dst_x: i32,
    dst_y: i32,
    mask_w: u32,
    mask_h: u32,
    mask_a8: &[u8],
    color_premul: [f32; 4],
    clip_scissor: Option<Rect>,
) {
    if !buf_valid(buf, width, height)
        || mask_w == 0
        || mask_h == 0
        || clip_scissor.is_some_and(|c| !rect_finite(c) || c.is_empty())
    {
        return;
    }
    let dx = i64::from(dst_x);
    let dy = i64::from(dst_y);
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = dx.saturating_add(i64::from(mask_w)).min(i64::from(width));
    let y1 = dy.saturating_add(i64::from(mask_h)).min(i64::from(height));
    for y in y0..y1 {
        for x in x0..x1 {
            let src = (y - dy) as usize * mask_w as usize + (x - dx) as usize;
            let Some(&coverage) = mask_a8.get(src) else {
                continue;
            };
            if clip_scissor.is_some_and(|c| {
                (x as f32) < c.x
                    || (y as f32) < c.y
                    || (x as f32) >= c.right()
                    || (y as f32) >= c.bottom()
            }) {
                continue;
            }
            let a = f32::from(coverage) / 255.0;
            let i = (y as usize * width as usize + x as usize) * 4;
            let alpha = color_premul[3] * a;
            let rgb = [
                color_premul[0] * a / alpha.max(1.0e-7),
                color_premul[1] * a / alpha.max(1.0e-7),
                color_premul[2] * a / alpha.max(1.0e-7),
            ];
            over(buf, i, rgb, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_glyph_mask_transformed(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    glyph_rect: Rect,
    mask_w: u32,
    mask_h: u32,
    mask_a8: &[u8],
    color_premul: [f32; 4],
    transform: Mat3,
    clip_scissor: Option<Rect>,
) {
    if !rect_finite(glyph_rect)
        || glyph_rect.is_empty()
        || mask_w == 0
        || mask_h == 0
        || !scale.is_finite()
        || scale <= 0.0
        || !buf_valid(buf, width, height)
    {
        return;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let pad = 1.0 / scale.max(0.01);
    let bounds = Rect::new(
        glyph_rect.x - pad,
        glyph_rect.y - pad,
        glyph_rect.width + 2.0 * pad,
        glyph_rect.height + 2.0 * pad,
    );
    let (x0, y0, x1, y1) = pixel_bounds(width, height, scale, bounds, transform, clip_scissor);
    let sample_a8 = |sx: i32, sy: i32| -> f32 {
        if sx < 0 || sy < 0 || sx >= mask_w as i32 || sy >= mask_h as i32 {
            return 0.0;
        }
        let idx = sy as usize * mask_w as usize + sx as usize;
        mask_a8.get(idx).map_or(0.0, |v| f32::from(*v) / 255.0)
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let local = inverse.transform_point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let u = (local.0 - glyph_rect.x) / glyph_rect.width;
            let v = (local.1 - glyph_rect.y) / glyph_rect.height;
            if !(-0.05..=1.05).contains(&u) || !(-0.05..=1.05).contains(&v) {
                continue;
            }
            let fx = u * mask_w as f32 - 0.5;
            let fy = v * mask_h as f32 - 0.5;
            let ix = fx.floor() as i32;
            let iy = fy.floor() as i32;
            let tx = fx - ix as f32;
            let ty = fy - iy as f32;
            let a_top = sample_a8(ix, iy) * (1.0 - tx) + sample_a8(ix + 1, iy) * tx;
            let a_bot = sample_a8(ix, iy + 1) * (1.0 - tx) + sample_a8(ix + 1, iy + 1) * tx;
            let a = a_top * (1.0 - ty) + a_bot * ty;
            if a <= 0.0 {
                continue;
            }
            let i = (y as usize * width as usize + x as usize) * 4;
            let alpha = color_premul[3] * a;
            let rgb = [
                color_premul[0] * a / alpha.max(1.0e-7),
                color_premul[1] * a / alpha.max(1.0e-7),
                color_premul[2] * a / alpha.max(1.0e-7),
            ];
            over(buf, i, rgb, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_rgba_blit(
    buf: &mut [u8],
    width: u32,
    height: u32,
    dst_x: i32,
    dst_y: i32,
    src_w: u32,
    src_h: u32,
    src_rgba: &[u8],
    opacity: f32,
    clip_scissor: Option<Rect>,
) {
    let opacity = clamp01(opacity);
    if !buf_valid(buf, width, height)
        || src_w == 0
        || src_h == 0
        || opacity <= 0.0
        || clip_scissor.is_some_and(|c| !rect_finite(c) || c.is_empty())
    {
        return;
    }
    let dx = i64::from(dst_x);
    let dy = i64::from(dst_y);
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = dx.saturating_add(i64::from(src_w)).min(i64::from(width));
    let y1 = dy.saturating_add(i64::from(src_h)).min(i64::from(height));
    for y in y0..y1 {
        let sy = (y - dy) as usize;
        for x in x0..x1 {
            if clip_scissor.is_some_and(|c| {
                (x as f32) < c.x
                    || (y as f32) < c.y
                    || (x as f32) >= c.right()
                    || (y as f32) >= c.bottom()
            }) {
                continue;
            }
            let sx = (x - dx) as usize;
            let si = (sy * src_w as usize + sx) * 4;
            let Some(pixel) = src_rgba.get(si..si + 4) else {
                continue;
            };
            let alpha = f32::from(pixel[3]) / 255.0 * opacity;
            let denom = f32::from(pixel[3]).max(1.0);
            let rgb = [
                f32::from(pixel[0]) / denom,
                f32::from(pixel[1]) / denom,
                f32::from(pixel[2]) / denom,
            ];
            over(
                buf,
                (y as usize * width as usize + x as usize) * 4,
                rgb,
                alpha,
            );
        }
    }
}

pub fn gaussian_blur_rgba(src: &[u8], width: u32, height: u32, radius: f32) -> Vec<u8> {
    if !radius.is_finite()
        || radius <= 0.0
        || width == 0
        || height == 0
        || width > i32::MAX as u32
        || height > i32::MAX as u32
        || !buf_valid(src, width, height)
    {
        return src.to_vec();
    }
    let radius = radius.min(20.0);
    let sigma = (radius * 0.5).max(0.0001);
    let w = width as usize;
    let h = height as usize;
    let len = w.saturating_mul(h).saturating_mul(4).min(src.len());
    let mut horizontal = src[..len].to_vec();
    let mut output = src[..len].to_vec();
    let weights: Vec<(i32, f32)> = (-40..=40)
        .filter(|tap| (*tap as f32).abs() <= radius)
        .map(|tap| {
            (
                tap,
                (-(tap as f32 * tap as f32) / (2.0 * sigma * sigma)).exp(),
            )
        })
        .collect();
    let total: f32 = weights.iter().map(|(_, weight)| *weight).sum();
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut sum = 0.0;
                for (tap, weight) in &weights {
                    let sx = (x as i32 + tap).clamp(0, w as i32 - 1) as usize;
                    let i = (y * w + sx) * 4 + c;
                    if i < len {
                        sum += f32::from(src[i]) * weight;
                    }
                }
                let i = (y * w + x) * 4 + c;
                if i < len {
                    horizontal[i] = (sum / total.max(1.0e-20)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut sum = 0.0;
                for (tap, weight) in &weights {
                    let sy = (y as i32 + tap).clamp(0, h as i32 - 1) as usize;
                    let i = (sy * w + x) * 4 + c;
                    if i < len {
                        sum += f32::from(horizontal[i]) * weight;
                    }
                }
                let i = (y * w + x) * 4 + c;
                if i < len {
                    output[i] = (sum / total.max(1.0e-20)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(w: u32, h: u32) -> Vec<u8> {
        vec![0; w as usize * h as usize * 4]
    }

    #[test]
    fn convex_and_concave_sdf_symmetry() {
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
        let radii = Radii {
            tl: 5.0,
            tr: 5.0,
            br: 5.0,
            bl: 5.0,
        };
        let convex = CornerShapes::default();
        let a = rounded_box_sdf(2.0, 2.0, rect, radii, convex, RectInsets::default());
        let b = rounded_box_sdf(18.0, 2.0, rect, radii, convex, RectInsets::default());
        assert!((a - b).abs() < 0.0001);
        let concave = CornerShapes {
            tl: CornerShape::Concave,
            tr: CornerShape::Concave,
            br: CornerShape::Concave,
            bl: CornerShape::Concave,
        };
        let c = rounded_box_sdf(2.0, 2.0, rect, radii, concave, RectInsets::default());
        let d = rounded_box_sdf(18.0, 2.0, rect, radii, concave, RectInsets::default());
        assert!((c - d).abs() < 0.0001);
    }

    #[test]
    fn cutout_has_zero_alpha_inside_hole() {
        let mut pixels = canvas(20, 20);
        let style = RectStyle {
            fill: FillStyle::Solid(ColorF::rgba(0.0, 0.0, 0.0, 0.5)),
            softness: 4.0,
            cutout: Some(RectCutout {
                rect: Rect::new(0.0, 0.0, 12.0, 12.0),
                radii: Radii::default(),
                corners: CornerShapes::default(),
                insets: RectInsets::default(),
            }),
            ..RectStyle::default()
        };
        draw_rect_sdf(
            &mut pixels,
            20,
            20,
            1.0,
            Rect::new(4.0, 4.0, 12.0, 12.0),
            style,
            Mat3::default(),
            None,
            1.0,
        );
        assert_eq!(pixels[(10 * 20 + 10) * 4 + 3], 0);
    }

    #[test]
    fn ring_progress_endpoints() {
        let mut zero = canvas(32, 32);
        let mut half = canvas(32, 32);
        let mut full = canvas(32, 32);
        let base = RingStyle {
            fill_color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
            track_color: ColorF::rgba(0.0, 0.0, 1.0, 1.0),
            thickness: 4.0,
            progress: 0.0,
            opacity: 1.0,
        };
        let rect = Rect::new(4.0, 4.0, 24.0, 24.0);
        draw_ring_sdf(
            &mut zero,
            32,
            32,
            1.0,
            rect,
            base,
            Mat3::default(),
            None,
            1.0,
        );
        draw_ring_sdf(
            &mut half,
            32,
            32,
            1.0,
            rect,
            RingStyle {
                progress: 0.5,
                ..base
            },
            Mat3::default(),
            None,
            1.0,
        );
        draw_ring_sdf(
            &mut full,
            32,
            32,
            1.0,
            rect,
            RingStyle {
                progress: 1.0,
                ..base
            },
            Mat3::default(),
            None,
            1.0,
        );
        assert!(zero.iter().any(|v| *v > 0));
        assert_ne!(zero, half);
        assert_ne!(half, full);
    }

    #[test]
    fn wave2b_monochrome_icon_tint_reaches_raster() {
        let tex = Texture::new(1, 1, vec![255; 4]).expect("texture");
        let mut pixels = canvas(1, 1);
        let style = ImageStyle {
            monochrome_tint: true,
            tint: ColorF::rgba(0.0, 1.0, 0.0, 1.0),
            saturation: 0.0,
            opacity: 1.0,
            ..ImageStyle::default()
        };
        draw_image_exact(
            &mut pixels,
            1,
            1,
            1.0,
            Rect::new(0.0, 0.0, 1.0, 1.0),
            &tex,
            style,
            Mat3::default(),
            None,
        );
        assert_eq!(&pixels[..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn image_cover_crops_wide_source() {
        let tex = Texture::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]);
        assert!(tex.is_some());
        let Some(tex) = tex else { return };
        let mut pixels = canvas(1, 1);
        let style = ImageStyle {
            fit_mode: ImageFitMode::Cover,
            tint: ColorF::rgba(1.0, 1.0, 1.0, 1.0),
            saturation: 1.0,
            opacity: 1.0,
            ..ImageStyle::default()
        };
        draw_image_exact(
            &mut pixels,
            1,
            1,
            1.0,
            Rect::new(0.0, 0.0, 1.0, 1.0),
            &tex,
            style,
            Mat3::default(),
            None,
        );
        assert_eq!(pixels[3], 255);
    }

    #[test]
    fn gaussian_radius_zero_is_identity() {
        let source = vec![0, 20, 30, 40, 90, 80, 70, 60];
        assert_eq!(gaussian_blur_rgba(&source, 2, 1, 0.0), source);
        assert_eq!(gaussian_blur_rgba(&source, 2, 1, f32::NAN), source);
    }

    #[test]
    fn nan_gradient_stops_and_nan_clip_scissor_behave_deterministically() {
        let mut pixels = canvas(8, 8);
        let style = RectStyle {
            fill: FillStyle::LinearGradient(Gradient4 {
                stops: [
                    GradientStop {
                        color: ColorF::rgba(1.0, 0.0, 0.0, 1.0),
                        position: f32::NAN,
                    },
                    GradientStop {
                        color: ColorF::rgba(0.0, 0.0, 1.0, 1.0),
                        position: f32::NAN,
                    },
                    GradientStop::default(),
                    GradientStop::default(),
                ],
                count: 2,
                angle_rad: f32::NAN,
            }),
            radii: Radii::uniform(f32::NAN),
            ..RectStyle::default()
        };
        draw_rect_sdf(
            &mut pixels,
            8,
            8,
            1.0,
            Rect::new(0.0, 0.0, 8.0, 8.0),
            style,
            Mat3::identity(),
            None,
            1.0,
        );
        assert_eq!(pixels[(4 * 8 + 4) * 4 + 3], 255);
        assert_eq!(pixels[(4 * 8 + 4) * 4 + 2], 255);

        let mut clip_buf = canvas(8, 8);
        let nan_clip = Some(Rect::new(0.0, 0.0, f32::NAN, f32::NAN));
        draw_glyph_mask(
            &mut clip_buf,
            8,
            8,
            0,
            0,
            4,
            4,
            &[255; 16],
            [1.0; 4],
            nan_clip,
        );
        draw_rgba_blit(&mut clip_buf, 8, 8, 0, 0, 4, 4, &[255; 64], 1.0, nan_clip);
        assert!(clip_buf.iter().all(|&b| b == 0));

        let mut border_buf = canvas(12, 12);
        draw_rect_sdf(
            &mut border_buf,
            12,
            12,
            1.0,
            Rect::new(1.0, 1.0, 10.0, 10.0),
            RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(1.0, 0.0, 0.0, f32::NAN)),
                border_color: ColorF::rgba(0.0, 1.0, 0.0, 1.0),
                border_width: 2.0,
                ..RectStyle::default()
            },
            Mat3::identity(),
            None,
            1.0,
        );
        assert!(border_buf[(12 + 5) * 4 + 1] > 200);
        assert_eq!(border_buf[(6 * 12 + 6) * 4 + 3], 0);

        let mut ring_buf = canvas(20, 20);
        draw_ring_sdf(
            &mut ring_buf,
            20,
            20,
            1.0,
            Rect::new(2.0, 2.0, 16.0, 16.0),
            RingStyle {
                fill_color: ColorF::rgba(1.0, 0.0, 0.0, f32::NAN),
                track_color: ColorF::rgba(0.0, 0.0, 1.0, 1.0),
                thickness: 3.0,
                progress: 0.5,
                opacity: 1.0,
            },
            Mat3::identity(),
            None,
            1.0,
        );
        assert!(ring_buf
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[2] > 200 && px[3] > 200));

        let short = vec![1, 2, 3, 4];
        assert_eq!(gaussian_blur_rgba(&short, 3_000_000_000, 1, 2.0), short);

        let tex = Texture::new(2, 2, vec![255; 16]).expect("tex");
        let mut extreme_img = canvas(8, 8);
        draw_image_exact(
            &mut extreme_img,
            8,
            8,
            1.0,
            Rect::new(0.0, 0.0, 1.0e38, 1.0e-10),
            &tex,
            ImageStyle {
                fit_mode: ImageFitMode::Contain,
                ..ImageStyle::default()
            },
            Mat3::identity(),
            None,
        );
        assert!(extreme_img.iter().all(|&b| b == 0));
    }
}
