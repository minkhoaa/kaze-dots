#![deny(clippy::unwrap_used)]

pub mod buffer;
pub mod menu;
pub mod primitives;

#[cfg(feature = "backend")]
mod backend;
#[cfg(feature = "backend")]
pub use backend::{
    data_control, idle_power, kelvin_to_rgb_multipliers, render, screencopy, toplevel_capture,
    AnimationClock, UiState,
};
#[cfg(feature = "backend")]
use backend::{icons, OverlayFrame};
