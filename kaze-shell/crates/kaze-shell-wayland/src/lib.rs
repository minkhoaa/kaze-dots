#![deny(clippy::unwrap_used)]

pub mod draw_bridge;
pub mod layer_spec;
pub mod presenter;
pub mod shm_pool;
pub mod smart_auto_hide;
pub mod surface_geometry;

pub use layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec};
pub use presenter::{
    reset_lost_capability_state, resolve_configure_size, scaled_buffer_size, OutputInfo,
    WaylandPresenter,
};
