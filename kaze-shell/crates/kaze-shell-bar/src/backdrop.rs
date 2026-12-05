use kaze_config::config_types::{BackdropConfig, WallpaperConfig};
use kaze_render::core::styles::{ColorF, FillStyle, Mat3, RectStyle};
use kaze_render::{Color, PaintOp, PaintScene, Rect, RenderCommand, Scene};

use crate::wallpaper::{wallpaper_scene_status, WallpaperFillMode, WallpaperSpanParams};

pub const BACKDROP_NAMESPACE: &str = "noctalia-backdrop";
pub const KAZE_BACKDROP_NAMESPACE: &str = "kaze-backdrop";

pub fn backdrop_scene(width: u32, height: u32, opacity: f32, color: Color) -> Scene {
    let mut scene = Scene::new(width.max(1), height.max(1));
    scene.push(RenderCommand::Rect {
        rect: Rect::new(0.0, 0.0, width as f32, height as f32),
        color: color.with_opacity(opacity),
    });
    scene
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackdropSurfaceModel {
    pub namespace: String,
    pub output_name: String,
    pub width: u32,
    pub height: u32,
    pub blur_intensity: f32,
    pub tint_intensity: f32,
    pub tint_color: Color,
    pub wallpaper_path: Option<String>,
    pub fill_mode: WallpaperFillMode,
    pub fill_color: Color,
    pub span: Option<WallpaperSpanParams>,
}

impl BackdropSurfaceModel {
    #[allow(clippy::too_many_arguments)]
    pub fn from_config(
        output_name: impl Into<String>,
        (width, height): (u32, u32),
        backdrop: &BackdropConfig,
        wallpaper: &WallpaperConfig,
        wallpaper_path: Option<String>,
        tint_color: Color,
        fill_color: Color,
        span: Option<WallpaperSpanParams>,
    ) -> Self {
        Self {
            namespace: BACKDROP_NAMESPACE.to_owned(),
            output_name: output_name.into(),
            width: width.max(1),
            height: height.max(1),
            blur_intensity: backdrop.blur_intensity.clamp(0.0, 1.0),
            tint_intensity: backdrop.tint_intensity.clamp(0.0, 1.0),
            tint_color,
            wallpaper_path,
            fill_mode: WallpaperFillMode::from(wallpaper.fill_mode),
            fill_color,
            span,
        }
    }

    pub fn is_active(backdrop: &BackdropConfig, compositor_supports_backdrop: bool) -> bool {
        backdrop.enabled && compositor_supports_backdrop
    }

    pub fn surface_id(&self) -> String {
        if self.output_name.is_empty() {
            KAZE_BACKDROP_NAMESPACE.to_owned()
        } else {
            format!("{KAZE_BACKDROP_NAMESPACE}:{}", self.output_name)
        }
    }

    pub fn scene(&self) -> Scene {
        self.scene_status().0
    }

    pub fn scene_status(&self) -> (Scene, bool) {
        let (mut base, pending) = wallpaper_scene_status(
            self.width,
            self.height,
            self.wallpaper_path.as_deref(),
            self.fill_mode,
            self.fill_color,
            self.span,
        );
        let tint_alpha = (self.tint_intensity + self.blur_intensity * 0.35).clamp(0.0, 0.92);
        if let Some(paint) = base.paint_scene.as_mut() {
            paint.ops.push(PaintOp::Rect {
                rect: Rect::new(0.0, 0.0, self.width as f32, self.height as f32),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(
                        f32::from(self.tint_color.r) / 255.0,
                        f32::from(self.tint_color.g) / 255.0,
                        f32::from(self.tint_color.b) / 255.0,
                        tint_alpha,
                    )),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            return (Scene::from_paint_scene(paint.clone()), pending);
        }
        let paint = PaintScene {
            width: self.width,
            height: self.height,
            scale: 1.0,
            ops: vec![PaintOp::Rect {
                rect: Rect::new(0.0, 0.0, self.width as f32, self.height as f32),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(
                        f32::from(self.tint_color.r) / 255.0,
                        f32::from(self.tint_color.g) / 255.0,
                        f32::from(self.tint_color.b) / 255.0,
                        tint_alpha,
                    )),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            }],
        };
        (Scene::from_paint_scene(paint), pending)
    }
}
