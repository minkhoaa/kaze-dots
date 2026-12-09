use std::io::Cursor;

use image::{DynamicImage, ImageFormat};

const MAX_ICO_DIM: u32 = 1024;
const MAX_ICO_ALLOC_BYTES: u64 = 16 * 1024 * 1024;

fn decode_with_limits(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_ICO_DIM);
    limits.max_image_height = Some(MAX_ICO_DIM);
    limits.max_alloc = Some(MAX_ICO_ALLOC_BYTES);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedIco {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

fn u16le(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32le(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

pub fn decode_ico(data: &[u8]) -> Result<DecodedIco, String> {
    if data.len() < 6 || data[0..4] != [0, 0, 1, 0] {
        return Err("invalid ICO header".into());
    }
    let count = u16le(data, 4).ok_or("invalid ICO header")? as usize;
    if count == 0 {
        return Err("ICO file has no images".into());
    }
    let dir_end = 6_usize
        .checked_add(count.checked_mul(16).ok_or("invalid ICO directory")?)
        .ok_or("invalid ICO directory")?;
    if dir_end > data.len() {
        return Err("ICO directory extends past end of file".into());
    }
    let mut best = 0;
    let mut best_rank = (0_u32, 0_u16);
    for i in 0..count {
        let at = 6 + i * 16;
        let w = if data[at] == 0 {
            256
        } else {
            u32::from(data[at])
        };
        let h = if data[at + 1] == 0 {
            256
        } else {
            u32::from(data[at + 1])
        };
        let rank = (w * h, u16le(data, at + 6).ok_or("invalid ICO directory")?);
        if rank > best_rank {
            best_rank = rank;
            best = i;
        }
    }
    let at = 6 + best * 16;
    let size = u32le(data, at + 8).ok_or("invalid ICO directory")? as usize;
    let offset = u32le(data, at + 12).ok_or("invalid ICO directory")? as usize;
    let end = offset
        .checked_add(size)
        .ok_or("ICO entry points outside file")?;
    let image_data = data
        .get(offset..end)
        .filter(|_| size > 0)
        .ok_or("ICO entry points outside file")?;
    if image_data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return decoded(decode_with_limits(image_data, ImageFormat::Png)?);
    }
    if image_data.len() < 40 {
        return Err("ICO BMP sub-image too small for BITMAPINFOHEADER".into());
    }
    let header = u32le(image_data, 0).ok_or("invalid ICO BMP header")? as usize;
    let width =
        (u32le(image_data, 4).ok_or("invalid ICO BMP dimensions")? as i32).unsigned_abs() as usize;
    let dib_height = u32le(image_data, 8).ok_or("invalid ICO BMP dimensions")? as i32;
    let height = dib_height.unsigned_abs() as usize / 2;
    let bpp = u16le(image_data, 14).ok_or("invalid ICO BMP header")? as usize;
    if width == 0
        || height == 0
        || width > 1024
        || height > 1024
        || !matches!(bpp, 1 | 4 | 8 | 24 | 32)
    {
        return Err("ICO BMP sub-image has invalid dimensions".into());
    }
    let row_stride = width
        .checked_mul(bpp)
        .and_then(|v| v.checked_add(31))
        .ok_or("ICO BMP dimensions overflow")?
        / 32
        * 4;
    let pixel_size = row_stride
        .checked_mul(height)
        .ok_or("ICO BMP dimensions overflow")?;
    let pixel_end = header
        .checked_add(pixel_size)
        .ok_or("ICO BMP dimensions overflow")?;
    if header < 40 || pixel_end > image_data.len() {
        return Err("ICO BMP pixel data extends past sub-image".into());
    }
    if bpp != 32 {
        let mut bmp = vec![0_u8; 14];
        bmp[..2].copy_from_slice(b"BM");
        bmp.extend_from_slice(image_data);
        let bmp_size = u32::try_from(bmp.len()).map_err(|_| "ICO BMP size overflow")?;
        bmp[2..6].copy_from_slice(&bmp_size.to_le_bytes());
        let real_h = dib_height / 2;
        bmp[14 + 8..14 + 12].copy_from_slice(&real_h.to_le_bytes());
        let header_u32 = u32::try_from(header).map_err(|_| "ICO BMP header overflow")?;
        let offset = 14_u32
            .checked_add(header_u32)
            .ok_or("ICO BMP offset overflow")?;
        bmp[10..14].copy_from_slice(&offset.to_le_bytes());
        let image = decode_with_limits(&bmp, ImageFormat::Bmp)?;
        let mut decoded = decoded(image)?;
        apply_and_mask(
            image_data,
            header,
            pixel_end,
            width,
            height,
            dib_height,
            &mut decoded,
        );
        return Ok(decoded);
    }
    let mut pixels = vec![0; width * height * 4];
    for y in 0..height {
        let src_y = if dib_height > 0 { height - 1 - y } else { y };
        for x in 0..width {
            let src = header + src_y * row_stride + x * 4;
            let dst = (y * width + x) * 4;
            pixels[dst..dst + 4].copy_from_slice(&[
                image_data[src + 2],
                image_data[src + 1],
                image_data[src],
                image_data[src + 3],
            ]);
        }
    }
    Ok(DecodedIco {
        width,
        height,
        pixels,
    })
}

fn decoded(image: DynamicImage) -> Result<DecodedIco, String> {
    let rgba = image.into_rgba8();
    Ok(DecodedIco {
        width: rgba.width() as usize,
        height: rgba.height() as usize,
        pixels: rgba.into_raw(),
    })
}

fn apply_and_mask(
    data: &[u8],
    header: usize,
    pixel_end: usize,
    width: usize,
    height: usize,
    dib_height: i32,
    decoded: &mut DecodedIco,
) {
    if decoded.width != width
        || decoded.height != height
        || decoded.pixels.len() < width.saturating_mul(height).saturating_mul(4)
    {
        return;
    }
    let row = width.div_ceil(32) * 4;
    let Some(mask_end) = pixel_end.checked_add(row.saturating_mul(height)) else {
        return;
    };
    if mask_end > data.len() || header > data.len() {
        return;
    }
    for y in 0..height {
        let mask_y = if dib_height > 0 { height - 1 - y } else { y };
        for x in 0..width {
            if data[pixel_end + mask_y * row + x / 8] & (0x80 >> (x % 8)) != 0 {
                decoded.pixels[(y * width + x) * 4 + 3] = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_truncated_directories() {
        assert!(decode_ico(&[0, 0, 1, 0, 0, 0])
            .expect_err("empty")
            .contains("no images"));
        assert!(decode_ico(&[0, 0, 1, 0, 1, 0, 0])
            .expect_err("truncated")
            .contains("past end"));
    }

    #[test]
    fn rejects_entry_outside_file() {
        let mut bytes = vec![0; 22];
        bytes[2] = 1;
        bytes[4] = 1;
        bytes[18] = 255;
        assert!(decode_ico(&bytes).expect_err("outside").contains("outside"));
    }

    #[test]
    fn negative_dib_height_and_apply_mask_handle_bounds_safely() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
        let bmp_size: u32 = 40 + 4;
        let offset: u32 = 22;
        bytes.extend_from_slice(&[1, 1, 0, 0, 1, 0, 32, 0]);
        bytes.extend_from_slice(&bmp_size.to_le_bytes());
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&1i32.to_le_bytes());
        bytes.extend_from_slice(&(-2i32).to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(&[0; 24]);
        bytes.extend_from_slice(&[0x10, 0x20, 0x30, 0xff]);
        let decoded = decode_ico(&bytes).expect("top-down 32bpp ico");
        assert_eq!((decoded.width, decoded.height), (1, 1));
        assert_eq!(decoded.pixels, [0x30, 0x20, 0x10, 0xff]);

        let mut mismatched = DecodedIco {
            width: 1,
            height: 2,
            pixels: vec![0xff; 4],
        };
        apply_and_mask(&[0xff; 64], 40, 44, 1, 1, -2, &mut mismatched);
        assert_eq!(mismatched.pixels, [0xff; 4]);
    }
}
