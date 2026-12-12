pub mod analytic;
#[cfg(feature = "gpu-gles")]
pub mod gpu_gles;
pub mod paint_scene;

use crate::core::styles::{CornerShapes, FillStyle, Radii, RectInsets, RectStyle};
use crate::core::{DamageRegion, Rect};
use crate::scene::{FramePixmap, Scene, SurfaceTransition};
use std::sync::Arc;
use thiserror::Error;
use tiny_skia::{BlendMode, FilterQuality, Pixmap, PixmapPaint, Transform};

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
        let (base_w, base_h) = scene
            .paint_scene
            .as_ref()
            .map_or((scene.width, scene.height), |ps| (ps.width, ps.height));
        if let Some(transition) = &scene.transition {
            if !transition.is_identity() {
                if !self.scale.is_finite() || self.scale <= 0.0 || base_w == 0 || base_h == 0 {
                    return Err(RenderError::InvalidDimensions);
                }
                let scale = self.scale.clamp(0.01, 16.0);
                let width = ((base_w as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
                let height = ((base_h as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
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
                let owned_prev;
                let prev_frame = if let Some(prev) = transition.crossfade_from.as_ref() {
                    Some(prev.as_ref())
                } else if let Some(prev_scene) = transition.crossfade_from_scene.as_ref() {
                    owned_prev = self.render_base(prev_scene, None)?;
                    Some(&owned_prev)
                } else {
                    None
                };
                return composite_transition(source, prev_frame, width, height, scale, transition);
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
            if !self.scale.is_finite()
                || self.scale <= 0.0
                || paint_scene.width == 0
                || paint_scene.height == 0
            {
                return Err(RenderError::InvalidDimensions);
            }
            let scale = self.scale.clamp(0.01, 16.0);
            if damage.is_some_and(DamageRegion::is_empty) {
                let width = ((paint_scene.width as f32) * scale)
                    .ceil()
                    .clamp(1.0, 16384.0) as u32;
                let height = ((paint_scene.height as f32) * scale)
                    .ceil()
                    .clamp(1.0, 16384.0) as u32;
                return Pixmap::new(width, height).ok_or(RenderError::InvalidDimensions);
            }
            let mut scaled = paint_scene.clone();
            scaled.scale = scale;
            return paint_scene::render_paint_scene(&scaled);
        }
        if !self.scale.is_finite() || self.scale <= 0.0 || scene.width == 0 || scene.height == 0 {
            return Err(RenderError::InvalidDimensions);
        }
        let scale = self.scale.clamp(0.01, 16.0);
        let converted = paint_scene::try_scene_commands_to_paint_scene(scene, scale)?;
        if damage.is_some_and(DamageRegion::is_empty) {
            let width = ((scene.width as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
            let height = ((scene.height as f32) * scale).ceil().clamp(1.0, 16384.0) as u32;
            return Pixmap::new(width, height).ok_or(RenderError::InvalidDimensions);
        }
        paint_scene::render_paint_scene(&converted)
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
    prev_frame: Option<&Pixmap>,
    width: u32,
    height: u32,
    scale: f32,
    transition: &SurfaceTransition,
) -> Result<Pixmap, RenderError> {
    let mut out = Pixmap::new(width, height).ok_or(RenderError::InvalidDimensions)?;
    if let Some(prev) = prev_frame {
        let prev_alpha = if transition.crossfade_alpha.is_finite() {
            transition.crossfade_alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if prev_alpha > 0.001 && prev.width() == width && prev.height() == height {
            out.draw_pixmap(
                0,
                0,
                prev.as_ref(),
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
    let opacity = if transition.opacity.is_finite() {
        transition.opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if opacity > 0.001 {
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
        let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx, ty);
        let reveal = transition
            .reveal
            .as_ref()
            .and_then(|m| m.rasterize(width, height));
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
            reveal.as_ref(),
        );
    }
    if let Some(mask) = transition.clip_rect.filter(|m| {
        m.x.is_finite() && m.y.is_finite() && m.width.is_finite() && m.height.is_finite()
    }) {
        let safe_scale = scale.max(0.01);
        let full_w = width as f32 / safe_scale;
        let full_h = height as f32 / safe_scale;
        let full_rect = Rect::new(0.0, 0.0, full_w, full_h);
        let nonneg_finite = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let radii = Radii {
            tl: nonneg_finite(transition.clip_radii[0]),
            tr: nonneg_finite(transition.clip_radii[1]),
            br: nonneg_finite(transition.clip_radii[2]),
            bl: nonneg_finite(transition.clip_radii[3]),
        };
        let insets = RectInsets {
            left: mask.x.clamp(0.0, full_w),
            top: mask.y.clamp(0.0, full_h),
            right: (full_w - mask.right()).clamp(0.0, full_w),
            bottom: (full_h - mask.bottom()).clamp(0.0, full_h),
        };
        let corners = CornerShapes::default();
        let data = out.data_mut();
        for py in 0..height {
            let ly = (py as f32 + 0.5) / safe_scale;
            for px in 0..width {
                let lx = (px as f32 + 0.5) / safe_scale;
                let d = analytic::rounded_box_sdf(lx, ly, full_rect, radii, corners, insets);
                let cov = (0.5 - d * safe_scale).clamp(0.0, 1.0);
                if cov < 1.0 {
                    let off = ((py * width + px) * 4) as usize;
                    if cov <= 0.001 {
                        data[off] = 0;
                        data[off + 1] = 0;
                        data[off + 2] = 0;
                        data[off + 3] = 0;
                    } else {
                        data[off] = (f32::from(data[off]) * cov).round() as u8;
                        data[off + 1] = (f32::from(data[off + 1]) * cov).round() as u8;
                        data[off + 2] = (f32::from(data[off + 2]) * cov).round() as u8;
                        data[off + 3] = (f32::from(data[off + 3]) * cov).round() as u8;
                    }
                }
            }
        }
        let clip_border_width = nonneg_finite(transition.clip_border_width);
        if let Some(bc) = transition.clip_border_color {
            if clip_border_width > 0.0
                && bc.a.is_finite()
                && bc.a > 0.001
                && !mask.is_empty()
                && opacity > 0.001
            {
                let border_style = RectStyle {
                    fill: FillStyle::None,
                    border_color: bc,
                    border_width: clip_border_width,
                    radii,
                    ..RectStyle::default()
                };
                analytic::draw_rect_sdf(
                    out.data_mut(),
                    width,
                    height,
                    safe_scale,
                    mask,
                    border_style,
                    crate::core::styles::Mat3::identity(),
                    None,
                    opacity,
                );
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Color, Point, Texture};
    use crate::scene::RenderCommand;

    #[test]
    fn image_command_premultiplies_straight_rgba_texture() {
        let tex = Texture::new(4, 4, [255, 0, 0, 128].repeat(16)).expect("tex");
        let mut scene = Scene::new(4, 4);
        scene.push(RenderCommand::Image {
            rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            texture: tex,
        });
        let pm = SoftwareRenderer::new(1.0)
            .render(&scene, None)
            .expect("render image");
        let px = pm.pixel(2, 2).expect("pixel");
        assert_eq!(px.alpha(), 128);
        assert!((127..=129).contains(&px.red()));
        assert_eq!(px.green(), 0);
        assert_eq!(px.blue(), 0);
    }

    #[test]
    fn text_command_applies_transform_scale_and_clip() {
        let mut scene = Scene::new(100, 50);
        scene.push(RenderCommand::ClipPush(Rect::new(40.0, 10.0, 15.0, 20.0)));
        scene.push(RenderCommand::TransformPush {
            translate: Point::new(40.0, 10.0),
            scale: Point::new(1.0, 1.0),
        });
        scene.push(RenderCommand::Text {
            position: Point::new(0.0, 0.0),
            text: "MMMMMM".to_owned(),
            color: Color::rgba(255, 255, 255, 255),
            size: 14.0,
        });
        scene.push(RenderCommand::TransformPop);
        scene.push(RenderCommand::ClipPop);

        let pm = SoftwareRenderer::new(2.0)
            .render(&scene, None)
            .expect("render text");
        let w = pm.width() as usize;
        let h = pm.height() as usize;
        let data = pm.data();
        let inside_lit = (20..60).any(|y| (80..110).any(|x| data[(y * w + x) * 4 + 3] > 0));
        assert!(inside_lit);
        let outside_lit = (0..h).any(|y| {
            (0..w).any(|x| {
                let in_clip = (80..110).contains(&x) && (20..60).contains(&y);
                !in_clip && data[(y * w + x) * 4 + 3] > 0
            })
        });
        assert!(!outside_lit);
    }

    #[test]
    fn non_finite_transition_clip_and_rect_intersect_damage_are_safe() {
        assert!(Rect::new(0.0, 0.0, 10.0, 10.0)
            .intersect(Rect::new(f32::NAN, 0.0, 10.0, 10.0))
            .is_none());
        let mut damage = DamageRegion::new();
        damage.add(Rect::new(f32::NAN, 0.0, 10.0, 10.0));
        assert!(damage.is_empty());

        let mut scene = Scene::new(16, 16);
        scene.push(RenderCommand::Rect {
            rect: Rect::new(0.0, 0.0, 16.0, 16.0),
            color: Color::rgba(0, 255, 0, 255),
        });
        scene.transition = Some(SurfaceTransition {
            opacity: 1.0,
            clip_rect: Some(Rect::new(f32::NAN, 0.0, 8.0, 8.0)),
            clip_radii: [f32::NAN; 4],
            clip_border_width: f32::NAN,
            ..SurfaceTransition::default()
        });
        let pm = SoftwareRenderer::new(1.0)
            .render(&scene, None)
            .expect("render with nan transition clip");
        assert_eq!(pm.pixel(8, 8).expect("pixel").green(), 255);
    }
}
