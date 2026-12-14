use std::borrow::Cow;
use std::ffi::c_void;

use crate::backend::paint_scene::{scene_commands_to_paint_scene, with_exact_text};
use crate::core::styles::{
    ColorF, CornerShape, CornerShapes, FillStyle, Gradient4, ImageFitMode, ImageStyle, Mat3, Radii,
    RectCutout, RectInsets, RectStyle, RingStyle, SpinnerStyle,
};
use crate::core::{Rect, Texture};
use crate::scene::graph::{
    GlyphPayload, PaintOp, PaintScene, TextAlign, TextBaselineMode, TextPayload, TextWrap,
};
use crate::scene::{Scene, SurfaceTransition};
use crate::text::exact::{RasterizedRun, TextSpec};

use super::atlas::{
    rgba_text_fingerprint, texture_fingerprint, AlphaEntry, AlphaEntryKey, AtlasStats,
    GpuResourceCache, IconAtlasKey, TextAtlasKey, ALPHA_ATLAS_SIZE,
};
use super::loader::{
    GLint, GLsizei, GLuint, GlesApi, GL_ALPHA, GL_BLEND, GL_CLAMP_TO_EDGE, GL_COLOR_ATTACHMENT0,
    GL_COLOR_BUFFER_BIT, GL_CONSTANT_COLOR, GL_FLOAT, GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE,
    GL_LINEAR, GL_NEAREST, GL_NO_ERROR, GL_ONE, GL_ONE_MINUS_CONSTANT_COLOR,
    GL_ONE_MINUS_SRC_ALPHA, GL_RGBA, GL_SCISSOR_TEST, GL_TEXTURE0, GL_TEXTURE_2D,
    GL_TEXTURE_MAG_FILTER, GL_TEXTURE_MIN_FILTER, GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T,
    GL_TRIANGLE_STRIP, GL_UNPACK_ALIGNMENT, GL_UNSIGNED_BYTE, GL_ZERO,
};
use super::shaders::ShaderSet;
use super::GpuRenderError;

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

fn quantize_64(v: f32) -> i32 {
    if v.is_finite() {
        (v * 64.0).round() as i32
    } else {
        0
    }
}

fn pack_color_u32(color: ColorF) -> u32 {
    let r = (clamp01(color.r) * 255.0).round() as u32;
    let g = (clamp01(color.g) * 255.0).round() as u32;
    let b = (clamp01(color.b) * 255.0).round() as u32;
    let a = (clamp01(color.a) * 255.0).round() as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

fn concave_vec(corners: CornerShapes) -> [f32; 4] {
    [
        if corners.tl == CornerShape::Concave {
            1.0
        } else {
            0.0
        },
        if corners.tr == CornerShape::Concave {
            1.0
        } else {
            0.0
        },
        if corners.br == CornerShape::Concave {
            1.0
        } else {
            0.0
        },
        if corners.bl == CornerShape::Concave {
            1.0
        } else {
            0.0
        },
    ]
}

pub fn logical_to_ndc(lx: f32, ly: f32, scale: f32, vw: u32, vh: u32) -> (f32, f32) {
    let x = (lx * scale / vw.max(1) as f32) * 2.0 - 1.0;
    let y = 1.0 - (ly * scale / vh.max(1) as f32) * 2.0;
    (x, y)
}

pub fn pixel_to_ndc(px: f32, py: f32, vw: u32, vh: u32) -> (f32, f32) {
    let x = (px / vw.max(1) as f32) * 2.0 - 1.0;
    let y = 1.0 - (py / vh.max(1) as f32) * 2.0;
    (x, y)
}

pub fn compute_gl_scissor(clip: Rect, scale: f32, vw: u32, vh: u32) -> (i32, i32, i32, i32) {
    if !rect_finite(clip) || !scale.is_finite() || scale <= 0.0 || clip.is_empty() {
        return (0, 0, 0, 0);
    }
    let vw_i = vw.min(i32::MAX as u32) as i32;
    let vh_i = vh.min(i32::MAX as u32) as i32;
    let x0 = (clip.x * scale).floor().clamp(0.0, vw_i as f32) as i32;
    let y0 = (clip.y * scale).floor().clamp(0.0, vh_i as f32) as i32;
    let x1 = (clip.right() * scale).ceil().clamp(0.0, vw_i as f32) as i32;
    let y1 = (clip.bottom() * scale).ceil().clamp(0.0, vh_i as f32) as i32;
    let gl_y = vh_i.saturating_sub(y1);
    (x0, gl_y, (x1 - x0).max(0), (y1 - y0).max(0))
}

pub fn transition_dest_rect(
    vw: u32,
    vh: u32,
    scale: f32,
    transition: &SurfaceTransition,
) -> (f32, f32, f32, f32) {
    let sx = if transition.scale_x.is_finite() {
        transition.scale_x.clamp(0.05, 4.0)
    } else {
        1.0
    };
    let sy = if transition.scale_y.is_finite() {
        transition.scale_y.clamp(0.05, 4.0)
    } else {
        1.0
    };
    let pivot_x = if transition.pivot_x.is_finite() {
        transition.pivot_x
    } else {
        0.0
    };
    let pivot_y = if transition.pivot_y.is_finite() {
        transition.pivot_y
    } else {
        0.0
    };
    let translate_x = if transition.translate_x.is_finite() {
        transition.translate_x
    } else {
        0.0
    };
    let translate_y = if transition.translate_y.is_finite() {
        transition.translate_y
    } else {
        0.0
    };
    let px = pivot_x * scale;
    let py = pivot_y * scale;
    let tx = translate_x * scale + px * (1.0 - sx);
    let ty = translate_y * scale + py * (1.0 - sy);
    (tx, ty, vw as f32 * sx, vh as f32 * sy)
}

fn resolve_scene_paint(scene: &Scene, scale: f32) -> Result<Cow<'_, PaintScene>, GpuRenderError> {
    if let Some(paint) = scene.paint_scene.as_ref() {
        return Ok(Cow::Borrowed(paint));
    }
    scene_commands_to_paint_scene(scene, scale)
        .map(Cow::Owned)
        .ok_or(GpuRenderError::InvalidDimensions)
}

fn transformed_quad_vertices(
    bounds: Rect,
    local_origin: (f32, f32),
    transform: Mat3,
    scale: f32,
    vw: u32,
    vh: u32,
) -> [f32; 16] {
    let pts = [
        (bounds.x, bounds.y),
        (bounds.right(), bounds.y),
        (bounds.x, bounds.bottom()),
        (bounds.right(), bounds.bottom()),
    ];
    let mut out = [0.0f32; 16];
    for (i, (cx, cy)) in pts.iter().enumerate() {
        let (gx, gy) = transform.transform_point(*cx, *cy);
        let (nx, ny) = logical_to_ndc(gx, gy, scale, vw, vh);
        out[i * 4] = nx;
        out[i * 4 + 1] = ny;
        out[i * 4 + 2] = *cx - local_origin.0;
        out[i * 4 + 3] = *cy - local_origin.1;
    }
    out
}

fn pixel_uv_quad_vertices(
    dst_x: f32,
    dst_y: f32,
    w: f32,
    h: f32,
    uv: [f32; 4],
    vw: u32,
    vh: u32,
) -> [f32; 16] {
    let (x0, y0) = pixel_to_ndc(dst_x, dst_y, vw, vh);
    let (x1, y1) = pixel_to_ndc(dst_x + w, dst_y + h, vw, vh);
    [
        x0, y0, uv[0], uv[1], x1, y0, uv[2], uv[1], x0, y1, uv[0], uv[3], x1, y1, uv[2], uv[3],
    ]
}

fn transformed_uv_quad_vertices(
    rect: Rect,
    uv: [f32; 4],
    transform: Mat3,
    scale: f32,
    vw: u32,
    vh: u32,
) -> [f32; 16] {
    let pts = [
        (rect.x, rect.y, uv[0], uv[1]),
        (rect.right(), rect.y, uv[2], uv[1]),
        (rect.x, rect.bottom(), uv[0], uv[3]),
        (rect.right(), rect.bottom(), uv[2], uv[3]),
    ];
    let mut out = [0.0f32; 16];
    for (i, (cx, cy, u, v)) in pts.iter().enumerate() {
        let (gx, gy) = transform.transform_point(*cx, *cy);
        let (nx, ny) = logical_to_ndc(gx, gy, scale, vw, vh);
        out[i * 4] = nx;
        out[i * 4 + 1] = ny;
        out[i * 4 + 2] = *u;
        out[i * 4 + 3] = *v;
    }
    out
}

struct GpuRoundedClip {
    rect: Rect,
    radius: f32,
    scissor: Rect,
    x0: u32,
    y0: u32,
    rw: u32,
    rh: u32,
    fbo: GLuint,
    tex: GLuint,
}

pub struct GlesPaintRenderer {
    gl: GlesApi,
    shaders: ShaderSet,
    cache: GpuResourceCache,
}

impl GlesPaintRenderer {
    pub fn new(gl: GlesApi) -> Result<Self, GpuRenderError> {
        let mut shaders = ShaderSet::compile(&gl)?;
        let cache = GpuResourceCache::new(&gl);
        if cache.alpha_texture() == 0 {
            shaders.destroy(&gl);
            return Err(GpuRenderError::UnsupportedOp("Alpha atlas allocation"));
        }
        Ok(Self { gl, shaders, cache })
    }

    pub fn gl(&self) -> &GlesApi {
        &self.gl
    }

    pub fn stats(&self) -> AtlasStats {
        self.cache.stats()
    }

    pub fn has_idle_trim_work(&self) -> bool {
        self.cache.has_large_rgba(512 * 1024)
    }

