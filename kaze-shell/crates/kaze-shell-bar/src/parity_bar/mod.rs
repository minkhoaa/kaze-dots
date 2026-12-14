mod renderer;
mod workspaces;

pub use renderer::{
    compute_bar_surface_chrome, paint_configured_bar_scene, paint_configured_bar_scene_cached,
    paint_configured_bar_scene_cached_with_accordions, paint_configured_bar_scene_with_motion,
    paint_configured_bar_scene_with_resources,
    paint_configured_bar_scene_with_resources_and_motion, BarMotion, BarPaintResources,
    BarSurfaceChrome, ParityBarCache, ParityBarHit,
};
