use image::{imageops, ImageReader, Limits, RgbaImage};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

const MAX_PIXELS: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationImageData {
    pub width: i32,
    pub height: i32,
    pub row_stride: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub channels: i32,
    #[serde(skip)]
    pub data: Vec<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_file: Option<String>,
}

impl Default for NotificationImageData {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            row_stride: 0,
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: Vec::new(),
            image_file: None,
        }
    }
}

impl NotificationImageData {
    fn layout(&self) -> Option<(usize, usize, usize, usize)> {
        let w = usize::try_from(self.width).ok()?;
        let h = usize::try_from(self.height).ok()?;
        if self.bits_per_sample != 8
            || !matches!(self.channels, 3 | 4)
            || w == 0
            || h == 0
            || w.checked_mul(h)? > MAX_PIXELS
        {
            return None;
        }
        let channels = self.channels as usize;
        let width = w.checked_mul(channels)?;
        let stride = usize::try_from(self.row_stride)
            .ok()
            .filter(|&stride| stride > 0)
            .unwrap_or(width);
        (stride >= width && (h - 1).checked_mul(stride)?.checked_add(width)? <= self.data.len())
            .then_some((w, h, stride, channels))
    }

    pub fn is_valid(&self) -> bool {
        self.layout().is_some()
    }

    pub fn pack_rgba(&self) -> Option<RgbaImage> {
        let (w, h, stride, channels) = self.layout()?;
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let at = y * stride;
            let row = &self.data[at..at + w * channels];
            if channels == 4 {
                if self.has_alpha {
                    rgba.extend_from_slice(row);
                } else {
                    for px in row.as_chunks::<4>().0 {
                        rgba.extend_from_slice(&px[..3]);
                        rgba.push(255);
                    }
                }
            } else {
                for px in row.as_chunks::<3>().0 {
                    rgba.extend_from_slice(px);
                    rgba.push(255);
                }
            }
        }
        RgbaImage::from_raw(w as u32, h as u32, rgba)
    }

    pub fn from_rgba(image: RgbaImage) -> Self {
        let width = i32::try_from(image.width()).unwrap_or(0);
        let height = i32::try_from(image.height()).unwrap_or(0);
        Self {
            width,
            height,
            row_stride: width.saturating_mul(4),
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: image.into_raw(),
            image_file: None,
        }
    }

    pub fn shrink(&mut self, max_side: u32) -> bool {
        if !self.is_valid() || max_side == 0 {
            return false;
        }
        if self.width as u32 <= max_side && self.height as u32 <= max_side {
            let Some((width, height, stride, channels)) = self.layout() else {
                return false;
            };
            if width * channels != stride {
                let Some(image) = self.pack_rgba() else {
                    return false;
                };
                *self = Self::from_rgba(image);
            } else {
                self.data.truncate(width * height * channels);
                if self.data.capacity() > self.data.len() * 2 {
                    self.data.shrink_to_fit();
                }
            }
            return true;
        }
        let Some(image) = self.pack_rgba() else {
            return false;
        };
        *self = Self::from_rgba(fit(image, max_side));
        true
    }

    pub fn decode(encoded: &[u8], max_side: u32) -> Option<Self> {
        if max_side == 0 || encoded.len() > 16 * 1024 * 1024 {
            return None;
        }
        let mut reader = ImageReader::new(Cursor::new(encoded))
            .with_guessed_format()
            .ok()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        Some(Self::from_rgba(fit(
            reader.decode().ok()?.into_rgba8(),
            max_side,
        )))
    }
}

fn fit(image: RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = image.dimensions();
    let long = w.max(h);
    if long <= max_side {
        return image;
    }
    let fit = |n| {
        (((u64::from(n) * u64::from(max_side) + u64::from(long) / 2) / u64::from(long)) as u32)
            .max(1)
    };
    imageops::resize(&image, fit(w), fit(h), imageops::FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rgb_rows_may_omit_final_padding() {
        let mut image = NotificationImageData {
            width: 1,
            height: 2,
            row_stride: 4,
            bits_per_sample: 8,
            channels: 3,
            data: vec![1, 2, 3, 0, 4, 5, 6],
            ..Default::default()
        };
        assert_eq!(
            image.pack_rgba().map(RgbaImage::into_raw),
            Some(vec![1, 2, 3, 255, 4, 5, 6, 255])
        );
        assert!(image.shrink(1));
        assert_eq!((image.width, image.height), (1, 1));
    }

    #[test]
    fn four_channel_without_alpha_forces_opaque_alpha() {
        let image = NotificationImageData {
            width: 2,
            height: 1,
            row_stride: 8,
            has_alpha: false,
            bits_per_sample: 8,
            channels: 4,
            data: vec![10, 20, 30, 0, 40, 50, 60, 17],
            ..Default::default()
        };
        assert_eq!(
            image.pack_rgba().map(RgbaImage::into_raw),
            Some(vec![10, 20, 30, 255, 40, 50, 60, 255])
        );
    }
}
