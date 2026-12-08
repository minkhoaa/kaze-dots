pub mod graph;

use crate::core::styles::ColorF;
use crate::core::{Color, CornerRadius, Point, Rect, Texture};
use std::sync::Arc;

pub type FramePixmap = Arc<tiny_skia::Pixmap>;

#[derive(Clone, Debug)]
pub struct SurfaceTransition {
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub pivot_x: f32,
    pub pivot_y: f32,
    pub opacity: f32,
    pub cached_frame: Option<FramePixmap>,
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
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            pivot_x: 0.0,
            pivot_y: 0.0,
            opacity: 1.0,
            cached_frame: None,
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
    pub fn is_identity(&self) -> bool {
        self.cached_frame.is_none()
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
