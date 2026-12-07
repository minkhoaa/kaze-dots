#![deny(clippy::unwrap_used)]

pub mod annotation_document;
pub mod annotation_overlay;
pub mod annotation_raster;
pub mod annotation_view;
pub mod color_picker_overlay;
pub mod pointer_cursor_capture;
pub mod screencopy_capture;
pub mod screencopy_util;
pub mod screenshot_backdrop;
pub mod screenshot_capture;
pub mod screenshot_geometry;
pub mod screenshot_image;
pub mod screenshot_region_badge;
pub mod screenshot_region_gesture;
pub mod screenshot_region_overlay;
pub mod screenshot_service;
pub mod toplevel_thumbnail_capture;
pub mod wayland_capture;

pub use color_picker_overlay::{
    ColorFormat, ColorPickerOutcome, ColorPickerOverlay, LoupeLayout, PickedColor,
};
pub use image::RgbaImage as ScreencopyImage;
pub use screenshot_region_gesture::OverlayCursorHint;
pub use screenshot_region_overlay::{
    ConfirmAction, RegionOutcome, RegionOverlayAction, RegionOverlayHit, RegionOverlayLayout,
    ScreenshotRegionOverlay,
};

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("invalid or empty capture geometry")]
    Geometry,
    #[error("unsupported shared memory format {0:#x}")]
    Format(u32),
    #[error("capture protocol error: {0}")]
    Protocol(String),
    #[error("capture timed out")]
    Timeout,
    #[error("capture already in progress")]
    Busy,
    #[error("capture is unavailable")]
    Unavailable,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
}

pub type Result<T> = std::result::Result<T, CaptureError>;

fn canvas(width: u32, height: u32) -> Result<ScreencopyImage> {
    let len = u64::from(width) * u64::from(height);
    if len == 0 || len > 128 * 1024 * 1024 {
        return Err(CaptureError::Geometry);
    }
    Ok(ScreencopyImage::new(width, height))
}

#[cfg(test)]
mod tests;
