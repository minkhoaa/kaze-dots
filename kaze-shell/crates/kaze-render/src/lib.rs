#![deny(clippy::unwrap_used)]

pub mod animation;
pub mod backend;
pub mod codecs;
pub mod core;
pub mod icons;
pub mod scene;
pub mod text;

#[cfg(feature = "gpu-gles")]
pub use backend::gpu_gles::{AtlasStats, GlesApi, GlesPaintRenderer, GpuRenderError};
pub use backend::paint_scene::{
    render_paint_scene, scene_commands_to_paint_scene, with_exact_text,
};
pub use backend::{RenderError, SoftwareRenderer};
pub use codecs::{
    decode_image_file_oriented, load_cover_thumbnail, load_icon_texture, load_icon_texture_async,
    load_image_async, load_processed_image_async, load_scaled_image_texture,
    load_scaled_image_texture_sync, set_async_image_wakeup, ThumbnailService,
};
pub use core::{Color, DamageRegion, Point, Rect, Size};
pub use icons::{draw_icon_pixmap, has_icon_glyph, rasterize_icon_mask, KAZE_MARK_SVG};
pub use scene::graph::{NodeId, NodeKind, PaintOp, PaintScene, SceneGraph};
pub use scene::{FramePixmap, RenderCommand, Scene, SurfaceTransition};
