use crate::{
    pointer_cursor_capture::CapturedCursor,
    screenshot_geometry::{device_bounds, LogicalRect},
    CaptureError, Result, ScreencopyImage,
};
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops, ExtendedColorType, ImageEncoder, Rgba,
};
use kaze_wayland::core_wl::wayland_connection::OutputId;
use std::io::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorToggleStatus {
    Available,
    #[default]
    NotCaptured,
    CaptureFailed,
}

#[derive(Clone, Debug, Default)]
pub struct ScreenshotImage {
    pub image: ScreencopyImage,
    pub alternative: Option<ScreencopyImage>,
    pub cursor_visible: bool,
    pub cursor_status: CursorToggleStatus,
}

impl ScreenshotImage {
    pub fn with_cursor(&self, visible: bool) -> &ScreencopyImage {
        if visible != self.cursor_visible {
            self.alternative.as_ref().unwrap_or(&self.image)
        } else {
            &self.image
        }
    }
    pub fn select_cursor(&mut self, visible: bool) {
        if let Some(other) = self
            .alternative
            .as_mut()
            .filter(|_| visible != self.cursor_visible)
        {
            std::mem::swap(&mut self.image, other);
            self.cursor_visible = visible;
        }
    }
}

#[derive(Clone, Debug)]
pub struct FrozenScreenshot {
    pub output: OutputId,
    pub image: ScreenshotImage,
}

pub fn crop_capture(
    source: &ScreencopyImage,
    logical: (i32, i32),
    region: LogicalRect,
) -> Result<ScreencopyImage> {
    let region = region
        .intersection(LogicalRect {
            x: 0,
            y: 0,
            width: logical.0,
            height: logical.1,
        })
        .ok_or(CaptureError::Geometry)?;
    let (w, h) = source.dimensions();
    let (x0, x1) = device_bounds(
        region.x.into(),
        region.right().into(),
        f64::from(w) / f64::from(logical.0),
        w,
    );
    let (y0, y1) = device_bounds(
        region.y.into(),
        region.bottom().into(),
        f64::from(h) / f64::from(logical.1),
        h,
    );
    if x0 >= x1 || y0 >= y1 {
        return Err(CaptureError::Geometry);
    }
    Ok(imageops::crop_imm(source, x0, y0, x1 - x0, y1 - y0).to_image())
}

pub fn crop_screenshot_image(
    source: &ScreenshotImage,
    logical: (i32, i32),
    region: LogicalRect,
) -> Result<ScreenshotImage> {
    let image = crop_capture(&source.image, logical, region)?;
    let alternative = source
        .alternative
        .as_ref()
        .and_then(|im| crop_capture(im, logical, region).ok());
    let cursor_status = if source.alternative.is_some() && alternative.is_none() {
        CursorToggleStatus::CaptureFailed
    } else {
        source.cursor_status
    };
    Ok(ScreenshotImage {
        image,
        alternative,
        cursor_visible: source.cursor_visible,
        cursor_status,
    })
}

pub(crate) fn blend(dst: &mut Rgba<u8>, src: Rgba<u8>) {
    let a = u32::from(src[3]);
    if a == 0 {
        return;
    }
    let remaining = u32::from(dst[3]) * (255 - a);
    let combined = a * 255 + remaining;
    for c in 0..3 {
        dst[c] = ((u32::from(src[c]) * a * 255 + u32::from(dst[c]) * remaining + combined / 2)
            / combined) as u8;
    }
    dst[3] = ((combined + 127) / 255) as u8;
}

pub fn compose_captured_cursor(
    background: ScreencopyImage,
    cursor: CapturedCursor,
) -> ScreenshotImage {
    let mut result = ScreenshotImage {
        image: background,
        cursor_status: CursorToggleStatus::Available,
        ..Default::default()
    };
    if !cursor.visible {
        return result;
    }
    let (hx, hy) = cursor.transform.edge_point(
        cursor.hotspot.0.into(),
        cursor.hotspot.1.into(),
        cursor.image.width().into(),
        cursor.image.height().into(),
    );
    let (left, top) = (
        i64::from(cursor.position.0) - hx,
        i64::from(cursor.position.1) - hy,
    );
    let pixels = cursor.transform.apply(cursor.image, false);
    let mut painted = result.image.clone();
    for (x, y, src) in pixels.enumerate_pixels() {
        let x = left + i64::from(x);
        let y = top + i64::from(y);
        if x >= 0 && y >= 0 && x < i64::from(painted.width()) && y < i64::from(painted.height()) {
            blend(painted.get_pixel_mut(x as u32, y as u32), *src);
        }
    }
    result.alternative = Some(painted);
    result
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScreenshotFormat {
    #[default]
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
}

pub fn encode(
    image: &ScreencopyImage,
    format: ScreenshotFormat,
    quality: u8,
    sink: impl Write,
) -> Result<()> {
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return Err(CaptureError::Geometry);
    }
    match format {
        ScreenshotFormat::Png => PngEncoder::new_with_quality(
            sink,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Sub,
        )
        .write_image(image.as_raw(), w, h, ExtendedColorType::Rgba8)?,
        ScreenshotFormat::Jpeg => {
            let rgb: Vec<_> = image.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
            JpegEncoder::new_with_quality(sink, quality.clamp(1, 100)).encode(
                &rgb,
                w,
                h,
                ExtendedColorType::Rgb8,
            )?;
        }
    }
    Ok(())
}
