pub mod graph;

use crate::core::styles::ColorF;
use crate::core::{Color, CornerRadius, Point, Rect, Texture};
use std::sync::Arc;

pub type FramePixmap = Arc<tiny_skia::Pixmap>;

#[derive(Clone, Debug)]
pub struct RevealMask {
    pub thresholds: Texture,
    pub progress: f32,
    pub softness: f32,
}

impl RevealMask {
    pub fn edges(&self) -> (f32, f32) {
        let soft = self.softness.clamp(0.002, 1.0);
        let hi = self.progress.clamp(0.0, 1.0) * (1.0 + soft);
        (hi - soft, hi)
    }

    pub(crate) fn rasterize(&self, width: u32, height: u32) -> Option<tiny_skia::Mask> {
        let mut mask = tiny_skia::Mask::new(width, height)?;
        let (lo, hi) = self.edges();
        let tex = &self.thresholds;
        let mut alpha = [0u8; 256];
        for (value, a) in alpha.iter_mut().enumerate() {
            let t = ((hi - value as f32 / 255.0) / (hi - lo)).clamp(0.0, 1.0);
            *a = (255.0 * t * t * (3.0 - 2.0 * t)).round() as u8;
        }
        let columns: Vec<_> = (0..width)
            .map(|x| (x * tex.width / width) as usize * 4)
            .collect();
        for (y, row) in mask.data_mut().chunks_exact_mut(width as usize).enumerate() {
            let offset = (y * tex.height as usize / height as usize) * tex.width as usize * 4;
            for (pixel, x) in row.iter_mut().zip(&columns) {
                *pixel = alpha[tex.pixels[offset + x] as usize];
            }
        }
        Some(mask)
    }
}

#[derive(Debug, Default)]
pub struct ShmHandoff(std::sync::Mutex<Option<tiny_skia::Pixmap>>);

impl ShmHandoff {
    pub fn replace_bgra(&self, frame: Option<tiny_skia::Pixmap>) {
        if let Ok(mut last) = self.0.try_lock() {
            *last = frame;
        }
    }

    pub fn take_rgba(&self) -> Option<FramePixmap> {
        let mut frame = self.0.try_lock().ok()?.take()?;
        for pixel in frame.data_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some(Arc::new(frame))
    }
}

#[derive(Clone, Debug)]
pub struct SurfaceTransition {
    pub shm_handoff: std::sync::Weak<ShmHandoff>,
    pub reveal: Option<RevealMask>,
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub pivot_x: f32,
    pub pivot_y: f32,
    pub opacity: f32,
    pub cached_frame: Option<FramePixmap>,
    pub cached_frame_scene: Option<Arc<Scene>>,
    pub crossfade_from: Option<FramePixmap>,
    pub crossfade_from_scene: Option<Arc<Scene>>,
    pub crossfade_alpha: f32,
    pub clip_rect: Option<Rect>,
    pub clip_radii: [f32; 4],
    pub clip_border_color: Option<ColorF>,
    pub clip_border_width: f32,
}

impl Default for SurfaceTransition {
    fn default() -> Self {
        Self {
            shm_handoff: Default::default(),
            reveal: None,
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            pivot_x: 0.0,
            pivot_y: 0.0,
            opacity: 1.0,
            cached_frame: None,
            cached_frame_scene: None,
            crossfade_from: None,
            crossfade_from_scene: None,
            crossfade_alpha: 0.0,
            clip_rect: None,
            clip_radii: [0.0; 4],
            clip_border_color: None,
            clip_border_width: 0.0,
        }
    }
}

impl SurfaceTransition {
    pub(crate) fn source_scene<'a>(&'a self, scene: &'a Scene) -> &'a Scene {
        self.cached_frame_scene
            .as_deref()
            .filter(|source| {
                scene.commands.is_empty()
                    && scene.paint_scene.is_none()
                    && (source.width, source.height) == (scene.width, scene.height)
            })
            .unwrap_or(scene)
    }

    pub fn is_identity(&self) -> bool {
        self.reveal.is_none()
            && self.cached_frame.is_none()
            && self.cached_frame_scene.is_none()
            && self.crossfade_from.is_none()
            && self.crossfade_from_scene.is_none()
            && self.clip_rect.is_none()
            && self.translate_x.abs() < 0.01
            && self.translate_y.abs() < 0.01
            && (self.scale_x - 1.0).abs() < 0.0005
            && (self.scale_y - 1.0).abs() < 0.0005
            && (self.opacity - 1.0).abs() < 0.0005
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub commands: Vec<RenderCommand>,
    pub paint_scene: Option<graph::PaintScene>,
    pub transition: Option<SurfaceTransition>,
}

impl Scene {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            commands: Vec::new(),
            paint_scene: None,
            transition: None,
        }
    }
    pub fn from_paint_scene(paint_scene: graph::PaintScene) -> Self {
        Self {
            width: paint_scene.width,
            height: paint_scene.height,
            commands: Vec::new(),
            paint_scene: Some(paint_scene),
            transition: None,
        }
    }
    pub fn with_transition(mut self, transition: SurfaceTransition) -> Self {
        self.transition = Some(transition);
        self
    }
    pub fn push(&mut self, command: RenderCommand) {
        self.commands.push(command);
    }
}

#[derive(Clone, Debug)]
pub enum RenderCommand {
    Rect {
        rect: Rect,
        color: Color,
    },
    RoundedRect {
        rect: Rect,
        radius: CornerRadius,
        color: Color,
    },
    Border {
        rect: Rect,
        radius: CornerRadius,
        color: Color,
        width: f32,
    },
    Shadow {
        rect: Rect,
        radius: CornerRadius,
        color: Color,
        blur: f32,
        offset: Point,
    },
    LinearGradient {
        rect: Rect,
        start: Color,
        end: Color,
        angle: f32,
    },
    ClipPush(Rect),
    ClipPop,
    TransformPush {
        translate: Point,
        scale: Point,
    },
    TransformPop,
    Image {
        rect: Rect,
        texture: Texture,
    },
    Svg {
        rect: Rect,
        svg: String,
    },
    Text {
        position: Point,
        text: String,
        color: Color,
        size: f32,
    },
    Glyph {
        rect: Rect,
        name: String,
        color: Color,
    },
    BlurRegion {
        rect: Rect,
        radius: u32,
    },
    OpacityPush(f32),
    OpacityPop,
}

#[test]
fn wave2b_wallpaper_mask_respects_endpoints_and_soft_edges() {
    let mut mask = RevealMask {
        thresholds: Texture::new(
            3,
            1,
            vec![0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255],
        )
        .expect("mask"),
        progress: 0.,
        softness: 0.25,
    };
    let pixels = |m: &RevealMask| m.rasterize(3, 1).expect("raster").data().to_vec();
    assert_eq!(pixels(&mask), [0, 0, 0]);
    mask.progress = 0.5;
    let frame = pixels(&mask);
    assert!(frame[0] == 255 && (110..145).contains(&frame[1]) && frame[2] == 0);
    mask.progress = 1.;
    assert_eq!(pixels(&mask), [255, 255, 255]);
}