    pub fn trim_idle_caches(&mut self) -> usize {
        self.cache.trim_large_rgba(&self.gl, 512 * 1024)
    }

    pub fn destroy(&mut self) {
        self.cache.destroy(&self.gl);
        self.shaders.destroy(&self.gl);
    }

    pub fn render(
        &mut self,
        scene: &PaintScene,
        viewport_w: u32,
        viewport_h: u32,
        scale: f32,
    ) -> Result<(), GpuRenderError> {
        self.render_paint_into_fbo(scene, 0, viewport_w, viewport_h, scale, true)
    }

    pub fn render_scene(
        &mut self,
        scene: &Scene,
        viewport_w: u32,
        viewport_h: u32,
        scale: f32,
    ) -> Result<(), GpuRenderError> {
        if !scale.is_finite()
            || scale <= 0.0
            || viewport_w == 0
            || viewport_h == 0
            || viewport_w > i32::MAX as u32
            || viewport_h > i32::MAX as u32
        {
            return Err(GpuRenderError::InvalidDimensions);
        }
        let scale = scale.clamp(0.01, 16.0);
        let active_transition = scene.transition.as_ref().filter(|t| !t.is_identity());
        let Some(transition) = active_transition else {
            let paint = resolve_scene_paint(scene, scale)?;
            return self.render_paint_into_fbo(&paint, 0, viewport_w, viewport_h, scale, true);
        };

        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
            (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
            (self.gl.disable)(GL_SCISSOR_TEST);
            (self.gl.clear_color)(0.0, 0.0, 0.0, 0.0);
            (self.gl.clear)(GL_COLOR_BUFFER_BIT);
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        }

        let clip = if let Some(mask) = transition.clip_rect.filter(|m| rect_finite(*m)) {
            let viewport = Rect::new(
                0.0,
                0.0,
                viewport_w as f32 / scale,
                viewport_h as f32 / scale,
            );
            let Some((outer, insets)) =
                crate::backend::transition_clip_geometry(viewport, mask, scale)
            else {
                return Ok(());
            };
            Some((mask, outer, insets))
        } else {
            None
        };
        let prev_alpha = clamp01(transition.crossfade_alpha);
        if prev_alpha > 0.001 {
            if let Some(prev_pm) = transition
                .crossfade_from
                .as_ref()
                .filter(|pm| pm.width() == viewport_w && pm.height() == viewport_h)
            {
                self.draw_transient_rgba_pixmap(
                    prev_pm,
                    0.0,
                    0.0,
                    viewport_w as f32,
                    viewport_h as f32,
                    prev_alpha,
                    false,
                    viewport_w,
                    viewport_h,
                )?;
            } else if let Some(prev_scene) = transition.crossfade_from_scene.as_ref() {
                let prev_paint = resolve_scene_paint(prev_scene, scale)?;
                if prev_alpha >= 0.999 {
                    self.render_paint_into_fbo(
                        &prev_paint,
                        0,
                        viewport_w,
                        viewport_h,
                        scale,
                        false,
                    )?;
                } else {
                    let Some((fbo, tex)) = self.create_offscreen_fbo(viewport_w, viewport_h, false)
                    else {
                        unsafe {
                            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        }
                        return Err(GpuRenderError::UnsupportedOp("SurfaceTransition"));
                    };
                    let res = self.render_paint_into_fbo(
                        &prev_paint,
                        fbo,
                        viewport_w,
                        viewport_h,
                        scale,
                        true,
                    );
                    unsafe {
                        (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
                        (self.gl.disable)(GL_SCISSOR_TEST);
                        (self.gl.enable)(GL_BLEND);
                        (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                    }
                    if res.is_ok() {
                        let verts = pixel_uv_quad_vertices(
                            0.0,
                            0.0,
                            viewport_w as f32,
                            viewport_h as f32,
                            [0.0, 1.0, 1.0, 0.0],
                            viewport_w,
                            viewport_h,
                        );
                        self.draw_textured_glyph(
                            tex,
                            &verts,
                            [1.0, 1.0, 1.0, prev_alpha],
                            true,
                            false,
                        );
                    }
                    self.destroy_offscreen_fbo(fbo, tex);
                    res?;
                }
            }
        }

        let opacity = clamp01(transition.opacity);
        if opacity > 0.001 {
            let (dx, dy, dw, dh) = transition_dest_rect(viewport_w, viewport_h, scale, transition);
            if let Some(frame) = transition
                .cached_frame
                .as_ref()
                .filter(|pm| pm.width() == viewport_w && pm.height() == viewport_h)
            {
                self.draw_transient_rgba_pixmap(
                    frame, dx, dy, dw, dh, opacity, true, viewport_w, viewport_h,
                )?;
            } else {
                let paint = resolve_scene_paint(transition.source_scene(scene), scale)?;
                let mut direct_done = false;
                if transition.reveal.is_none() && paint.ops.len() == 1 {
                    let dst_rect = Rect::new(dx / scale, dy / scale, dw / scale, dh / scale);
                    match &paint.ops[0] {
                        PaintOp::Image {
                            rect,
                            texture,
                            style,
                            transform,
                        } if *transform == Mat3::identity()
                            && rect.x.abs() < 0.01
                            && rect.y.abs() < 0.01
                            && (rect.width - paint.width as f32).abs() < 1.0
                            && (rect.height - paint.height as f32).abs() < 1.0 =>
                        {
                            let mut adjusted = *style;
                            adjusted.opacity = clamp01(clamp01(adjusted.opacity) * opacity);
                            if adjusted.opacity > 0.0 {
                                unsafe {
                                    (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                                    (self.gl.viewport)(
                                        0,
                                        0,
                                        viewport_w as GLsizei,
                                        viewport_h as GLsizei,
                                    );
                                    (self.gl.disable)(GL_SCISSOR_TEST);
                                    (self.gl.enable)(GL_BLEND);
                                    (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                                }
                                self.draw_image(
                                    dst_rect,
                                    texture,
                                    adjusted,
                                    Mat3::identity(),
                                    scale,
                                    viewport_w,
                                    viewport_h,
                                )?;
                            }
                            direct_done = true;
                        }
                        PaintOp::Rect {
                            rect,
                            style,
                            transform,
                        } if *transform == Mat3::identity()
                            && rect.x.abs() < 0.01
                            && rect.y.abs() < 0.01
                            && (rect.width - paint.width as f32).abs() < 1.0
                            && (rect.height - paint.height as f32).abs() < 1.0 =>
                        {
                            unsafe {
                                (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                                (self.gl.viewport)(
                                    0,
                                    0,
                                    viewport_w as GLsizei,
                                    viewport_h as GLsizei,
                                );
                                (self.gl.disable)(GL_SCISSOR_TEST);
                                (self.gl.enable)(GL_BLEND);
                                (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                            }
                            self.draw_rect(
                                dst_rect,
                                *style,
                                Mat3::identity(),
                                opacity,
                                scale,
                                viewport_w,
                                viewport_h,
                            );
                            direct_done = true;
                        }
                        _ => {}
                    }
                }
                if !direct_done {
                    let Some((fbo, tex)) = self.create_offscreen_fbo(viewport_w, viewport_h, true)
                    else {
                        unsafe {
                            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        }
                        return Err(GpuRenderError::UnsupportedOp("SurfaceTransition"));
                    };
                    let res = self
                        .render_paint_into_fbo(&paint, fbo, viewport_w, viewport_h, scale, true);
                    unsafe {
                        (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
                        (self.gl.disable)(GL_SCISSOR_TEST);
                        (self.gl.enable)(GL_BLEND);
                        (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                    }
                    let res = res.and_then(|()| {
                        let verts = pixel_uv_quad_vertices(
                            dx,
                            dy,
                            dw,
                            dh,
                            [0.0, 1.0, 1.0, 0.0],
                            viewport_w,
                            viewport_h,
                        );
                        let reveal = if let Some(mask) = &transition.reveal {
                            self.upload_image(&mask.thresholds)?
                                .map(|id| (id, mask.edges()))
                        } else {
                            None
                        };
                        self.draw_textured_quad(
                            tex,
                            &verts,
                            [1.0, 1.0, 1.0, opacity],
                            true,
                            true,
                            reveal,
                        );
                        Ok(())
                    });
                    self.destroy_offscreen_fbo(fbo, tex);
                    res?;
                }
            }
        }
        if let Some((mask, outer, insets)) = clip {
            let radii = Radii {
                tl: finite_nonneg(transition.clip_radii[0]),
                tr: finite_nonneg(transition.clip_radii[1]),
                br: finite_nonneg(transition.clip_radii[2]),
                bl: finite_nonneg(transition.clip_radii[3]),
            };
            unsafe {
                (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
                (self.gl.disable)(GL_SCISSOR_TEST);
                (self.gl.enable)(GL_BLEND);
                (self.gl.blend_func)(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA);
            }
            self.draw_rect(
                outer,
                RectStyle {
                    fill: FillStyle::Inverted(ColorF::white()),
                    radii,
                    insets,
                    ..RectStyle::default()
                },
                Mat3::identity(),
                1.0,
                scale,
                viewport_w,
                viewport_h,
            );
            let clip_border_width = finite_nonneg(transition.clip_border_width);
            if let Some(bc) = transition.clip_border_color {
                if clip_border_width > 0.0
                    && clamp01(bc.a) > 0.001
                    && !mask.is_empty()
                    && opacity > 0.001
                {
                    unsafe {
                        (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                    }
                    self.draw_rect(
                        mask,
                        RectStyle {
                            fill: FillStyle::None,
                            border_color: bc,
                            border_width: clip_border_width,
                            radii,
                            ..RectStyle::default()
                        },
                        Mat3::identity(),
                        opacity,
                        scale,
                        viewport_w,
                        viewport_h,
                    );
                }
            }
            unsafe {
                (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
            }
        }
        Ok(())
    }

    fn render_paint_into_fbo(
        &mut self,
        scene: &PaintScene,
        target_fbo: GLuint,
        viewport_w: u32,
        viewport_h: u32,
        scale: f32,
        clear: bool,
    ) -> Result<(), GpuRenderError> {
        if !scale.is_finite()
            || scale <= 0.0
            || viewport_w == 0
            || viewport_h == 0
            || viewport_w > i32::MAX as u32
            || viewport_h > i32::MAX as u32
        {
            return Err(GpuRenderError::InvalidDimensions);
        }
        let scale = scale.clamp(0.01, 16.0);
        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
            (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
            (self.gl.disable)(GL_SCISSOR_TEST);
            if clear {
                (self.gl.clear_color)(0.0, 0.0, 0.0, 0.0);
                (self.gl.clear)(GL_COLOR_BUFFER_BIT);
            }
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        }

        let mut clip_stack: Vec<Rect> = Vec::new();
        let mut rounded_stack: Vec<Option<GpuRoundedClip>> = Vec::new();
        let mut opacity_stack: Vec<f32> = vec![1.0];
        let mut scissor_empty = false;

        let result = scene.ops.iter().try_for_each(|op| {
            let active_clip = clip_stack.last().copied();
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
                    scissor_empty = self.apply_scissor(Some(next), scale, viewport_w, viewport_h);
                    let eff_radius = if radius.is_finite()
                        && *radius > 0.0
                        && rect_finite(*rect)
                        && !rect.is_empty()
                    {
                        let max_r = (rect.width.min(rect.height) * 0.5).max(0.0);
                        radius.clamp(0.0, max_r)
                    } else {
                        0.0
                    };
                    let rounded_layer = if eff_radius > 0.0 && !scissor_empty {
                        self.begin_rounded_clip(
                            *rect, eff_radius, next, target_fbo, scale, viewport_w, viewport_h,
                        )?
                    } else {
                        None
                    };
                    rounded_stack.push(rounded_layer);
                }
                PaintOp::PopClip => {
                    clip_stack.pop();
                    if let Some(Some(layer)) = rounded_stack.pop() {
                        self.finish_rounded_clip(layer, target_fbo, scale, viewport_w, viewport_h);
                    }
                    scissor_empty = self.apply_scissor(
                        clip_stack.last().copied(),
                        scale,
                        viewport_w,
                        viewport_h,
                    );
                }
                PaintOp::PushOpacity(value) => {
                    opacity_stack.push(clamp01(active_opacity * clamp01(*value)));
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
                    if !scissor_empty && active_opacity > 0.0 {
                        self.draw_rect(
                            *rect,
                            *style,
                            *transform,
                            active_opacity,
                            scale,
                            viewport_w,
                            viewport_h,
                        );
                    }
                }
                PaintOp::Ring {
                    rect,
                    style,
                    transform,
                } => {
                    let ring_opacity = clamp01(active_opacity * clamp01(style.opacity));
                    if !scissor_empty && ring_opacity > 0.0 {
                        self.draw_ring(
                            *rect,
                            *style,
                            *transform,
                            ring_opacity,
                            scale,
                            viewport_w,
                            viewport_h,
                        );
                    }
                }
                PaintOp::Spinner {
                    rect,
                    style,
                    transform,
                } => {
                    let spinner_opacity = clamp01(active_opacity * clamp01(style.opacity));
                    if !scissor_empty && spinner_opacity > 0.0 {
                        self.draw_spinner(
                            *rect,
                            *style,
                            *transform,
                            spinner_opacity,
                            scale,
                            viewport_w,
                            viewport_h,
                        );
                    }
                }
                PaintOp::Image {
                    rect,
                    texture,
                    style,
                    transform,
                } => {
                    let mut adjusted = *style;
                    adjusted.opacity = clamp01(clamp01(adjusted.opacity) * active_opacity);
                    if !scissor_empty && adjusted.opacity > 0.0 {
                        self.draw_image(
                            *rect, texture, adjusted, *transform, scale, viewport_w, viewport_h,
                        )?;
                    }
                }
                PaintOp::Text {
                    rect,
                    payload,
                    transform,
                } => {
                    if !scissor_empty && active_opacity > 0.0 {
                        self.draw_text(
                            *rect,
                            payload,
                            *transform,
                            active_opacity,
                            scale,
                            viewport_w,
                            viewport_h,
                        )?;
                    }
                }
                PaintOp::Glyph {
                    rect,
                    payload,
                    transform,
                } => {
                    if !scissor_empty && active_opacity > 0.0 {
                        self.draw_glyph(
                            *rect,
                            payload,
                            *transform,
                            active_opacity,
                            scale,
                            viewport_w,
                            viewport_h,
                        )?;
                    }
                }
                PaintOp::BlurRegion { rect, radius } => {
                    if !scissor_empty && active_opacity > 0.0 && radius.is_finite() && *radius > 0.0
                    {
                        self.draw_blur_region(
                            *rect,
                            *radius,
                            active_clip,
                            active_opacity,
                            target_fbo,
                            scale,
                            viewport_w,
                            viewport_h,
                        )?;
                    }
                }
            }
            Ok(())
        });
        if let Err(err) = result {
            for layer in rounded_stack.into_iter().flatten() {
                self.destroy_offscreen_fbo(layer.fbo, layer.tex);
            }
            unsafe {
                (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
                (self.gl.viewport)(0, 0, viewport_w as GLsizei, viewport_h as GLsizei);
                (self.gl.disable)(GL_SCISSOR_TEST);
                (self.gl.enable)(GL_BLEND);
                (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
            }
            return Err(err);
        }

        while let Some(entry) = rounded_stack.pop() {
            if let Some(layer) = entry {
                self.finish_rounded_clip(layer, target_fbo, scale, viewport_w, viewport_h);
            }
        }

        unsafe {
            (self.gl.disable)(GL_SCISSOR_TEST);
        }
        Ok(())
    }

    fn apply_scissor(&self, clip: Option<Rect>, scale: f32, vw: u32, vh: u32) -> bool {
        match clip {
            Some(c) => {
                let (x, y, w, h) = compute_gl_scissor(c, scale, vw, vh);
                unsafe {
                    (self.gl.enable)(GL_SCISSOR_TEST);
                    (self.gl.scissor)(x, y, w, h);
                }
                w <= 0 || h <= 0
            }
            None => {
                unsafe {
                    (self.gl.disable)(GL_SCISSOR_TEST);
                }
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_rounded_clip(
        &self,
        rect: Rect,
        radius: f32,
        scissor: Rect,
        target_fbo: GLuint,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<Option<GpuRoundedClip>, GpuRenderError> {
        let x0 = (scissor.x * scale).floor().clamp(0.0, vw as f32) as u32;
        let y0 = (scissor.y * scale).floor().clamp(0.0, vh as f32) as u32;
        let x1 = (scissor.right() * scale).ceil().clamp(0.0, vw as f32) as u32;
        let y1 = (scissor.bottom() * scale).ceil().clamp(0.0, vh as f32) as u32;
        let rw = x1.saturating_sub(x0);
        let rh = y1.saturating_sub(y0);
        if rw == 0 || rh == 0 {
            return Ok(None);
        }
        let (fbo, tex) = self
            .create_offscreen_fbo(rw, rh, false)
            .ok_or(GpuRenderError::UnsupportedOp("RoundedClip"))?;
        let gl_x = x0 as GLint;
        let gl_y = vh.saturating_sub(y1) as GLint;
        if let Err(err) = self.copy_framebuffer(target_fbo, tex, gl_x, gl_y, rw, rh) {
            self.destroy_offscreen_fbo(fbo, tex);
            return Err(err);
        }
        Ok(Some(GpuRoundedClip {
            rect,
            radius,
            scissor,
            x0,
            y0,
            rw,
            rh,
            fbo,
            tex,
        }))
    }

    fn finish_rounded_clip(
        &self,
        layer: GpuRoundedClip,
        target_fbo: GLuint,
        scale: f32,
        vw: u32,
        vh: u32,
    ) {
        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
            (self.gl.viewport)(0, 0, vw as GLsizei, vh as GLsizei);
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA);
        }
        self.apply_scissor(Some(layer.scissor), scale, vw, vh);
        self.draw_rect(
            layer.rect,
            RectStyle {
                fill: FillStyle::Inverted(ColorF::white()),
                radii: Radii::uniform(layer.radius),
                ..RectStyle::default()
            },
            Mat3::identity(),
            1.0,
            scale,
            vw,
            vh,
        );

        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, layer.fbo);
            (self.gl.viewport)(0, 0, layer.rw as GLsizei, layer.rh as GLsizei);
            (self.gl.disable)(GL_SCISSOR_TEST);
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA);
        }
        let local_rect = Rect::new(
            layer.rect.x - layer.x0 as f32 / scale,
            layer.rect.y - layer.y0 as f32 / scale,
            layer.rect.width,
            layer.rect.height,
        );
        self.draw_rect(
            local_rect,
            RectStyle {
                fill: FillStyle::Solid(ColorF::white()),
                radii: Radii::uniform(layer.radius),
                ..RectStyle::default()
            },
            Mat3::identity(),
            1.0,
            scale,
            layer.rw,
            layer.rh,
        );

        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
            (self.gl.viewport)(0, 0, vw as GLsizei, vh as GLsizei);
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ONE, GL_ONE);
        }
        self.apply_scissor(Some(layer.scissor), scale, vw, vh);
        let verts = pixel_uv_quad_vertices(
            layer.x0 as f32,
            layer.y0 as f32,
            layer.rw as f32,
            layer.rh as f32,
            [0.0, 1.0, 1.0, 0.0],
            vw,
            vh,
        );
        self.draw_textured_glyph(layer.tex, &verts, [1.0, 1.0, 1.0, 1.0], true, false);
        unsafe {
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
            (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        }
        self.destroy_offscreen_fbo(layer.fbo, layer.tex);
    }

    fn draw_quad(&self, a_pos: GLint, a_local: GLint, verts: &[f32; 16]) {
        if a_pos < 0 || a_local < 0 {
            return;
        }
        let stride = (4 * std::mem::size_of::<f32>()) as GLsizei;
        let ptr = verts.as_ptr();
        unsafe {
            (self.gl.enable_vertex_attrib_array)(a_pos as GLuint);
            (self.gl.enable_vertex_attrib_array)(a_local as GLuint);
            (self.gl.vertex_attrib_pointer)(
                a_pos as GLuint,
                2,
                GL_FLOAT,
                0,
                stride,
                ptr.cast::<c_void>(),
            );
            (self.gl.vertex_attrib_pointer)(
                a_local as GLuint,
                2,
                GL_FLOAT,
                0,
                stride,
                ptr.add(2).cast::<c_void>(),
            );
            (self.gl.draw_arrays)(GL_TRIANGLE_STRIP, 0, 4);
            (self.gl.disable_vertex_attrib_array)(a_pos as GLuint);
            (self.gl.disable_vertex_attrib_array)(a_local as GLuint);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rect(
        &self,
        rect: Rect,
        style: RectStyle,
        transform: Mat3,
        opacity: f32,
        scale: f32,
        vw: u32,
        vh: u32,
    ) {
        let opacity = clamp01(opacity);
        if !rect_finite(rect) || rect.is_empty() || opacity <= 0.0 || transform.inverse().is_none()
        {
            return;
        }
        let mut style = style;
        style.border_width = finite_nonneg(style.border_width);
        style.softness = finite_nonneg(style.softness);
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
        let pad = (style.border_width + style.softness + 2.0).max(2.0);
        let bounds = Rect::new(
            rect.x - pad,
            rect.y - pad,
            rect.width + 2.0 * pad,
            rect.height + 2.0 * pad,
        );
        if !rect_finite(bounds) {
            return;
        }
        let verts = transformed_quad_vertices(bounds, (rect.x, rect.y), transform, scale, vw, vh);
        let p = &self.shaders.rect;
        let concave = concave_vec(style.corners);
        let is_concave = if concave.iter().any(|v| *v > 0.5) {
            1.0
        } else {
            0.0
        };
        let (fill_mode, fill_color, grad) = match style.fill {
            FillStyle::None => (0, ColorF::transparent(), None),
            FillStyle::Solid(c) => (1, sanitize_color(c), None),
            FillStyle::LinearGradient(mut g) => {
                g.sanitize();
                (2, ColorF::transparent(), Some(g))
            }
            FillStyle::Inverted(c) => (3, sanitize_color(c), None),
        };
        unsafe {
            (self.gl.use_program)(p.program);
            (self.gl.uniform2f)(p.u_size, rect.width, rect.height);
            (self.gl.uniform4f)(
                p.u_radii,
                style.radii.tl,
                style.radii.tr,
                style.radii.br,
                style.radii.bl,
            );
            (self.gl.uniform4f)(p.u_concave, concave[0], concave[1], concave[2], concave[3]);
            (self.gl.uniform4f)(
                p.u_insets,
                style.insets.left,
                style.insets.top,
                style.insets.right,
                style.insets.bottom,
            );
            (self.gl.uniform1f)(p.u_step, 1.0 / scale.max(0.01));
            (self.gl.uniform1i)(p.u_fill_mode, fill_mode);
            (self.gl.uniform4f)(
                p.u_fill_color,
                fill_color.r,
                fill_color.g,
                fill_color.b,
                fill_color.a,
            );
            if let Some(g) = grad {
                let s = g.stops;
                (self.gl.uniform4f)(
                    p.u_grad_c0,
                    s[0].color.r,
                    s[0].color.g,
                    s[0].color.b,
                    s[0].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_grad_c1,
                    s[1].color.r,
                    s[1].color.g,
                    s[1].color.b,
                    s[1].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_grad_c2,
                    s[2].color.r,
                    s[2].color.g,
                    s[2].color.b,
                    s[2].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_grad_c3,
                    s[3].color.r,
                    s[3].color.g,
                    s[3].color.b,
                    s[3].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_grad_pos,
                    s[0].position,
                    s[1].position,
                    s[2].position,
                    s[3].position,
                );
                (self.gl.uniform1i)(p.u_grad_count, GLint::from(g.count));
                (self.gl.uniform2f)(p.u_grad_dir, g.angle_rad.cos(), g.angle_rad.sin());
            } else {
                (self.gl.uniform1i)(p.u_grad_count, 0);
            }
            (self.gl.uniform4f)(
                p.u_border_color,
                style.border_color.r,
                style.border_color.g,
                style.border_color.b,
                style.border_color.a,
            );
            (self.gl.uniform1f)(p.u_border_width, style.border_width);
            (self.gl.uniform4f)(
                p.u_flags,
                opacity,
                style.softness,
                if style.hard_edges { 1.0 } else { 0.0 },
                is_concave,
            );
            let upload_cutout =
                |cut: RectCutout, u_rect: GLint, u_rad: GLint, u_conc: GLint, u_ins: GLint| {
                    let cc = concave_vec(cut.corners);
                    (self.gl.uniform4f)(
                        u_rect,
                        cut.rect.x,
                        cut.rect.y,
                        cut.rect.width,
                        cut.rect.height,
                    );
                    (self.gl.uniform4f)(
                        u_rad,
                        cut.radii.tl,
                        cut.radii.tr,
                        cut.radii.br,
                        cut.radii.bl,
                    );
                    (self.gl.uniform4f)(u_conc, cc[0], cc[1], cc[2], cc[3]);
                    (self.gl.uniform4f)(
                        u_ins,
                        cut.insets.left,
                        cut.insets.top,
                        cut.insets.right,
                        cut.insets.bottom,
                    );
                };
            (self.gl.uniform2f)(
                p.u_cutout_enabled,
                if style.cutout.is_some() { 1.0 } else { 0.0 },
                if style.exclusion.is_some() { 1.0 } else { 0.0 },
            );
            if let Some(cut) = style.cutout {
                upload_cutout(
                    cut,
                    p.u_cutout_rect,
                    p.u_cutout_radii,
                    p.u_cutout_concave,
                    p.u_cutout_insets,
                );
            }
            if let Some(excl) = style.exclusion {
                upload_cutout(
                    excl,
                    p.u_excl_rect,
                    p.u_excl_radii,
                    p.u_excl_concave,
                    p.u_excl_insets,
                );
            }
        }
        self.draw_quad(p.a_pos, p.a_local, &verts);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_ring(
        &self,
        rect: Rect,
        style: RingStyle,
        transform: Mat3,
        opacity: f32,
        scale: f32,
        vw: u32,
        vh: u32,
    ) {
        let diameter = rect.width.min(rect.height);
        let opacity = clamp01(opacity);
        if !rect_finite(rect)
            || diameter <= 0.0
            || !style.thickness.is_finite()
            || style.thickness <= 0.0
            || opacity <= 0.0
            || transform.inverse().is_none()
        {
            return;
        }
        let pad = 1.5;
        let bounds = Rect::new(
            rect.x - pad,
            rect.y - pad,
            rect.width + 2.0 * pad,
            rect.height + 2.0 * pad,
        );
        let center = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        let verts = transformed_quad_vertices(bounds, center, transform, scale, vw, vh);
        let thickness = style.thickness.min(diameter * 0.5);
        let radius = diameter * 0.5 - thickness * 0.5;
        let half = thickness * 0.5;
        let aa = 0.5 / scale.max(0.01);
        let fill_color = sanitize_color(style.fill_color);
        let track_color = sanitize_color(style.track_color);
        let p = &self.shaders.ring_spinner;
        unsafe {
            (self.gl.use_program)(p.program);
            (self.gl.uniform1i)(p.u_mode, 0);
            (self.gl.uniform4f)(
                p.u_fill_color,
                fill_color.r,
                fill_color.g,
                fill_color.b,
                fill_color.a,
            );
            (self.gl.uniform4f)(
                p.u_track_color,
                track_color.r,
                track_color.g,
                track_color.b,
                track_color.a,
            );
            (self.gl.uniform4f)(p.u_params, radius, half, clamp01(style.progress), aa);
            (self.gl.uniform1f)(p.u_opacity, opacity);
        }
        self.draw_quad(p.a_pos, p.a_local, &verts);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_spinner(
        &self,
        rect: Rect,
        style: SpinnerStyle,
        transform: Mat3,
        opacity: f32,
        scale: f32,
        vw: u32,
        vh: u32,
    ) {
        let opacity = clamp01(opacity);
        if !rect_finite(rect) || rect.is_empty() || opacity <= 0.0 || transform.inverse().is_none()
        {
            return;
        }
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
        let center = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        let verts = transformed_quad_vertices(bounds, center, transform, scale, vw, vh);
        let radius = (rect.width.min(rect.height) * 0.5 - sw * 0.5).max(sw * 0.5);
        let aa = 0.75_f32.max(1.25_f32.min(sw * 0.35));
        let fill_color = sanitize_color(style.fill_color);
        let track_color = sanitize_color(style.track_color);
        let p = &self.shaders.ring_spinner;
        unsafe {
            (self.gl.use_program)(p.program);
            (self.gl.uniform1i)(p.u_mode, 1);
            (self.gl.uniform4f)(
                p.u_fill_color,
                fill_color.r,
                fill_color.g,
                fill_color.b,
                fill_color.a,
            );
            (self.gl.uniform4f)(
                p.u_track_color,
                track_color.r,
                track_color.g,
                track_color.b,
                track_color.a,
            );
            (self.gl.uniform4f)(p.u_params, radius, sw * 0.5, sw, aa);
            (self.gl.uniform1f)(p.u_opacity, opacity);
        }
        self.draw_quad(p.a_pos, p.a_local, &verts);
    }

    fn upload_image(&mut self, texture: &Texture) -> Result<Option<GLuint>, GpuRenderError> {
        if texture.width == 0 || texture.height == 0 || texture.pixels.is_empty() {
            return Ok(None);
        }
        self.cache
            .get_or_upload_rgba(
                &self.gl,
                texture_fingerprint(texture),
                texture.width,
                texture.height,
                0,
                0,
                &texture.pixels,
                true,
            )
            .map(Some)
            .ok_or(GpuRenderError::UnsupportedOp("Image upload"))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_image(
        &mut self,
        rect: Rect,
        texture: &Texture,
        style: ImageStyle,
        transform: Mat3,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        let opacity = clamp01(style.opacity);
        if !rect_finite(rect)
            || rect.is_empty()
            || opacity <= 0.0
            || texture.width == 0
            || texture.height == 0
            || transform.inverse().is_none()
        {
            return Ok(());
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
        let ar = rect.width / rect.height;
        let tr = texture.width as f32 / texture.height.max(1) as f32;
        if !ar.is_finite() || ar <= 0.0 || !tr.is_finite() || tr <= 0.0 {
            return Ok(());
        }
        let (su, sv) = match style.fit_mode {
            ImageFitMode::Stretch => (1.0, 1.0),
            ImageFitMode::Cover if tr > ar => (ar / tr, 1.0),
            ImageFitMode::Cover => (1.0, tr / ar),
            ImageFitMode::Contain if tr > ar => (1.0, tr / ar),
            ImageFitMode::Contain => (ar / tr, 1.0),
        };
        if !su.is_finite() || !sv.is_finite() {
            return Ok(());
        }
        let Some(tex_id) = self.upload_image(texture)? else {
            return Ok(());
        };
        let ou = (1.0 - su) * 0.5;
        let ov = (1.0 - sv) * 0.5;
        let radius = style.radius.max(0.0).min(rect.width.min(rect.height) * 0.5);
        let verts = transformed_quad_vertices(rect, (rect.x, rect.y), transform, scale, vw, vh);
        let p = &self.shaders.image;
        unsafe {
            (self.gl.use_program)(p.program);
            (self.gl.active_texture)(GL_TEXTURE0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex_id);
            (self.gl.uniform1i)(p.u_tex, 0);
            (self.gl.uniform2f)(p.u_size, rect.width, rect.height);
            (self.gl.uniform4f)(p.u_uv_xform, ou, ov, su, sv);
            (self.gl.uniform4f)(
                p.u_tint,
                style.tint.r,
                style.tint.g,
                style.tint.b,
                style.tint.a,
            );
            (self.gl.uniform4f)(
                p.u_border_color,
                style.border_color.r,
                style.border_color.g,
                style.border_color.b,
                style.border_color.a,
            );
            (self.gl.uniform4f)(
                p.u_params,
                radius,
                style.border_width,
                style.opacity,
                style.saturation,
            );
            (self.gl.uniform4f)(
                p.u_flags,
                if style.monochrome_tint { 1.0 } else { 0.0 },
                if style.alpha_mask_tint { 1.0 } else { 0.0 },
                scale,
                if style.scrim.is_some() { 1.0 } else { 0.0 },
            );
            if let Some(scrim) = style.scrim {
                let mut g = Gradient4 {
                    stops: scrim.stops,
                    count: scrim.count,
                    angle_rad: scrim.angle_rad,
                };
                g.sanitize();
                let s = g.stops;
                (self.gl.uniform4f)(
                    p.u_scrim_c0,
                    s[0].color.r,
                    s[0].color.g,
                    s[0].color.b,
                    s[0].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_scrim_c1,
                    s[1].color.r,
                    s[1].color.g,
                    s[1].color.b,
                    s[1].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_scrim_c2,
                    s[2].color.r,
                    s[2].color.g,
                    s[2].color.b,
                    s[2].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_scrim_c3,
                    s[3].color.r,
                    s[3].color.g,
                    s[3].color.b,
                    s[3].color.a,
                );
                (self.gl.uniform4f)(
                    p.u_scrim_pos,
                    s[0].position,
                    s[1].position,
                    s[2].position,
                    s[3].position,
                );
                (self.gl.uniform1i)(p.u_scrim_count, GLint::from(g.count));
                (self.gl.uniform2f)(p.u_scrim_dir, g.angle_rad.cos(), g.angle_rad.sin());
            } else {
                (self.gl.uniform1i)(p.u_scrim_count, 0);
            }
        }
        self.draw_quad(p.a_pos, p.a_local, &verts);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        rect: Rect,
        payload: &TextPayload,
        transform: Mat3,
        active_opacity: f32,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        if !rect.x.is_finite() || !rect.y.is_finite() || transform.inverse().is_none() {
            return Ok(());
        }
        let (tx, ty) = transform.transform_point(rect.x, rect.y);
        if !tx.is_finite() || !ty.is_finite() {
            return Ok(());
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
        let max_width = if wrap || payload.ellipsis {
            Some(rect.width)
        } else {
            None
        };
        let text_key = TextAtlasKey {
            text: payload.text.clone(),
            family: payload.font_family.clone(),
            weight: payload.font_weight,
            italic: payload.italic,
            size_q: quantize_64(payload.font_size),
            scale_q: quantize_64(scale),
            max_width_q: max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(quantize_64),
            box_w_q: quantize_64(rect.width),
            box_h_q: quantize_64(rect.height),
            align,
            baseline_mode,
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
        let alpha_key = AlphaEntryKey::Text(text_key.clone());
        let build_spec = || TextSpec {
            text: payload.text.clone(),
            font_family: payload.font_family.clone(),
            font_size: payload.font_size,
            font_weight: payload.font_weight,
            italic: payload.italic,
            scale,
            max_width,
            max_lines: payload.max_lines,
            wrap,
            word_wrap,
            ellipsis: payload.ellipsis,
            single_pua_ink_center: payload.single_pua_ink_center,
        };

        if let Some(entry) = self.cache.get_alpha(&alpha_key) {
            if !entry.is_rgba_text {
                let dst_x = ((tx * scale).round() as i32).saturating_add(entry.offset_x);
                let dst_y = ((ty * scale).round() as i32).saturating_add(entry.offset_y);
                let uv = entry.region.uv(ALPHA_ATLAS_SIZE, ALPHA_ATLAS_SIZE);
                let verts = pixel_uv_quad_vertices(
                    dst_x as f32,
                    dst_y as f32,
                    entry.region.width as f32,
                    entry.region.height as f32,
                    uv,
                    vw,
                    vh,
                );
                self.draw_textured_glyph(
                    self.cache.alpha_texture(),
                    &verts,
                    color.to_premultiplied(),
                    false,
                    false,
                );
                return Ok(());
            }
            return self.draw_rgba_text_run(
                &text_key,
                &build_spec(),
                rect,
                tx,
                ty,
                align,
                baseline_mode,
                color,
                scale,
                vw,
                vh,
            );
        }

        let spec = build_spec();
        let run = with_exact_text(|engine| {
            engine.rasterize_text(
                &spec,
                rect.width,
                rect.height,
                align,
                baseline_mode,
                ColorF::white(),
            )
        });
        if run.width == 0 || run.height == 0 || run.data.is_empty() {
            return Ok(());
        }
        if run.is_rgba {
            self.cache.mark_rgba_text(alpha_key);
            return self.draw_rgba_text_run(
                &text_key,
                &spec,
                rect,
                tx,
                ty,
                align,
                baseline_mode,
                color,
                scale,
                vw,
                vh,
            );
        }
        let dst_x = ((tx * scale).round() as i32).saturating_add(run.offset_x);
        let dst_y = ((ty * scale).round() as i32).saturating_add(run.offset_y);
        if let Some(entry) = self.upload_alpha(alpha_key, &run)? {
            let uv = entry.region.uv(ALPHA_ATLAS_SIZE, ALPHA_ATLAS_SIZE);
            let verts = pixel_uv_quad_vertices(
                dst_x as f32,
                dst_y as f32,
                entry.region.width as f32,
                entry.region.height as f32,
                uv,
                vw,
                vh,
            );
            self.draw_textured_glyph(
                self.cache.alpha_texture(),
                &verts,
                color.to_premultiplied(),
                false,
                false,
            );
        } else {
            self.draw_transient_alpha(
                dst_x as f32,
                dst_y as f32,
                run.width,
                run.height,
                &run.data,
                color.to_premultiplied(),
                vw,
                vh,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rgba_text_run(
        &mut self,
        text_key: &TextAtlasKey,
        spec: &TextSpec,
        rect: Rect,
        tx: f32,
        ty: f32,
        align: u8,
        baseline_mode: u8,
        color: ColorF,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        let fp = rgba_text_fingerprint(text_key, pack_color_u32(color));
        let (tex, w, h, ox, oy) = if let Some(cached) = self.cache.get_rgba_entry(fp) {
            cached
        } else {
            let run = with_exact_text(|engine| {
                engine.rasterize_text(spec, rect.width, rect.height, align, baseline_mode, color)
            });
            if run.width == 0 || run.height == 0 || run.data.is_empty() {
                return Ok(());
            }
            let tex = self
                .cache
                .get_or_upload_rgba(
                    &self.gl,
                    fp,
                    run.width,
                    run.height,
                    run.offset_x,
                    run.offset_y,
                    &run.data,
                    false,
                )
                .ok_or(GpuRenderError::UnsupportedOp("RGBA text upload"))?;
            (tex, run.width, run.height, run.offset_x, run.offset_y)
        };
        let dst_x = ((tx * scale).round() as i32).saturating_add(ox);
        let dst_y = ((ty * scale).round() as i32).saturating_add(oy);
        let verts = pixel_uv_quad_vertices(
            dst_x as f32,
            dst_y as f32,
            w as f32,
            h as f32,
            [0.0, 0.0, 1.0, 1.0],
            vw,
            vh,
        );
        self.draw_textured_glyph(tex, &verts, [1.0, 1.0, 1.0, 1.0], true, false);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glyph(
        &mut self,
        rect: Rect,
        payload: &GlyphPayload,
        transform: Mat3,
        active_opacity: f32,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        if !rect.x.is_finite() || !rect.y.is_finite() || transform.inverse().is_none() {
            return Ok(());
        }
        let key = AlphaEntryKey::Icon(IconAtlasKey {
            name: payload.name.clone(),
            size_q: quantize_64(payload.size),
            scale_q: quantize_64(scale),
            rect_w_q: quantize_64(rect.width),
            rect_h_q: quantize_64(rect.height),
        });
        let color = ColorF::rgba(
            clamp01(payload.color.r),
            clamp01(payload.color.g),
            clamp01(payload.color.b),
            clamp01(clamp01(payload.color.a) * active_opacity),
        );
        let entry = if let Some(cached) = self.cache.get_alpha(&key) {
            cached
        } else {
            let Some(run) = crate::icons::rasterize_icon_mask(
                &payload.name,
                payload.size,
                scale,
                rect.width,
                rect.height,
            ) else {
                return Ok(());
            };
            if run.width == 0 || run.height == 0 || run.data.is_empty() {
                return Ok(());
            }
            match self.upload_alpha(key, &run)? {
                Some(inserted) => inserted,
                None => {
                    let (tx, ty) = transform.transform_point(rect.x, rect.y);
                    let dst_x = ((tx * scale).round() as i32).saturating_add(run.offset_x);
                    let dst_y = ((ty * scale).round() as i32).saturating_add(run.offset_y);
                    return self.draw_transient_alpha(
                        dst_x as f32,
                        dst_y as f32,
                        run.width,
                        run.height,
                        &run.data,
                        color.to_premultiplied(),
                        vw,
                        vh,
                    );
                }
            }
        };
        let uv = entry.region.uv(ALPHA_ATLAS_SIZE, ALPHA_ATLAS_SIZE);
        if transform.is_unit_axis_aligned() && transform.m[0] > 0.0 && transform.m[4] > 0.0 {
            let (tx, ty) = transform.transform_point(rect.x, rect.y);
            if !tx.is_finite() || !ty.is_finite() {
                return Ok(());
            }
            let dst_x = ((tx * scale).round() as i32).saturating_add(entry.offset_x);
            let dst_y = ((ty * scale).round() as i32).saturating_add(entry.offset_y);
            let verts = pixel_uv_quad_vertices(
                dst_x as f32,
                dst_y as f32,
                entry.region.width as f32,
                entry.region.height as f32,
                uv,
                vw,
                vh,
            );
            self.draw_textured_glyph(
                self.cache.alpha_texture(),
                &verts,
                color.to_premultiplied(),
                false,
                false,
            );
        } else {
            let glyph_rect = Rect::new(
                rect.x + entry.offset_x as f32 / scale,
                rect.y + entry.offset_y as f32 / scale,
                entry.region.width as f32 / scale,
                entry.region.height as f32 / scale,
            );
            let verts = transformed_uv_quad_vertices(glyph_rect, uv, transform, scale, vw, vh);
            self.draw_textured_glyph(
                self.cache.alpha_texture(),
                &verts,
                color.to_premultiplied(),
                false,
                true,
            );
        }
        Ok(())
    }

    fn draw_textured_glyph(
        &self,
        tex: GLuint,
        verts: &[f32; 16],
        color_premul: [f32; 4],
        is_rgba: bool,
        linear_filter: bool,
    ) {
        self.draw_textured_quad(tex, verts, color_premul, is_rgba, linear_filter, None);
    }

    fn draw_textured_quad(
        &self,
        tex: GLuint,
        verts: &[f32; 16],
        color_premul: [f32; 4],
        is_rgba: bool,
        linear_filter: bool,
        reveal: Option<(GLuint, (f32, f32))>,
    ) {
        let p = &self.shaders.glyph;
        unsafe {
            (self.gl.use_program)(p.program);
            if let Some((mask, (lo, hi))) = reveal {
                (self.gl.active_texture)(GL_TEXTURE0 + 1);
                (self.gl.bind_texture)(GL_TEXTURE_2D, mask);
                (self.gl.uniform1i)(p.u_reveal, 1);
                (self.gl.uniform2f)(p.u_edges, lo, hi);
            } else {
                (self.gl.uniform2f)(p.u_edges, 0.0, 0.0);
            }
            (self.gl.active_texture)(GL_TEXTURE0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex);
            if linear_filter {
                (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            }
            (self.gl.uniform1i)(p.u_tex, 0);
            (self.gl.uniform4f)(
                p.u_color,
                color_premul[0],
                color_premul[1],
                color_premul[2],
                color_premul[3],
            );
            (self.gl.uniform1f)(p.u_is_rgba, if is_rgba { 1.0 } else { 0.0 });
        }
        self.draw_quad(p.a_pos, p.a_local, verts);
        if linear_filter {
            unsafe {
                (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
                (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
            }
        }
    }

    fn upload_alpha(
        &mut self,
        key: AlphaEntryKey,
        run: &RasterizedRun,
    ) -> Result<Option<AlphaEntry>, GpuRenderError> {
        if run.width > ALPHA_ATLAS_SIZE - 2 || run.height > ALPHA_ATLAS_SIZE - 2 {
            return Ok(None);
        }
        self.cache
            .insert_alpha(
                &self.gl,
                key,
                run.width,
                run.height,
                run.offset_x,
                run.offset_y,
                &run.data,
            )
            .map(Some)
            .ok_or(GpuRenderError::UnsupportedOp("Alpha atlas upload"))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_transient_alpha(
        &self,
        dst_x: f32,
        dst_y: f32,
        w: u32,
        h: u32,
        pixels: &[u8],
        color_premul: [f32; 4],
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        if w == 0 || h == 0 || pixels.is_empty() {
            return Ok(());
        }
        let need = (w as usize)
            .checked_mul(h as usize)
            .ok_or(GpuRenderError::InvalidDimensions)?;
        if w > i32::MAX as u32 || h > i32::MAX as u32 || pixels.len() < need {
            return Err(GpuRenderError::InvalidDimensions);
        }
        let mut tex: GLuint = 0;
        self.gl.clear_errors();
        unsafe {
            (self.gl.gen_textures)(1, &mut tex);
            if tex == 0 {
                return Err(GpuRenderError::UnsupportedOp("Alpha texture allocation"));
            }
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (self.gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (self.gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_ALPHA as GLint,
                w as GLsizei,
                h as GLsizei,
                0,
                GL_ALPHA,
                GL_UNSIGNED_BYTE,
                pixels.as_ptr().cast::<c_void>(),
            );
            let error = (self.gl.get_error)();
            if error != GL_NO_ERROR {
                (self.gl.delete_textures)(1, &tex);
                return Err(GpuRenderError::GlError(error));
            }
        }
        let verts = pixel_uv_quad_vertices(
            dst_x,
            dst_y,
            w as f32,
            h as f32,
            [0.0, 0.0, 1.0, 1.0],
            vw,
            vh,
        );
        self.draw_textured_glyph(tex, &verts, color_premul, false, false);
        unsafe {
            (self.gl.delete_textures)(1, &tex);
        }
        Ok(())
    }

    fn create_rgba_texture(
        &self,
        w: u32,
        h: u32,
        pixels: Option<&[u8]>,
        linear: bool,
    ) -> Option<GLuint> {
        if w == 0 || h == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 {
            return None;
        }
        if let Some(p) = pixels {
            let need = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
            if p.len() < need {
                return None;
            }
        }
        let mut tex: GLuint = 0;
        let filter = if linear { GL_LINEAR } else { GL_NEAREST };
        let data_ptr = pixels.map_or(std::ptr::null(), |p| p.as_ptr().cast::<c_void>());
        self.gl.clear_errors();
        unsafe {
            (self.gl.gen_textures)(1, &mut tex);
            if tex == 0 {
                return None;
            }
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (self.gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (self.gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_RGBA as GLint,
                w as GLsizei,
                h as GLsizei,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                data_ptr,
            );
            if (self.gl.get_error)() != GL_NO_ERROR {
                (self.gl.delete_textures)(1, &tex);
                return None;
            }
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
        }
        Some(tex)
    }

    fn create_offscreen_fbo(&self, w: u32, h: u32, linear: bool) -> Option<(GLuint, GLuint)> {
        let tex = self.create_rgba_texture(w, h, None, linear)?;
        let mut fbo: GLuint = 0;
        unsafe {
            (self.gl.gen_framebuffers)(1, &mut fbo);
            if fbo == 0 {
                (self.gl.delete_textures)(1, &tex);
                return None;
            }
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
            (self.gl.framebuffer_texture_2d)(
                GL_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                tex,
                0,
            );
            let status = (self.gl.check_framebuffer_status)(GL_FRAMEBUFFER);
            if status != GL_FRAMEBUFFER_COMPLETE || (self.gl.get_error)() != GL_NO_ERROR {
                (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                (self.gl.delete_framebuffers)(1, &fbo);
                (self.gl.delete_textures)(1, &tex);
                return None;
            }
        }
        Some((fbo, tex))
    }

    fn destroy_offscreen_fbo(&self, fbo: GLuint, tex: GLuint) {
        unsafe {
            (self.gl.delete_framebuffers)(1, &fbo);
            (self.gl.delete_textures)(1, &tex);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_transient_rgba_pixmap(
        &self,
        pm: &tiny_skia::Pixmap,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        opacity: f32,
        linear: bool,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        if dst_w <= 0.0 || dst_h <= 0.0 || opacity <= 0.0 {
            return Ok(());
        }
        let tex = self
            .create_rgba_texture(pm.width(), pm.height(), Some(pm.data()), linear)
            .ok_or(GpuRenderError::UnsupportedOp("Pixmap upload"))?;
        let verts =
            pixel_uv_quad_vertices(dst_x, dst_y, dst_w, dst_h, [0.0, 0.0, 1.0, 1.0], vw, vh);
        self.draw_textured_glyph(tex, &verts, [1.0, 1.0, 1.0, opacity], true, linear);
        unsafe {
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
            (self.gl.delete_textures)(1, &tex);
        }
        Ok(())
    }

    fn copy_framebuffer(
        &self,
        target_fbo: GLuint,
        tex: GLuint,
        gl_x: GLint,
        gl_y: GLint,
        rw: u32,
        rh: u32,
    ) -> Result<(), GpuRenderError> {
        self.gl.clear_errors();
        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
            (self.gl.active_texture)(GL_TEXTURE0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex);
            (self.gl.copy_tex_sub_image_2d)(
                GL_TEXTURE_2D,
                0,
                0,
                0,
                gl_x,
                gl_y,
                rw as GLsizei,
                rh as GLsizei,
            );
            let error = (self.gl.get_error)();
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
            if error != GL_NO_ERROR {
                return Err(GpuRenderError::GlError(error));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_blur_region(
        &self,
        rect: Rect,
        radius: f32,
        active_clip: Option<Rect>,
        active_opacity: f32,
        target_fbo: GLuint,
        scale: f32,
        vw: u32,
        vh: u32,
    ) -> Result<(), GpuRenderError> {
        let effective = if !rect_finite(rect) || rect.is_empty() {
            Rect::new(0.0, 0.0, 0.0, 0.0)
        } else {
            match active_clip {
                Some(c) => intersect_rect(rect, c),
                None => rect,
            }
        };
        if !radius.is_finite()
            || radius <= 0.0
            || !rect_finite(effective)
            || effective.is_empty()
            || active_opacity <= 0.0
        {
            return Ok(());
        }
        let x0 = (effective.x * scale).floor().clamp(0.0, vw as f32) as u32;
        let y0 = (effective.y * scale).floor().clamp(0.0, vh as f32) as u32;
        let x1 = (effective.right() * scale).ceil().clamp(0.0, vw as f32) as u32;
        let y1 = (effective.bottom() * scale).ceil().clamp(0.0, vh as f32) as u32;
        let rw = x1.saturating_sub(x0);
        let rh = y1.saturating_sub(y0);
        if rw == 0 || rh == 0 {
            return Ok(());
        }
        let gl_x = x0 as GLint;
        let gl_y = vh.saturating_sub(y1) as GLint;
        let eff_radius = (radius * scale).min(20.0);
        let sigma = (eff_radius * 0.5).max(0.0001);

        let Some(tex_a) = self.create_rgba_texture(rw, rh, None, false) else {
            return Err(GpuRenderError::UnsupportedOp("BlurRegion"));
        };
        if let Err(err) = self.copy_framebuffer(target_fbo, tex_a, gl_x, gl_y, rw, rh) {
            unsafe {
                (self.gl.delete_textures)(1, &tex_a);
            }
            return Err(err);
        }

        let Some((fbo_b, tex_b)) = self.create_offscreen_fbo(rw, rh, false) else {
            unsafe {
                (self.gl.delete_textures)(1, &tex_a);
                (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
                (self.gl.viewport)(0, 0, vw as GLsizei, vh as GLsizei);
            }
            self.apply_scissor(active_clip, scale, vw, vh);
            return Err(GpuRenderError::UnsupportedOp("BlurRegion"));
        };

        let blur = &self.shaders.blur;
        let full_verts: [f32; 16] = [
            -1.0, -1.0, 0.0, 0.0, 1.0, -1.0, 1.0, 0.0, -1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, fbo_b);
            (self.gl.viewport)(0, 0, rw as GLsizei, rh as GLsizei);
            (self.gl.disable)(GL_SCISSOR_TEST);
            (self.gl.disable)(GL_BLEND);
            (self.gl.use_program)(blur.program);
            (self.gl.active_texture)(GL_TEXTURE0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex_a);
            (self.gl.uniform1i)(blur.u_tex, 0);
            (self.gl.uniform2f)(blur.u_dir, 1.0 / rw as f32, 0.0);
            (self.gl.uniform1f)(blur.u_radius, eff_radius);
            (self.gl.uniform1f)(blur.u_sigma, sigma);
        }
        self.draw_quad(blur.a_pos, blur.a_local, &full_verts);

        let dst_verts = pixel_uv_quad_vertices(
            x0 as f32,
            y0 as f32,
            rw as f32,
            rh as f32,
            [0.0, 1.0, 1.0, 0.0],
            vw,
            vh,
        );
        unsafe {
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, target_fbo);
            (self.gl.viewport)(0, 0, vw as GLsizei, vh as GLsizei);
        }
        self.apply_scissor(active_clip, scale, vw, vh);
        unsafe {
            (self.gl.bind_texture)(GL_TEXTURE_2D, tex_b);
            (self.gl.uniform2f)(blur.u_dir, 0.0, 1.0 / rh as f32);
            if active_opacity < 0.999 {
                (self.gl.enable)(GL_BLEND);
                (self.gl.blend_color)(
                    active_opacity,
                    active_opacity,
                    active_opacity,
                    active_opacity,
                );
                (self.gl.blend_func)(GL_CONSTANT_COLOR, GL_ONE_MINUS_CONSTANT_COLOR);
            }
        }
        self.draw_quad(blur.a_pos, blur.a_local, &dst_verts);

        unsafe {
            (self.gl.enable)(GL_BLEND);
            (self.gl.blend_func)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
        }
        self.destroy_offscreen_fbo(fbo_b, tex_b);
        unsafe {
            (self.gl.delete_textures)(1, &tex_a);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::loader::mock;
    use super::*;

    #[test]
    fn reported_gles_transition_renders_logical_cache_when_scale_changes() {
        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        for (cached_size, opacity, translate_x, expected_draws) in [
            (32, 0.5, 0.0, 2),
            (32, 1.0, 4.0, 2),
            (32, 1.0, 0.0, 2),
            (20, 0.5, 0.0, 1),
            (0, 1.0, 0.0, 2),
        ] {
            mock::reset(false);
            let mut renderer = GlesPaintRenderer::new(mock::api()).expect("mock renderer");
            let mut logical = Scene::new(16, 12);
            logical.push(crate::scene::RenderCommand::Rect {
                rect: Rect::new(0.0, 0.0, 12.0, 8.0),
                color: crate::core::Color::WHITE,
            });
            let scene = Scene::new(16, 12).with_transition(SurfaceTransition {
                cached_frame: (cached_size > 0).then(|| {
                    std::sync::Arc::new(
                        tiny_skia::Pixmap::new(cached_size, cached_size * 3 / 4).expect("cache"),
                    )
                }),
                cached_frame_scene: Some(std::sync::Arc::new(logical)),
                opacity,
                translate_x,
                ..SurfaceTransition::default()
            });
            renderer
                .render_scene(&scene, 20, 15, 1.25)
                .expect("transition");
            assert_eq!(
                mock::draw_calls(),
                expected_draws,
                "{cached_size} {opacity} {translate_x}"
            );
            let software = crate::backend::SoftwareRenderer::new(1.25)
                .render(&scene, None)
                .expect("software reference");
            let alpha = software.pixel(8, 6).expect("source pixel").alpha();
            assert_eq!(alpha > 0, cached_size != 20);
            renderer.destroy();
        }
    }

    #[test]
    fn failed_framebuffer_copies_abort_before_drawing_and_release_resources() {
        use std::sync::atomic::{AtomicU32, Ordering};

        static ERROR: AtomicU32 = AtomicU32::new(GL_NO_ERROR);
        static DELETED_FBOS: AtomicU32 = AtomicU32::new(0);

        unsafe extern "C" fn fail_copy(
            _: u32,
            _: GLint,
            _: GLint,
            _: GLint,
            _: GLint,
            _: GLint,
            _: GLsizei,
            _: GLsizei,
        ) {
            ERROR.store(0x0502, Ordering::SeqCst);
        }
        unsafe extern "C" fn get_error() -> u32 {
            ERROR.swap(GL_NO_ERROR, Ordering::SeqCst)
        }
        unsafe extern "C" fn delete_framebuffers(n: GLsizei, _: *const GLuint) {
            DELETED_FBOS.fetch_add(n as u32, Ordering::SeqCst);
        }

        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        mock::reset(false);
        let mut gl = mock::api();
        gl.copy_tex_sub_image_2d = fail_copy;
        gl.get_error = get_error;
        gl.delete_framebuffers = delete_framebuffers;
        let mut renderer = GlesPaintRenderer::new(gl).expect("mock renderer");
        let rect = Rect::new(0.0, 0.0, 8.0, 8.0);
        for op in [
            PaintOp::PushClip { rect, radius: 2.0 },
            PaintOp::BlurRegion { rect, radius: 2.0 },
        ] {
            let scene = PaintScene {
                width: 8,
                height: 8,
                scale: 1.0,
                ops: vec![op],
            };
            assert!(matches!(
                renderer.render(&scene, 8, 8, 1.0),
                Err(GpuRenderError::GlError(0x0502))
            ));
        }
        assert_eq!(mock::deleted_textures(), 2);
        assert_eq!(DELETED_FBOS.load(Ordering::SeqCst), 1);
        assert_eq!(mock::draw_calls(), 0);
        renderer.destroy();
    }

    #[test]
    fn failed_image_and_glyph_uploads_abort_the_frame() {
        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        mock::reset(false);
        let mut renderer = GlesPaintRenderer::new(mock::api()).expect("mock renderer");
        let rect = Rect::new(0.0, 0.0, 16.0, 16.0);
        for op in [
            PaintOp::Image {
                rect,
                texture: Texture::new(1, 1, vec![255; 4]).expect("texture"),
                style: ImageStyle::default(),
                transform: Mat3::identity(),
            },
            PaintOp::Glyph {
                rect,
                payload: GlyphPayload {
                    name: "close".to_owned(),
                    size: 16.0,
                    color: ColorF::white(),
                },
                transform: Mat3::identity(),
            },
        ] {
            let scene = PaintScene {
                width: 16,
                height: 16,
                scale: 1.0,
                ops: vec![op],
            };
            mock::fail_next_texture_upload();
            assert!(renderer.render(&scene, 16, 16, 1.0).is_err());
        }
        assert_eq!(mock::deleted_textures(), 2);
        assert_eq!(mock::draw_calls(), 0);
        renderer.destroy();
    }

    #[test]
    fn failed_transient_uploads_delete_textures_without_drawing() {
        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        mock::reset(false);
        let mut renderer = GlesPaintRenderer::new(mock::api()).expect("mock renderer");
        mock::fail_next_texture_upload();
        assert!(renderer
            .draw_transient_rgba_pixmap(
                &tiny_skia::Pixmap::new(1, 1).expect("pixmap"),
                0.0,
                0.0,
                1.0,
                1.0,
                1.0,
                false,
                8,
                8
            )
            .is_err());
        assert_eq!(mock::deleted_textures(), 1);

        mock::fail_next_texture_upload();
        assert!(renderer
            .draw_transient_alpha(0.0, 0.0, 1, 1, &[255], [1.0; 4], 8, 8)
            .is_err());
        assert!(renderer
            .draw_transient_alpha(0.0, 0.0, 0, 0, &[], [1.0; 4], 8, 8)
            .is_ok());
        assert_eq!(mock::deleted_textures(), 2);
        assert_eq!(mock::draw_calls(), 0);
        renderer.destroy();
    }

    #[test]
    fn logical_ndc_and_scissor_match_top_left_origin() {
        let (x0, y0) = logical_to_ndc(0.0, 0.0, 2.0, 200, 100);
        let (x1, y1) = logical_to_ndc(100.0, 50.0, 2.0, 200, 100);
        assert!((x0 + 1.0).abs() < 1e-6);
        assert!((y0 - 1.0).abs() < 1e-6);
        assert!((x1 - 1.0).abs() < 1e-6);
        assert!((y1 + 1.0).abs() < 1e-6);

        let sc = compute_gl_scissor(Rect::new(10.0, 5.0, 20.0, 10.0), 2.0, 200, 100);
        assert_eq!(sc, (20, 70, 40, 20));
    }

    #[test]
    fn transition_dest_rect_matches_pivot_scale_and_translation() {
        let tr = SurfaceTransition {
            translate_x: 10.0,
            translate_y: -14.0,
            scale_x: 0.9,
            scale_y: 0.8,
            pivot_x: 200.0,
            pivot_y: 0.0,
            opacity: 0.5,
            ..SurfaceTransition::default()
        };
        let (dx, dy, dw, dh) = transition_dest_rect(800, 1200, 2.0, &tr);
        assert!((dx - 60.0).abs() < 1e-4);
        assert!((dy + 28.0).abs() < 1e-4);
        assert!((dw - 720.0).abs() < 1e-4);
        assert!((dh - 960.0).abs() < 1e-4);
    }

    #[test]
    fn isotropic_fractional_scale_maps_vertical_bar_without_bottom_clip() {
        let (x0, y0) = logical_to_ndc(0.0, 0.0, 1.25, 48, 1350);
        let (x1, y1) = logical_to_ndc(38.0, 1080.0, 1.25, 48, 1350);
        assert!((x0 + 1.0).abs() < 1e-6);
        assert!((y0 - 1.0).abs() < 1e-6);
        assert!(x1 <= 1.0 && x1 > 0.95);
        assert!((y1 + 1.0).abs() < 1e-6);
    }

    #[test]
    fn gles_renderer_handles_negative_nan_clip_nan_opacity_and_singular_text_without_panic() {
        let _guard = super::super::loader::mock::TEST_GL_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        super::super::loader::mock::reset(false);
        let mut renderer =
            GlesPaintRenderer::new(super::super::loader::mock::api()).expect("mock renderer");
        let scene = PaintScene {
            width: 100,
            height: 100,
            scale: 1.0,
            ops: vec![
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, -10.0, 20.0),
                    radius: 8.0,
                },
                PaintOp::PopClip,
                PaintOp::PushClip {
                    rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                    radius: 0.0,
                },
                PaintOp::PushClip {
                    rect: Rect::new(f32::NAN, 0.0, f32::NAN, f32::NAN),
                    radius: 6.0,
                },
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 50.0, 50.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::white()),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopClip,
                PaintOp::PopClip,
                PaintOp::PushOpacity(f32::NAN),
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 50.0, 50.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::white()),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::PopOpacity,
                PaintOp::Text {
                    rect: Rect::new(0.0, 0.0, 80.0, 20.0),
                    payload: TextPayload {
                        text: "Hidden".to_owned(),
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
                    transform: Mat3::scale_about(0.0, 0.0, 0.0, 1.0),
                },
                PaintOp::Glyph {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    payload: GlyphPayload {
                        name: "close".to_owned(),
                        size: 16.0,
                        color: ColorF::white(),
                    },
                    transform: Mat3::scale_about(0.0, 0.0, 1.0, 0.0),
                },
            ],
        };
        renderer.render(&scene, 100, 100, 1.0).expect("render");
        assert_eq!(super::super::loader::mock::draw_calls(), 0);
        assert!(renderer
            .create_rgba_texture(4, 4, Some(&[0; 8]), false)
            .is_none());
        assert!(renderer.render(&scene, u32::MAX, 100, 1.0).is_err());
        assert_eq!(
            compute_gl_scissor(Rect::new(f32::NAN, 0.0, 10.0, 10.0), 1.0, 100, 100),
            (0, 0, 0, 0)
        );
        assert_eq!(
            compute_gl_scissor(Rect::new(0.0, 0.0, 10.0, 10.0), 1.0, u32::MAX, u32::MAX).1,
            i32::MAX - 10
        );

        let tex = Texture::new(2, 2, vec![255; 16]).expect("tex");
        let nan_uniform_scene = PaintScene {
            width: 100,
            height: 100,
            scale: 1.0,
            ops: vec![
                PaintOp::Rect {
                    rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(f32::NAN, 1.0, 0.0, 1.0)),
                        border_color: ColorF::rgba(1.0, f32::NAN, 0.0, 1.0),
                        border_width: 2.0,
                        radii: Radii::uniform(f32::NAN),
                        insets: RectInsets::uniform(f32::NAN),
                        cutout: Some(RectCutout {
                            rect: Rect::new(f32::NAN, 0.0, 10.0, 10.0),
                            radii: Radii::uniform(f32::NAN),
                            corners: CornerShapes::default(),
                            insets: RectInsets::uniform(f32::NAN),
                        }),
                        exclusion: Some(RectCutout {
                            rect: Rect::new(0.0, f32::NAN, 10.0, 10.0),
                            radii: Radii::uniform(f32::NAN),
                            corners: CornerShapes::default(),
                            insets: RectInsets::uniform(f32::NAN),
                        }),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Ring {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    style: RingStyle {
                        fill_color: ColorF::rgba(f32::NAN, 0.0, 0.0, 1.0),
                        track_color: ColorF::rgba(0.0, f32::INFINITY, 0.0, 1.0),
                        thickness: 2.0,
                        progress: f32::NAN,
                        opacity: 1.0,
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Spinner {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    style: SpinnerStyle {
                        fill_color: ColorF::rgba(f32::NAN, 0.0, 0.0, 1.0),
                        track_color: ColorF::rgba(0.0, f32::NAN, 0.0, 1.0),
                        thickness: f32::NAN,
                        opacity: 1.0,
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Image {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    texture: tex.clone(),
                    style: ImageStyle {
                        tint: ColorF::rgba(f32::NAN, 1.0, 1.0, 1.0),
                        border_color: ColorF::rgba(1.0, f32::NAN, 1.0, 1.0),
                        border_width: 1.0,
                        saturation: f32::NAN,
                        radius: f32::NAN,
                        ..ImageStyle::default()
                    },
                    transform: Mat3::identity(),
                },
                PaintOp::Image {
                    rect: Rect::new(0.0, 0.0, 1.0e38, 1.0e-10),
                    texture: tex,
                    style: ImageStyle {
                        fit_mode: ImageFitMode::Contain,
                        ..ImageStyle::default()
                    },
                    transform: Mat3::identity(),
                },
            ],
        };
        renderer
            .render(&nan_uniform_scene, 100, 100, 1.0)
            .expect("render nan uniforms");
        assert_eq!(super::super::loader::mock::non_finite_uniforms(), 0);
        assert!(super::super::loader::mock::draw_calls() >= 4);
        renderer.destroy();
    }
}
