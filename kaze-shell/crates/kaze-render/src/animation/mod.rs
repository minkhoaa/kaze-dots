mod easing;
mod manager;
mod spring;

pub use easing::{cubic_bezier, Easing};
pub use manager::{AnimationId, AnimationManager, Completion};
pub use spring::{AnimationClock, SpringAnimation};
