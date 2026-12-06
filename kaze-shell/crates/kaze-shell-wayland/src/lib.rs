#![deny(clippy::unwrap_used)]

pub mod draw_bridge;
#[cfg(feature = "gpu-gles")]
pub mod egl_surface;
#[allow(
    dead_code,
    irrefutable_let_patterns,
    non_camel_case_types,
    non_upper_case_globals,
    unused_imports,
    unused_mut,
    unused_unsafe,
    unused_variables,
    clippy::all
)]
pub mod focus_grab;
pub mod layer_spec;
pub mod presenter;
pub mod shm_pool;
pub mod smart_auto_hide;
pub mod surface_geometry;

pub use layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec};
pub use presenter::{
    compute_buffer_damage_rect, normalize_scroll_delta, reset_lost_capability_state,
    resolve_configure_size, scaled_buffer_size, tessellate_blur_rects, CursorShape,
    GpuSurfaceFilter, OutputInfo, PopupSpec, RenderBackendMode, RenderTelemetry, ScrollMeta,
    ScrollSource, WaylandPresenter,
};
