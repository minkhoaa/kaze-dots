use kaze_core::Rect;

const FRACTIONAL_DENOMINATOR: u64 = 120;
const BYTES_PER_PIXEL: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterScale {
    pub x: f32,
    pub y: f32,
    pub nominal: f32,
}

impl RasterScale {
    pub const fn uniform(scale: f32) -> Self {
        Self {
            x: scale,
            y: scale,
            nominal: scale,
        }
    }

    pub fn map_rect(self, rect: Rect) -> Rect {
        Rect::new(
            rect.x * self.x,
            rect.y * self.y,
            rect.w * self.x,
            rect.h * self.y,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BufferLayout {
    pub pixels: (u32, u32),
    pub stride: i32,
    pub bytes: usize,
    pub scale: RasterScale,
    pub buffer_scale: i32,
    pub destination: Option<(i32, i32)>,
}

impl BufferLayout {
    pub fn integer(logical: (u32, u32), integer_scale: i32) -> Option<Self> {
        Self::resolve(logical, integer_scale, false, None)
    }

    pub fn viewport(
        logical: (u32, u32),
        integer_scale: i32,
        preferred_units: Option<u32>,
    ) -> Option<Self> {
        Self::resolve(logical, integer_scale, true, preferred_units)
    }

    fn resolve(
        (logical_width, logical_height): (u32, u32),
        integer_scale: i32,
        viewport: bool,
        preferred_units: Option<u32>,
    ) -> Option<Self> {
        let width = i32::try_from(logical_width).ok()?;
        let height = i32::try_from(logical_height).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let integer_scale = integer_scale.max(1);
        let scale_units = preferred_units
            .filter(|units| *units > 0)
            .map(u64::from)
            .unwrap_or_else(|| integer_scale as u64 * FRACTIONAL_DENOMINATOR);
        let scale_dimension = |dimension: u32| {
            let pixels = u64::from(dimension)
                .checked_mul(scale_units)?
                .checked_add(FRACTIONAL_DENOMINATOR / 2)?
                / FRACTIONAL_DENOMINATOR;
            i32::try_from(pixels.max(1)).ok()
        };
        let px_width = scale_dimension(logical_width)?;
        let px_height = scale_dimension(logical_height)?;
        let stride = px_width.checked_mul(BYTES_PER_PIXEL)?;
        let bytes = usize::try_from(stride.checked_mul(px_height)?).ok()?;
        Some(Self {
            pixels: (px_width as u32, px_height as u32),
            stride,
            bytes,
            scale: RasterScale {
                x: px_width as f32 / logical_width as f32,
                y: px_height as f32 / logical_height as f32,
                nominal: scale_units as f32 / FRACTIONAL_DENOMINATOR as f32,
            },
            buffer_scale: if viewport { 1 } else { integer_scale },
            destination: viewport.then_some((width, height)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_layout_rounds_upright_odd_extents_and_maps_each_axis() {
        let logical = (865, 1537);
        let cases = [
            (120, (865, 1537)),
            (150, (1081, 1921)),
            (180, (1298, 2306)),
            (240, (1730, 3074)),
        ];
        for (preferred, pixels) in cases {
            let layout =
                BufferLayout::viewport(logical, 2, Some(preferred)).expect("valid viewport layout");
            assert_eq!(layout.pixels, pixels);
            assert_eq!(layout.stride, (pixels.0 * 4) as i32);
            assert_eq!(layout.bytes, (pixels.0 * pixels.1 * 4) as usize);
            assert_eq!(layout.buffer_scale, 1);
            assert_eq!(layout.destination, Some((865, 1537)));
            assert_eq!(layout.scale.nominal, preferred as f32 / 120.0);
            let rect =
                layout
                    .scale
                    .map_rect(Rect::new(0.0, 0.0, logical.0 as f32, logical.1 as f32));
            assert!((rect.w - pixels.0 as f32).abs() < 0.001);
            assert!((rect.h - pixels.1 as f32).abs() < 0.001);
        }
    }

    #[test]
    fn initial_viewport_and_no_protocol_keep_integer_pixel_sizes() {
        let integer = BufferLayout::integer((865, 1537), 2).expect("integer layout");
        assert_eq!(integer.pixels, (1730, 3074));
        assert_eq!(integer.scale, RasterScale::uniform(2.0));
        assert_eq!(integer.buffer_scale, 2);
        assert_eq!(integer.destination, None);

        let before_preference = BufferLayout::viewport((865, 1537), 2, None);
        assert_eq!(
            before_preference,
            BufferLayout::viewport((865, 1537), 2, Some(0))
        );
        let before_preference = before_preference.expect("integer size through viewport");
        assert_eq!(before_preference.pixels, integer.pixels);
        assert_eq!(before_preference.scale, integer.scale);
        assert_eq!(before_preference.buffer_scale, 1);
        assert_eq!(before_preference.destination, Some((865, 1537)));
    }

    #[test]
    fn rejects_invalid_logical_dimensions_and_shm_overflow() {
        assert!(BufferLayout::integer((0, 1920), 1).is_none());
        assert!(BufferLayout::integer((u32::MAX, 1), 1).is_none());
        assert!(BufferLayout::integer((65_536, 65_536), 2).is_none());
        assert!(BufferLayout::integer((i32::MAX as u32, 1), i32::MAX).is_none());
        assert!(BufferLayout::viewport((i32::MAX as u32, 1), 1, Some(240)).is_none());
    }
}
