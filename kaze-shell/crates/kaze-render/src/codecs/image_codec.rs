use crate::codecs::thumbnail::ThumbnailService;
use crate::core::Texture;
use image::{GenericImageView, ImageDecoder, ImageReader, Limits};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::hash::Hash;
use std::io::{BufReader, Cursor, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use thiserror::Error;

const MAX_IMAGE_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_SVG_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_DECODE_DIM: u32 = 16_384;
const MAX_DECODE_ALLOC_BYTES: u64 = 160 * 1024 * 1024;
const MAX_SCALED_TARGET_DIM: u32 = 8192;

pub(crate) fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

pub(crate) fn open_regular_file_nonblocking(path: &Path, max_bytes: u64) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let file = options.open(path).ok()?;
    let opened_meta = file.metadata().ok()?;
    if !opened_meta.is_file() || opened_meta.len() > max_bytes {
        return None;
    }
    Some(file)
}

fn read_regular_file_bounded(path: &Path, max_bytes: usize) -> Option<Vec<u8>> {
    let file = open_regular_file_nonblocking(path, max_bytes as u64)?;
    let mut bytes = Vec::new();
    file.take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > max_bytes {
        return None;
    }
    Some(bytes)
}

fn decode_memory_limited(bytes: &[u8]) -> Result<image::DynamicImage, image::ImageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(decode_limits());
    reader.decode()
}

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("image decoding failed: {0}")]
    Image(#[from] image::ImageError),
    #[error("invalid image dimensions")]
    InvalidDimensions,
    #[error("SVG parsing failed")]
    Svg,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CacheKey(String, u32, u32);

type IconCache = Mutex<(HashMap<CacheKey, Texture>, VecDeque<CacheKey>)>;

static ICON_CACHE: OnceLock<IconCache> = OnceLock::new();

pub fn exif_orientation(bytes: &[u8]) -> u32 {
    fn u16_at(data: &[u8], offset: usize, le: bool) -> Option<u16> {
        let pair = data.get(offset..offset.checked_add(2)?)?;
        Some(if le {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        })
    }
    fn u32_at(data: &[u8], offset: usize, le: bool) -> Option<u32> {
        let quad = data.get(offset..offset.checked_add(4)?)?;
        Some(if le {
            u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]])
        } else {
            u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]])
        })
    }
    fn tiff(data: &[u8]) -> u32 {
        if data.len() < 8 {
            return 1;
        }
        let le = match &data[..2] {
            b"II" => true,
            b"MM" => false,
            _ => return 1,
        };
        if u16_at(data, 2, le) != Some(42) {
            return 1;
        }
        let Some(ifd) = u32_at(data, 4, le).and_then(|v| usize::try_from(v).ok()) else {
            return 1;
        };
        let Some(count) = u16_at(data, ifd, le) else {
            return 1;
        };
        for i in 0..usize::from(count) {
            let Some(offset) = ifd
                .checked_add(2)
                .and_then(|v| v.checked_add(i.checked_mul(12)?))
            else {
                return 1;
            };
            if data.get(offset..offset.saturating_add(12)).is_none() {
                break;
            }
            if u16_at(data, offset, le) != Some(0x0112) {
                continue;
            }
            let value = match u16_at(data, offset + 2, le) {
                Some(3) => u16_at(data, offset + 8, le).map(u32::from),
                Some(4) => u32_at(data, offset + 8, le),
                _ => None,
            };
            return value.filter(|v| (1..=8).contains(v)).unwrap_or(1);
        }
        1
    }
    fn exif_payload(data: &[u8]) -> u32 {
        tiff(data.strip_prefix(b"Exif\0\0").unwrap_or(data))
    }
    if bytes.len() >= 4 && bytes[..2] == [0xff, 0xd8] {
        let mut pos = 2usize;
        while pos.checked_add(4).is_some_and(|end| end <= bytes.len()) {
            if bytes[pos] != 0xff {
                return 1;
            }
            let marker = bytes[pos + 1];
            if marker == 0xff {
                pos += 1;
                continue;
            }
            if marker == 0xd8 || marker == 0x01 || (0xd0..=0xd9).contains(&marker) {
                pos += 2;
                continue;
            }
            if marker == 0xda {
                return 1;
            }
            let len = usize::from(u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]));
            if len < 2 || pos.checked_add(2 + len).is_none_or(|end| end > bytes.len()) {
                return 1;
            }
            if marker == 0xe1 {
                let payload = &bytes[pos + 4..pos + 2 + len];
                if payload.starts_with(b"Exif\0\0") {
                    return exif_payload(payload);
                }
            }
            pos += 2 + len;
        }
        return 1;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut pos = 8usize;
        while pos.checked_add(12).is_some_and(|end| end <= bytes.len()) {
            let len = u32_at(bytes, pos, false).and_then(|v| usize::try_from(v).ok());
            let Some(len) = len else {
                return 1;
            };
            if len > bytes.len() - pos - 12 {
                return 1;
            }
            let kind = &bytes[pos + 4..pos + 8];
            if kind == b"eXIf" {
                return exif_payload(&bytes[pos + 8..pos + 8 + len]);
            }
            if kind == b"IEND" {
                return 1;
            }
            pos += 12 + len;
        }
        return 1;
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let mut pos = 12usize;
        while pos.checked_add(8).is_some_and(|end| end <= bytes.len()) {
            let len = u32_at(bytes, pos + 4, true).and_then(|v| usize::try_from(v).ok());
            let Some(len) = len else {
                return 1;
            };
            if len > bytes.len() - pos - 8 {
                return 1;
            }
            if &bytes[pos..pos + 4] == b"EXIF" {
                return exif_payload(&bytes[pos + 8..pos + 8 + len]);
            }
            pos += 8 + len + (len & 1);
        }
    }
    1
}

pub fn apply_image_orientation(
    rgba: &[u8],
    width: i32,
    height: i32,
    orientation: i32,
) -> (i32, i32, Vec<u8>) {
    if orientation == 1 || width <= 0 || height <= 0 {
        return (width, height, rgba.to_vec());
    }
    let Some(expected) = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|n| n.checked_mul(4))
    else {
        return (width, height, rgba.to_vec());
    };
    if rgba.len() != expected {
        return (width, height, rgba.to_vec());
    }
    let w = width as isize;
    let h = height as isize;
    let (base, step_x, step_y, swap) = match orientation {
        2 => (w - 1, -1, w, false),
        3 => (w * h - 1, -1, -w, false),
        4 => (w * (h - 1), 1, -w, false),
        5 => (0, h, 1, true),
        6 => (h - 1, h, -1, true),
        7 => (w * h - 1, -h, -1, true),
        8 => (h * (w - 1), -h, 1, true),
        _ => return (width, height, rgba.to_vec()),
    };
    let mut out = vec![0; rgba.len()];
    for y in 0..height as isize {
        let mut dst = base + y * step_y;
        for x in 0..width as isize {
            let src = ((y * w + x) * 4) as usize;
            let target = (dst * 4) as usize;
            out[target..target + 4].copy_from_slice(&rgba[src..src + 4]);
            dst += step_x;
        }
    }
    if swap {
        (height, width, out)
    } else {
        (width, height, out)
    }
}

pub fn fit_image_within(width: i32, height: i32, max_width: i32, max_height: i32) -> (i32, i32) {
    if width <= 0 || height <= 0 || max_width <= 0 || max_height <= 0 {
        return (width.max(0), height.max(0));
    }
    let scale = 1.0f32
        .min(max_width as f32 / width as f32)
        .min(max_height as f32 / height as f32);
    if scale >= 1.0 {
        return (width, height);
    }
    (
        ((width as f32 * scale).round() as i32).max(1),
        ((height as f32 * scale).round() as i32).max(1),
    )
}

pub fn resize_to_rgba(
    bytes: &[u8],
    sw: i32,
    sh: i32,
    layout: &str,
    tw: i32,
    th: i32,
) -> Result<Vec<u8>, String> {
    if sw <= 0 || sh <= 0 || tw <= 0 || th <= 0 {
        return Ok(Vec::new());
    }
    const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;
    let Some(source_rgba_len) = usize::try_from(sw)
        .ok()
        .and_then(|w| usize::try_from(sh).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Err("invalid image dimensions".to_owned());
    };
    let Some(target_rgba_len) = usize::try_from(tw)
        .ok()
        .and_then(|w| usize::try_from(th).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Err("invalid image dimensions".to_owned());
    };
    if source_rgba_len > MAX_IMAGE_BYTES || target_rgba_len > MAX_IMAGE_BYTES {
        return Err("invalid image dimensions".to_owned());
    }
    let channels = match layout {
        "Rgb" => 3usize,
        "Rgba" | "RgbaPremultiplied" | "BgraPremultiplied" | "Rgbx" | "Bgrx" => 4usize,
        _ => return Err("unknown layout".to_owned()),
    };
    let Some(source_len) = usize::try_from(sw)
        .ok()
        .and_then(|w| usize::try_from(sh).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|n| n.checked_mul(channels))
    else {
        return Ok(Vec::new());
    };
    if bytes.len() < source_len {
        return Ok(Vec::new());
    }
    let mut source = Vec::with_capacity((sw as usize) * (sh as usize) * 4);
    for pixel in bytes[..source_len].chunks_exact(channels) {
        let (mut r, g, b, a) = match layout {
            "Rgb" => (pixel[0], pixel[1], pixel[2], 255),
            "BgraPremultiplied" => (pixel[2], pixel[1], pixel[0], pixel[3]),
            "Rgbx" => (pixel[0], pixel[1], pixel[2], 255),
            "Bgrx" => (pixel[2], pixel[1], pixel[0], 255),
            _ => (pixel[0], pixel[1], pixel[2], pixel[3]),
        };
        if layout == "RgbaPremultiplied" || layout == "BgraPremultiplied" {
            if a == 0 {
                r = 0;
            } else {
                r = ((u32::from(r) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
            }
        }
        let (g, b) = if layout == "RgbaPremultiplied" || layout == "BgraPremultiplied" {
            if a == 0 {
                (0, 0)
            } else {
                (
                    ((u32::from(g) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
                    ((u32::from(b) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
                )
            }
        } else {
            (g, b)
        };
        source.extend_from_slice(&[r, g, b, a]);
    }
    let image = image::RgbaImage::from_raw(sw as u32, sh as u32, source)
        .ok_or_else(|| "invalid image dimensions".to_owned())?;
    const MAX_PIXELS: usize = 64 * 1024 * 1024;
    let sw_usize = sw as usize;
    let sh_usize = sh as usize;
    let tw_usize = tw as usize;
    let th_usize = th as usize;
    if sw_usize.saturating_mul(th_usize) > MAX_PIXELS
        || tw_usize.saturating_mul(sh_usize) > MAX_PIXELS
    {
        return Err("invalid image dimensions".to_owned());
    }
    let filter = image::imageops::FilterType::CatmullRom;
    Ok(image::imageops::resize(&image, tw as u32, th as u32, filter).into_raw())
}

fn repair_png_checksums(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut repaired = bytes.to_vec();
    let mut offset = 8usize;
    loop {
        let header_end = offset.checked_add(8)?;
        if header_end > repaired.len() {
            return None;
        }
        let length = usize::try_from(u32::from_be_bytes(
            repaired[offset..offset + 4].try_into().ok()?,
        ))
        .ok()?;
        let data_end = header_end.checked_add(length)?;
        let chunk_end = data_end.checked_add(4)?;
        if chunk_end > repaired.len() {
            return None;
        }
        let mut crc = !0u32;
        for byte in &repaired[offset + 4..data_end] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb88320
                } else {
                    crc >> 1
                };
            }
        }
        repaired[data_end..chunk_end].copy_from_slice(&(!crc).to_be_bytes());
        let is_end = &repaired[offset + 4..offset + 8] == b"IEND";
        offset = chunk_end;
        if is_end {
            return Some(repaired);
        }
    }
}

pub fn load_image_file_conformance(path_or_data_uri: &str) -> Result<(i32, i32, Vec<u8>), String> {
    const MAX_IMAGE_FILE_BYTES: usize = 64 * 1024 * 1024;
    if path_or_data_uri.is_empty() {
        return Err("empty image path".to_owned());
    }
    let bytes = if path_or_data_uri
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
    {
        if path_or_data_uri.len() > MAX_IMAGE_FILE_BYTES {
            return Err("data URI exceeds maximum size".to_owned());
        }
        let comma = path_or_data_uri
            .find(',')
            .ok_or_else(|| "data URI is missing payload separator".to_owned())?;
        let header = &path_or_data_uri[5..comma];
        let payload = &path_or_data_uri[comma + 1..];
        let base64 = header
            .split(';')
            .any(|part| part.trim().eq_ignore_ascii_case("base64"));
        let mut decoded = Vec::new();
        let raw = payload.as_bytes();
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'%' {
                if i + 2 >= raw.len() {
                    return Err("data URI has truncated percent escape".to_owned());
                }
                let hex = |b: u8| -> Option<u8> {
                    match b {
                        b'0'..=b'9' => Some(b - b'0'),
                        b'a'..=b'f' => Some(b - b'a' + 10),
                        b'A'..=b'F' => Some(b - b'A' + 10),
                        _ => None,
                    }
                };
                let hi = hex(raw[i + 1])
                    .ok_or_else(|| "data URI has invalid percent escape".to_owned())?;
                let lo = hex(raw[i + 2])
                    .ok_or_else(|| "data URI has invalid percent escape".to_owned())?;
                decoded.push((hi << 4) | lo);
                i += 3;
            } else {
                decoded.push(raw[i]);
                i += 1;
            }
        }
        if base64 {
            let mut out = Vec::new();
            let mut q = Vec::new();
            let mut finished = false;
            for ch in decoded {
                if matches!(ch, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c') {
                    continue;
                }
                if finished {
                    return Err("data URI has trailing base64 data after padding".to_owned());
                }
                let value = match ch {
                    b'A'..=b'Z' => (ch - b'A') as i32,
                    b'a'..=b'z' => (ch - b'a' + 26) as i32,
                    b'0'..=b'9' => (ch - b'0' + 52) as i32,
                    b'+' => 62,
                    b'/' => 63,
                    b'=' => -2,
                    _ => return Err("data URI has invalid base64 data".to_owned()),
                };
                q.push(value);
                if q.len() == 4 {
                    if q[0] < 0 || q[1] < 0 {
                        return Err("data URI has invalid base64 padding".to_owned());
                    }
                    out.push(((q[0] << 2) | (q[1] >> 4)) as u8);
                    if q[2] == -2 {
                        if q[3] != -2 {
                            return Err("data URI has invalid base64 padding".to_owned());
                        }
                        finished = true;
                    } else if q[2] < 0 {
                        return Err("data URI has invalid base64 padding".to_owned());
                    } else {
                        out.push((((q[1] & 15) << 4) | (q[2] >> 2)) as u8);
                        if q[3] == -2 {
                            finished = true;
                        } else if q[3] < 0 {
                            return Err("data URI has invalid base64 padding".to_owned());
                        } else {
                            out.push((((q[2] & 3) << 6) | q[3]) as u8);
                        }
                    }
                    q.clear();
                }
            }
            if !q.is_empty() {
                if q.len() == 1 || q[0] < 0 || q[1] < 0 {
                    return Err("data URI has incomplete base64 data".to_owned());
                }
                out.push(((q[0] << 2) | (q[1] >> 4)) as u8);
                if q.len() == 3 {
                    if q[2] < 0 {
                        return Err("data URI has invalid base64 padding".to_owned());
                    }
                    out.push((((q[1] & 15) << 4) | (q[2] >> 2)) as u8);
                }
            }
            out
        } else {
            decoded
        }
    } else {
        read_regular_file_bounded(Path::new(path_or_data_uri), MAX_IMAGE_FILE_BYTES)
            .ok_or_else(|| "path is not a regular file".to_owned())?
    };
    let image = match decode_memory_limited(&bytes) {
        Ok(image) => image,
        Err(original) => {
            let repaired = repair_png_checksums(&bytes).ok_or_else(|| original.to_string())?;
            decode_memory_limited(&repaired).map_err(|error| error.to_string())?
        }
    };
    let decoded = image.to_rgba8();
    let w = i32::try_from(decoded.width()).map_err(|_| "invalid image dimensions".to_owned())?;
    let h = i32::try_from(decoded.height()).map_err(|_| "invalid image dimensions".to_owned())?;
    Ok((w, h, decoded.into_raw()))
}

pub fn decode_image(bytes: &[u8]) -> Result<Texture, CodecError> {
    let decoded = decode_memory_limited(bytes)?.to_rgba8();
    Texture::new(decoded.width(), decoded.height(), decoded.into_raw())
        .ok_or(CodecError::InvalidDimensions)
}

pub fn rasterize_svg(svg: &str, scale: f32) -> Result<Texture, CodecError> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|_| CodecError::Svg)?;
    let scale = if scale.is_finite() {
        scale.max(0.01)
    } else {
        1.0
    };
    let width = (tree.size().width() * scale).ceil().clamp(1.0, 8192.0) as u32;
    let height = (tree.size().height() * scale).ceil().clamp(1.0, 8192.0) as u32;
    rasterize_svg_size(&tree, width, height)
}

fn rasterize_svg_size(
    tree: &resvg::usvg::Tree,
    width: u32,
    height: u32,
) -> Result<Texture, CodecError> {
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or(CodecError::InvalidDimensions)?;
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / tree.size().width(),
        height as f32 / tree.size().height(),
    );
    resvg::render(tree, transform, &mut pixmap.as_mut());
    let mut pixels = pixmap.data().to_vec();
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((u32::from(px[0]) * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((u32::from(px[1]) * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((u32::from(px[2]) * 255 + a / 2) / a).min(255) as u8;
        }
    }
    Texture::new(width, height, pixels).ok_or(CodecError::InvalidDimensions)
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn ensure(&mut self, bits: u8) -> Option<()> {
        while self.bit_count < bits {
            let byte = *self.data.get(self.pos)?;
            self.pos += 1;
            self.bit_buf |= u32::from(byte) << self.bit_count;
            self.bit_count += 8;
        }
        Some(())
    }

    fn read_bits(&mut self, bits: u8) -> Option<u32> {
        if bits == 0 {
            return Some(0);
        }
        self.ensure(bits)?;
        let mask = (1_u32 << bits) - 1;
        let val = self.bit_buf & mask;
        self.bit_buf >>= bits;
        self.bit_count -= bits;
        Some(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bit_count % 8;
        self.bit_buf >>= drop_bits;
        self.bit_count -= drop_bits;
    }

    fn read_u16_aligned(&mut self) -> Option<u16> {
        self.align_byte();
        if self.bit_count >= 16 {
            let v = (self.bit_buf & 0xffff) as u16;
            self.bit_buf >>= 16;
            self.bit_count -= 16;
            return Some(v);
        }
        let mut bytes = [0_u8; 2];
        for slot in &mut bytes {
            *slot = if self.bit_count >= 8 {
                let b = (self.bit_buf & 0xff) as u8;
                self.bit_buf >>= 8;
                self.bit_count -= 8;
                b
            } else {
                let b = *self.data.get(self.pos)?;
                self.pos += 1;
                b
            };
        }
        Some(u16::from_le_bytes(bytes))
    }
}

struct HuffmanTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTable {
    fn from_lengths(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0_u16; 16];
        for &len in lengths {
            if len > 15 {
                return None;
            }
            if len > 0 {
                counts[usize::from(len)] = counts[usize::from(len)].checked_add(1)?;
            }
        }
        let mut offsets = [0_u16; 16];
        let mut total = 0_u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total = total.checked_add(counts[bits])?;
        }
        let mut symbols = vec![0_u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = usize::from(offsets[usize::from(len)]);
                offsets[usize::from(len)] += 1;
                *symbols.get_mut(idx)? = u16::try_from(sym).ok()?;
            }
        }
        Some(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Option<u16> {
        let mut code = 0_i32;
        let mut first = 0_i32;
        let mut index = 0_i32;
        for len in 1..16 {
            code |= i32::try_from(reader.read_bits(1)?).ok()?;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return self
                    .symbols
                    .get(usize::try_from(index + (code - first)).ok()?)
                    .copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

fn fixed_huffman_tables() -> Option<(HuffmanTable, HuffmanTable)> {
    let mut lit_lengths = [0_u8; 288];
    lit_lengths[..144].fill(8);
    lit_lengths[144..256].fill(9);
    lit_lengths[256..280].fill(7);
    lit_lengths[280..288].fill(8);
    let dist_lengths = [5_u8; 32];
    Some((
        HuffmanTable::from_lengths(&lit_lengths)?,
        HuffmanTable::from_lengths(&dist_lengths)?,
    ))
}

fn dynamic_huffman_tables(reader: &mut BitReader<'_>) -> Option<(HuffmanTable, HuffmanTable)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = usize::try_from(reader.read_bits(5)?).ok()? + 257;
    let hdist = usize::try_from(reader.read_bits(5)?).ok()? + 1;
    let hclen = usize::try_from(reader.read_bits(4)?).ok()? + 4;
    if hlit > 286 || hdist > 30 {
        return None;
    }
    let mut cl_lengths = [0_u8; 19];
    for &idx in ORDER.iter().take(hclen) {
        cl_lengths[idx] = u8::try_from(reader.read_bits(3)?).ok()?;
    }
    let cl_table = HuffmanTable::from_lengths(&cl_lengths)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_table.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths.last()?;
                let repeat = usize::try_from(reader.read_bits(2)?).ok()? + 3;
                lengths.resize(lengths.len().saturating_add(repeat).min(total), prev);
            }
            17 => {
                let repeat = usize::try_from(reader.read_bits(3)?).ok()? + 3;
                lengths.resize(lengths.len().saturating_add(repeat).min(total), 0);
            }
            18 => {
                let repeat = usize::try_from(reader.read_bits(7)?).ok()? + 11;
                lengths.resize(lengths.len().saturating_add(repeat).min(total), 0);
            }
            _ => return None,
        }
    }
    if lengths.len() != total {
        return None;
    }
    Some((
        HuffmanTable::from_lengths(&lengths[..hlit])?,
        HuffmanTable::from_lengths(&lengths[hlit..])?,
    ))
}

fn inflate_deflate(data: &[u8]) -> Option<Vec<u8>> {
    const MAX_UNCOMPRESSED_SVGZ: usize = 16 * 1024 * 1024;
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    let mut reader = BitReader::new(data);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                let len = reader.read_u16_aligned()?;
                let nlen = reader.read_u16_aligned()?;
                if len ^ nlen != 0xffff {
                    return None;
                }
                let len = usize::from(len);
                if out.len().saturating_add(len) > MAX_UNCOMPRESSED_SVGZ {
                    return None;
                }
                for _ in 0..len {
                    let byte = u8::try_from(reader.read_bits(8)?).ok()?;
                    out.push(byte);
                }
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    fixed_huffman_tables()?
                } else {
                    dynamic_huffman_tables(&mut reader)?
                };
                loop {
                    let sym = lit_table.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= MAX_UNCOMPRESSED_SVGZ {
                            return None;
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let len_idx = usize::from(sym.checked_sub(257)?);
                        let base_len = usize::from(*LEN_BASE.get(len_idx)?);
                        let extra_len =
                            usize::try_from(reader.read_bits(*LEN_EXTRA.get(len_idx)?)?).ok()?;
                        let length = base_len + extra_len;
                        let dist_sym = usize::from(dist_table.decode(&mut reader)?);
                        let base_dist = usize::from(*DIST_BASE.get(dist_sym)?);
                        let extra_dist =
                            usize::try_from(reader.read_bits(*DIST_EXTRA.get(dist_sym)?)?).ok()?;
                        let distance = base_dist + extra_dist;
                        if distance == 0
                            || distance > out.len()
                            || out.len().saturating_add(length) > MAX_UNCOMPRESSED_SVGZ
                        {
                            return None;
                        }
                        for _ in 0..length {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return None,
        }
        if bfinal == 1 {
            break;
        }
    }
    Some(out)
}

fn decompress_gzip(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 18 || bytes[0] != 0x1f || bytes[1] != 0x8b || bytes[2] != 0x08 {
        return None;
    }
    let flags = bytes[3];
    let mut pos = 10_usize;
    if flags & 0x04 != 0 {
        let xlen = usize::from(u16::from_le_bytes([*bytes.get(pos)?, *bytes.get(pos + 1)?]));
        pos = pos.checked_add(2)?.checked_add(xlen)?;
    }
    if flags & 0x08 != 0 {
        while *bytes.get(pos)? != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x10 != 0 {
        while *bytes.get(pos)? != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x02 != 0 {
        pos = pos.checked_add(2)?;
    }
    if pos >= bytes.len().saturating_sub(8) {
        return None;
    }
    inflate_deflate(&bytes[pos..bytes.len() - 8])
}

fn read_svg_string(path: &str) -> Option<String> {
    let bytes = read_regular_file_bounded(Path::new(path), MAX_SVG_FILE_BYTES)?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let decompressed = decompress_gzip(&bytes)?;
        String::from_utf8(decompressed).ok()
    } else {
        String::from_utf8(bytes).ok()
    }
}

fn is_svg_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("svgz"))
}

pub fn load_icon_texture(path: &str, width: u32, height: u32) -> Option<Texture> {
    if width == 0 || height == 0 {
        return None;
    }
    let width = width.min(MAX_SCALED_TARGET_DIM);
    let height = height.min(MAX_SCALED_TARGET_DIM);
    let key = CacheKey(path.to_owned(), width, height);
    let cache = ICON_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut cache) = cache.lock() {
        if let Some(texture) = cache.0.get(&key).cloned() {
            cache.1.retain(|entry| entry != &key);
            cache.1.push_back(key);
            return Some(texture);
        }
    }
    let texture = if (path == "kaze-shell" || path.ends_with("kaze-shell.svg"))
        && !Path::new(path).is_file()
    {
        let tree = resvg::usvg::Tree::from_str(
            crate::icons::KAZE_MARK_SVG,
            &resvg::usvg::Options::default(),
        )
        .ok()?;
        rasterize_svg_size(&tree, width, height).ok()?
    } else if is_svg_path(path) {
        let svg = read_svg_string(path)?;
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
        rasterize_svg_size(&tree, width, height).ok()?
    } else {
        let image = decode_dynamic_image_oriented(Path::new(path))?
            .resize_exact(width, height, image::imageops::FilterType::Triangle)
            .to_rgba8();
        Texture::new(width, height, image.into_raw())?
    };
    if let Ok(mut cache) = cache.lock() {
        cache.0.insert(key.clone(), texture.clone());
        cache.1.retain(|entry| entry != &key);
        cache.1.push_back(key);
        let (ref mut map, ref mut order) = *cache;
        trim_lru_map(
            map,
            order,
            ICON_CACHE_MAX_ENTRIES,
            ICON_CACHE_MAX_BYTES,
            1,
            |tex| tex.pixels.len(),
        );
    }
    Some(texture)
}

const ICON_CACHE_MAX_ENTRIES: usize = 32;
const ICON_CACHE_MAX_BYTES: usize = 1024 * 1024;
const SCALED_CACHE_MAX_ENTRIES: usize = 48;
const SCALED_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;
const IDLE_SCALED_KEEP_MAX_ITEM_BYTES: usize = 256 * 1024;
const IDLE_SCALED_CACHE_MAX_ENTRIES: usize = 16;
const IDLE_SCALED_CACHE_MAX_BYTES: usize = 512 * 1024;
const IDLE_ICON_CACHE_MAX_ENTRIES: usize = 8;
const IDLE_ICON_CACHE_MAX_BYTES: usize = 256 * 1024;
const PROCESSED_CACHE_MAX_ENTRIES: usize = 1;
const PROCESSED_CACHE_MAX_BYTES: usize = 12 * 1024 * 1024;

fn trim_glibc_heap() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

fn trim_lru_map<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    order: &mut VecDeque<K>,
    max_entries: usize,
    max_bytes: usize,
    min_entries: usize,
    bytes_of: impl Fn(&V) -> usize,
) {
    let mut total_bytes: usize = map.values().map(&bytes_of).sum();
    while map.len() > max_entries || (map.len() > min_entries && total_bytes > max_bytes) {
        let Some(oldest) = order.pop_front() else {
            break;
        };
        if let Some(removed) = map.remove(&oldest) {
            total_bytes = total_bytes.saturating_sub(bytes_of(&removed));
        }
    }
}

pub fn trim_image_caches() {
    if let Some(cache) = PROCESSED_IMAGE_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.0.clear();
            guard.1.clear();
            guard.0.shrink_to_fit();
            guard.1.shrink_to_fit();
        }
    }
    if let Some(cache) = SCALED_IMAGE_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            let (ref mut map, ref mut order) = *guard;
            map.retain(|_, opt| {
                opt.as_ref()
                    .is_some_and(|t| t.pixels.len() <= IDLE_SCALED_KEEP_MAX_ITEM_BYTES)
            });
            order.retain(|key| map.contains_key(key));
            trim_lru_map(
                map,
                order,
                IDLE_SCALED_CACHE_MAX_ENTRIES,
                IDLE_SCALED_CACHE_MAX_BYTES,
                0,
                |opt| opt.as_ref().map_or(0, |t| t.pixels.len()),
            );
            map.shrink_to_fit();
            order.shrink_to_fit();
        }
    }
    if let Some(cache) = ICON_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            let (ref mut map, ref mut order) = *guard;
            trim_lru_map(
                map,
                order,
                IDLE_ICON_CACHE_MAX_ENTRIES,
                IDLE_ICON_CACHE_MAX_BYTES,
                0,
                |tex| tex.pixels.len(),
            );
            map.shrink_to_fit();
            order.shrink_to_fit();
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ScaledCacheKey(String, u128, u64, u32, u32, bool);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ProcessedCacheKey(String, u128, u64, u32, u32, u64);

type ScaledImageCache = Mutex<(
    HashMap<ScaledCacheKey, Option<Texture>>,
    VecDeque<ScaledCacheKey>,
)>;

type ProcessedImageCache = Mutex<(
    HashMap<ProcessedCacheKey, Option<Texture>>,
    VecDeque<ProcessedCacheKey>,
)>;

static SCALED_IMAGE_CACHE: OnceLock<ScaledImageCache> = OnceLock::new();
static PROCESSED_IMAGE_CACHE: OnceLock<ProcessedImageCache> = OnceLock::new();

type AsyncWakeup = Arc<dyn Fn() + Send + Sync>;
type ProcessImageFn = Box<dyn FnOnce(&Texture) -> Option<Texture> + Send + 'static>;
type ProcessDynamicImageFn =
    Box<dyn FnOnce(&image::DynamicImage) -> Option<Texture> + Send + 'static>;

enum AsyncJob {
    Scaled(ScaledCacheKey),
    Processed {
        key: ProcessedCacheKey,
        process: ProcessImageFn,
    },
    ProcessedDynamic {
        key: ProcessedCacheKey,
        process: ProcessDynamicImageFn,
    },
}

struct AsyncDecodeState {
    queue: VecDeque<AsyncJob>,
    in_flight_scaled: HashSet<ScaledCacheKey>,
    in_flight_processed: HashSet<ProcessedCacheKey>,
    worker_running: bool,
    wakeup: Option<AsyncWakeup>,
}

struct AsyncDecoder {
    state: Mutex<AsyncDecodeState>,
    cv: Condvar,
}

static ASYNC_DECODER: OnceLock<AsyncDecoder> = OnceLock::new();

fn async_decoder() -> &'static AsyncDecoder {
    ASYNC_DECODER.get_or_init(|| AsyncDecoder {
        state: Mutex::new(AsyncDecodeState {
            queue: VecDeque::new(),
            in_flight_scaled: HashSet::new(),
            in_flight_processed: HashSet::new(),
            worker_running: false,
            wakeup: None,
        }),
        cv: Condvar::new(),
    })
}

pub fn set_async_image_wakeup(wakeup: Option<AsyncWakeup>) {
    if let Ok(mut guard) = async_decoder().state.lock() {
        guard.wakeup = wakeup;
    }
}

pub fn decode_dynamic_image_oriented(path: &Path) -> Option<image::DynamicImage> {
    let file = open_regular_file_nonblocking(path, MAX_IMAGE_FILE_BYTES as u64)?;
    let mut reader = ImageReader::new(BufReader::new(file));
    if let Ok(format) = image::ImageFormat::from_path(path) {
        reader.set_format(format);
    }
    let mut reader = reader.with_guessed_format().ok()?;
    reader.limits(decode_limits());
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Some(image)
}

pub fn decode_image_file_oriented(path: &Path) -> Option<Texture> {
    let rgba = decode_dynamic_image_oriented(path)?.into_rgba8();
    let (w, h) = rgba.dimensions();
    Texture::new(w, h, rgba.into_raw())
}

fn decode_svg_scaled(path: &str, max_w: u32, max_h: u32, cover: bool) -> Option<Texture> {
    let svg = read_svg_string(path)?;
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let tw = tree.size().width().max(1.0);
    let th = tree.size().height().max(1.0);
    let max_w = max_w.clamp(1, 8192);
    let max_h = max_h.clamp(1, 8192);
    if cover {
        let scale = (max_w as f32 / tw).max(max_h as f32 / th);
        let rw = (tw * scale)
            .round()
            .clamp((max_w as f32).min(8192.0), 8192.0) as u32;
        let rh = (th * scale)
            .round()
            .clamp((max_h as f32).min(8192.0), 8192.0) as u32;
        let full = rasterize_svg_size(&tree, rw, rh).ok()?;
        if full.width == max_w && full.height == max_h {
            return Some(full);
        }
        let img = image::RgbaImage::from_raw(full.width, full.height, full.pixels.to_vec())?;
        let x0 = full.width.saturating_sub(max_w) / 2;
        let y0 = full.height.saturating_sub(max_h) / 2;
        let cropped = image::imageops::crop_imm(&img, x0, y0, max_w, max_h).to_image();
        Texture::new(max_w, max_h, cropped.into_raw())
    } else {
        let scale = (max_w as f32 / tw).min(max_h as f32 / th);
        let w = (tw * scale).round().clamp(1.0, 8192.0) as u32;
        let h = (th * scale).round().clamp(1.0, 8192.0) as u32;
        rasterize_svg_size(&tree, w, h).ok()
    }
}

fn decode_scaled_now(path: &str, max_w: u32, max_h: u32, cover: bool) -> Option<Texture> {
    let max_w = max_w.clamp(1, MAX_SCALED_TARGET_DIM);
    let max_h = max_h.clamp(1, MAX_SCALED_TARGET_DIM);
    let disk_path = if cover {
        ThumbnailService::disk_cache_path(Path::new(path), max_w, max_h, true)
    } else {
        None
    };
    if let Some(cached) = disk_path
        .as_deref()
        .and_then(ThumbnailService::load_cached_thumbnail)
    {
        return Some(cached);
    }
    let texture = if is_svg_path(path) {
        decode_svg_scaled(path, max_w, max_h, cover)?
    } else {
        let image = decode_dynamic_image_oriented(Path::new(path))?;
        let resized = if cover {
            image
                .resize_to_fill(max_w, max_h, image::imageops::FilterType::Triangle)
                .to_rgba8()
        } else {
            let (width, height) = image.dimensions();
            if width == 0 || height == 0 {
                return None;
            }
            let scale = (max_w as f64 / width as f64)
                .min(max_h as f64 / height as f64)
                .min(1.0);
            let width = (width as f64 * scale).round().max(1.0) as u32;
            let height = (height as f64 * scale).round().max(1.0) as u32;
            image
                .resize_exact(width, height, image::imageops::FilterType::Triangle)
                .to_rgba8()
        };
        let (w, h) = resized.dimensions();
        Texture::new(w, h, resized.into_raw())?
    };
    if let Some(cache_path) = disk_path.as_deref() {
        let _ = ThumbnailService::store_cached_thumbnail(cache_path, &texture);
    }
    Some(texture)
}

fn store_scaled_cache(key: ScaledCacheKey, texture: Option<Texture>) {
    let cache = SCALED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        guard.0.insert(key.clone(), texture);
        guard.1.retain(|entry| entry != &key);
        guard.1.push_back(key);
        let (ref mut map, ref mut order) = *guard;
        trim_lru_map(
            map,
            order,
            SCALED_CACHE_MAX_ENTRIES,
            SCALED_CACHE_MAX_BYTES,
            1,
            |opt| opt.as_ref().map_or(0, |t| t.pixels.len()),
        );
    }
}

fn store_processed_cache(key: ProcessedCacheKey, texture: Option<Texture>) {
    let cache = PROCESSED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        guard.0.insert(key.clone(), texture);
        guard.1.retain(|entry| entry != &key);
        guard.1.push_back(key);
        let (ref mut map, ref mut order) = *guard;
        trim_lru_map(
            map,
            order,
            PROCESSED_CACHE_MAX_ENTRIES,
            PROCESSED_CACHE_MAX_BYTES,
            1,
            |opt| opt.as_ref().map_or(0, |t| t.pixels.len()),
        );
    }
}

fn enqueue_async_decode(key: ScaledCacheKey) -> bool {
    let dec = async_decoder();
    let Ok(mut guard) = dec.state.lock() else {
        return false;
    };
    if guard.wakeup.is_none() {
        return false;
    }
    if guard.in_flight_scaled.insert(key.clone()) {
        guard.queue.push_back(AsyncJob::Scaled(key.clone()));
        if !guard.worker_running {
            guard.worker_running = true;
            if std::thread::Builder::new()
                .name("kaze-img-dec".to_owned())
                .spawn(run_async_decode_worker)
                .is_err()
            {
                guard.worker_running = false;
                guard.queue.pop_back();
                guard.in_flight_scaled.remove(&key);
                return false;
            }
        } else {
            dec.cv.notify_one();
        }
    } else if !guard.worker_running && !guard.queue.is_empty() {
        guard.worker_running = true;
        if std::thread::Builder::new()
            .name("kaze-img-dec".to_owned())
            .spawn(run_async_decode_worker)
            .is_err()
        {
            guard.worker_running = false;
            return false;
        }
    }
    true
}

fn enqueue_async_processed<F>(key: ProcessedCacheKey, process: F) -> Result<(), F>
where
    F: FnOnce(&Texture) -> Option<Texture> + Send + 'static,
{
    let dec = async_decoder();
    let Ok(mut guard) = dec.state.lock() else {
        return Err(process);
    };
    if guard.wakeup.is_none() {
        return Err(process);
    }
    if guard.in_flight_processed.insert(key.clone()) {
        if !guard.worker_running {
            guard.worker_running = true;
            if std::thread::Builder::new()
                .name("kaze-img-dec".to_owned())
                .spawn(run_async_decode_worker)
                .is_err()
            {
                guard.worker_running = false;
                guard.in_flight_processed.remove(&key);
                return Err(process);
            }
        }
        guard.queue.push_back(AsyncJob::Processed {
            key,
            process: Box::new(process),
        });
        dec.cv.notify_one();
    } else if !guard.worker_running && !guard.queue.is_empty() {
        guard.worker_running = true;
        if std::thread::Builder::new()
            .name("kaze-img-dec".to_owned())
            .spawn(run_async_decode_worker)
            .is_err()
        {
            guard.worker_running = false;
            return Err(process);
        }
    }
    Ok(())
}

fn enqueue_async_processed_dynamic<F>(key: ProcessedCacheKey, process: F) -> Result<(), F>
where
    F: FnOnce(&image::DynamicImage) -> Option<Texture> + Send + 'static,
{
    let dec = async_decoder();
    let Ok(mut guard) = dec.state.lock() else {
        return Err(process);
    };
    if guard.wakeup.is_none() {
        return Err(process);
    }
    if guard.in_flight_processed.insert(key.clone()) {
        if !guard.worker_running {
            guard.worker_running = true;
            if std::thread::Builder::new()
                .name("kaze-img-dec".to_owned())
                .spawn(run_async_decode_worker)
                .is_err()
            {
                guard.worker_running = false;
                guard.in_flight_processed.remove(&key);
                return Err(process);
            }
        }
        guard.queue.push_back(AsyncJob::ProcessedDynamic {
            key,
            process: Box::new(process),
        });
        dec.cv.notify_one();
    } else if !guard.worker_running && !guard.queue.is_empty() {
        guard.worker_running = true;
        if std::thread::Builder::new()
            .name("kaze-img-dec".to_owned())
            .spawn(run_async_decode_worker)
            .is_err()
        {
            guard.worker_running = false;
            return Err(process);
        }
    }
    Ok(())
}

struct WorkerRunningGuard {
    active: bool,
}

impl WorkerRunningGuard {
    fn new() -> Self {
        Self { active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for WorkerRunningGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        if let Ok(mut guard) = async_decoder().state.lock() {
            guard.worker_running = false;
        }
    }
}

fn run_async_decode_worker() {
    let dec = async_decoder();
    let mut running_guard = WorkerRunningGuard::new();
    loop {
        let next = {
            let Ok(mut guard) = dec.state.lock() else {
                return;
            };
            if guard.queue.is_empty() {
                let waited = dec.cv.wait_timeout(guard, Duration::from_millis(1500));
                let Ok((g, _)) = waited else {
                    return;
                };
                guard = g;
            }
            match guard.queue.pop_front() {
                Some(job) => job,
                None => {
                    guard.worker_running = false;
                    running_guard.disarm();
                    drop(guard);
                    trim_glibc_heap();
                    return;
                }
            }
        };
        let wakeup = match next {
            AsyncJob::Scaled(key) => {
                let texture = catch_unwind(AssertUnwindSafe(|| {
                    decode_scaled_now(&key.0, key.3, key.4, key.5)
                }))
                .ok()
                .flatten();
                store_scaled_cache(key.clone(), texture);
                let Ok(mut guard) = dec.state.lock() else {
                    return;
                };
                guard.in_flight_scaled.remove(&key);
                guard.wakeup.clone()
            }
            AsyncJob::Processed { key, process } => {
                let texture = catch_unwind(AssertUnwindSafe(|| {
                    decode_image_file_oriented(Path::new(&key.0))
                        .and_then(|source| process(&source))
                }))
                .ok()
                .flatten();
                store_processed_cache(key.clone(), texture);
                trim_glibc_heap();
                let Ok(mut guard) = dec.state.lock() else {
                    return;
                };
                guard.in_flight_processed.remove(&key);
                guard.wakeup.clone()
            }
            AsyncJob::ProcessedDynamic { key, process } => {
                let texture = catch_unwind(AssertUnwindSafe(|| {
                    decode_dynamic_image_oriented(Path::new(&key.0))
                        .and_then(|image| process(&image))
                }))
                .ok()
                .flatten();
                store_processed_cache(key.clone(), texture);
                trim_glibc_heap();
                let Ok(mut guard) = dec.state.lock() else {
                    return;
                };
                guard.in_flight_processed.remove(&key);
                guard.wakeup.clone()
            }
        };
        if let Some(cb) = wakeup {
            let _ = catch_unwind(AssertUnwindSafe(|| cb()));
        }
    }
}

fn file_stat_key(path: &str) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((modified, meta.len()))
}

fn load_scaled_internal(
    path: &str,
    max_w: u32,
    max_h: u32,
    cover: bool,
    sync_only: bool,
) -> Option<Texture> {
    if max_w == 0 || max_h == 0 {
        return None;
    }
    let max_w = max_w.min(MAX_SCALED_TARGET_DIM);
    let max_h = max_h.min(MAX_SCALED_TARGET_DIM);
    let (modified, len) = file_stat_key(path)?;
    let key = ScaledCacheKey(path.to_owned(), modified, len, max_w, max_h, cover);
    let cache = SCALED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        if let Some(entry) = guard.0.get(&key).cloned() {
            guard.1.retain(|item| item != &key);
            guard.1.push_back(key);
            return entry;
        }
    }
    if !sync_only && enqueue_async_decode(key.clone()) {
        return None;
    }
    let texture = decode_scaled_now(path, max_w, max_h, cover);
    store_scaled_cache(key, texture.clone());
    texture
}

pub fn load_icon_texture_async(path: &str, width: u32, height: u32) -> Option<Texture> {
    if width == 0 || height == 0 {
        return None;
    }
    if (path == "kaze-shell" || path.ends_with("kaze-shell.svg")) && !Path::new(path).is_file() {
        return load_icon_texture(path, width, height);
    }
    load_scaled_internal(path, width, height, false, false)
}

pub fn load_scaled_image_texture(path: &str, max_w: u32, max_h: u32) -> Option<Texture> {
    load_scaled_internal(path, max_w, max_h, false, false)
}

pub fn load_scaled_image_texture_sync(path: &str, max_w: u32, max_h: u32) -> Option<Texture> {
    load_scaled_internal(path, max_w, max_h, false, true)
}

pub fn load_cover_thumbnail(path: &str, out_w: u32, out_h: u32) -> Option<Texture> {
    load_scaled_internal(path, out_w, out_h, true, false)
}

pub fn load_processed_image_async<F>(
    path: &str,
    tag: u64,
    width: u32,
    height: u32,
    process: F,
) -> Option<Texture>
where
    F: FnOnce(&Texture) -> Option<Texture> + Send + 'static,
{
    let (modified, len) = file_stat_key(path)?;
    let key = ProcessedCacheKey(path.to_owned(), modified, len, width, height, tag);
    let cache = PROCESSED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        if let Some(entry) = guard.0.get(&key).cloned() {
            guard.1.retain(|item| item != &key);
            guard.1.push_back(key);
            return entry;
        }
    }
    let process = match enqueue_async_processed(key.clone(), process) {
        Ok(()) => return None,
        Err(process) => process,
    };
    let texture = decode_image_file_oriented(Path::new(path)).and_then(|source| process(&source));
    store_processed_cache(key, texture.clone());
    texture
}

pub fn load_processed_dynamic_image_async<F>(
    path: &str,
    tag: u64,
    width: u32,
    height: u32,
    process: F,
) -> Option<Texture>
where
    F: FnOnce(&image::DynamicImage) -> Option<Texture> + Send + 'static,
{
    let (modified, len) = file_stat_key(path)?;
    let key = ProcessedCacheKey(path.to_owned(), modified, len, width, height, tag);
    let cache = PROCESSED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        if let Some(entry) = guard.0.get(&key).cloned() {
            guard.1.retain(|item| item != &key);
            guard.1.push_back(key);
            return entry;
        }
    }
    let process = match enqueue_async_processed_dynamic(key.clone(), process) {
        Ok(()) => return None,
        Err(process) => process,
    };
    let texture = decode_dynamic_image_oriented(Path::new(path)).and_then(|image| process(&image));
    store_processed_cache(key, texture.clone());
    texture
}

pub fn load_image_async(path: &str) -> Option<Texture> {
    load_processed_image_async(path, 0, 0, 0, |texture| Some(texture.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_ASYNC_LOCK: Mutex<()> = Mutex::new(());

    fn crc32_ieee(bytes: &[u8]) -> u32 {
        let mut crc = !0_u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn wrap_gzip_stored(payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0, 0xff];
        let len = u16::try_from(payload.len()).expect("short payload");
        out.push(0x01);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(payload);
        out.extend_from_slice(&crc32_ieee(payload).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out
    }

    #[test]
    fn svgz_and_async_icon_decode_wake_callback() {
        let _test_guard = TEST_ASYNC_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().expect("tempdir");
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"><rect width=\"16\" height=\"16\" fill=\"#00ff00\"/></svg>";
        let svgz_path = dir.path().join("icon.svgz");
        fs::write(&svgz_path, wrap_gzip_stored(svg.as_bytes())).expect("write svgz");
        let svgz_str = svgz_path.to_str().expect("utf8 path");

        let sync_tex = load_icon_texture(svgz_str, 24, 24).expect("sync svgz icon");
        assert_eq!((sync_tex.width, sync_tex.height), (24, 24));
        assert_eq!(sync_tex.pixels[1], 255);

        let png_path = dir.path().join("wall.png");
        image::RgbaImage::from_pixel(16, 12, image::Rgba([10, 20, 30, 255]))
            .save(&png_path)
            .expect("save png");
        let png_str = png_path.to_str().expect("utf8 png path");

        let woke = Arc::new(AtomicUsize::new(0));
        let woke_ref = Arc::clone(&woke);
        set_async_image_wakeup(Some(Arc::new(move || {
            woke_ref.fetch_add(1, Ordering::SeqCst);
        })));

        assert!(load_icon_texture_async(svgz_str, 32, 32).is_none());
        let mut loaded_icon = None;
        for _ in 0..100 {
            if let Some(tex) = load_icon_texture_async(svgz_str, 32, 32) {
                loaded_icon = Some(tex);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let icon = loaded_icon.expect("async svgz icon decoded");
        assert_eq!((icon.width, icon.height), (32, 32));
        assert!(woke.load(Ordering::SeqCst) >= 1);

        assert!(load_processed_image_async(png_str, 7, 8, 6, |src| {
            Texture::new(8, 6, vec![src.pixels[0]; 8 * 6 * 4])
        })
        .is_none());
        let mut loaded_wall = None;
        for _ in 0..100 {
            if let Some(tex) = load_processed_image_async(png_str, 7, 8, 6, |src| {
                Texture::new(8, 6, vec![src.pixels[0]; 8 * 6 * 4])
            }) {
                loaded_wall = Some(tex);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let wall = loaded_wall.expect("async processed wallpaper decoded");
        assert_eq!((wall.width, wall.height), (8, 6));
        assert_eq!(wall.pixels[0], 10);

        set_async_image_wakeup(None);
    }

    #[test]
    fn decode_svg_scaled_clamps_requests_over_8192_without_panicking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1000\" height=\"1\"><rect width=\"1000\" height=\"1\" fill=\"#ff0000\"/></svg>";
        let svg_path = dir.path().join("wide.svg");
        fs::write(&svg_path, svg).expect("write svg");
        let svg_str = svg_path.to_str().expect("utf8 path");

        let cover_tex = decode_svg_scaled(svg_str, 10000, 1, true).expect("cover over 8192");
        assert_eq!((cover_tex.width, cover_tex.height), (8192, 1));

        let fit_tex = decode_svg_scaled(svg_str, 10000, 1, false).expect("fit over 8192");
        assert!(fit_tex.width <= 8192 && fit_tex.height <= 8192);
    }

    #[test]
    fn rasterize_svg_returns_straight_rgba_for_semitransparent_fill() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><rect width=\"4\" height=\"4\" fill=\"#ff0000\" fill-opacity=\"0.5\"/></svg>";
        let tex = rasterize_svg(svg, 1.0).expect("rasterize svg");
        let px = &tex.pixels[0..4];
        assert!(px[0] >= 250);
        assert_eq!(px[1], 0);
        assert_eq!(px[2], 0);
        assert!((126..=129).contains(&px[3]));
    }

    #[test]
    fn processed_dynamic_cache_evicts_to_cap_and_trims() {
        let _test_guard = TEST_ASYNC_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().expect("tempdir");
        let p1 = dir.path().join("one.jpg");
        let p2 = dir.path().join("two.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([12, 34, 56]))
            .save(&p1)
            .expect("save p1");
        image::RgbImage::from_pixel(8, 8, image::Rgb([78, 90, 12]))
            .save(&p2)
            .expect("save p2");
        set_async_image_wakeup(None);
        let t1 =
            load_processed_dynamic_image_async(p1.to_str().expect("p1 str"), 11, 8, 8, |img| {
                let rgb = img.as_rgb8()?;
                let px = rgb.get_pixel(0, 0).0;
                Texture::new(1, 1, vec![px[0], px[1], px[2], 255])
            })
            .expect("dynamic sync p1");
        assert_eq!((t1.width, t1.height, t1.pixels[3]), (1, 1, 255));
        let _t2 =
            load_processed_dynamic_image_async(p2.to_str().expect("p2 str"), 12, 8, 8, |img| {
                let rgb = img.as_rgb8()?;
                let px = rgb.get_pixel(0, 0).0;
                Texture::new(1, 1, vec![px[0], px[1], px[2], 255])
            })
            .expect("dynamic sync p2");
        if let Some(cache) = PROCESSED_IMAGE_CACHE.get() {
            let guard = cache.lock().expect("lock processed");
            assert!(guard.0.len() <= PROCESSED_CACHE_MAX_ENTRIES);
        }
        trim_image_caches();
        if let Some(cache) = PROCESSED_IMAGE_CACHE.get() {
            let guard = cache.lock().expect("lock processed after trim");
            assert_eq!(guard.0.len(), 0);
        }
    }

    fn png_header_bomb(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(17);
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(&ihdr);
        out.extend_from_slice(&crc32_ieee(&ihdr).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IEND");
        out.extend_from_slice(&crc32_ieee(b"IEND").to_be_bytes());
        out
    }

    #[test]
    fn oversized_png_dimensions_are_rejected_and_async_worker_survives_job_panic() {
        let _test_guard = TEST_ASYNC_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().expect("tempdir");
        let bomb_bytes = png_header_bomb(32_768, 32_768);
        assert!(decode_image(&bomb_bytes).is_err());

        let bomb_path = dir.path().join("bomb.png");
        fs::write(&bomb_path, &bomb_bytes).expect("write bomb");
        let bomb_str = bomb_path.to_str().expect("bomb path");
        assert!(load_image_file_conformance(bomb_str).is_err());
        assert!(decode_dynamic_image_oriented(&bomb_path).is_none());
        assert!(load_icon_texture(bomb_str, 32, 32).is_none());
        assert!(read_svg_string(dir.path().to_str().expect("dir path")).is_none());

        let good_path = dir.path().join("good.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([5, 6, 7, 255]))
            .save(&good_path)
            .expect("save good");
        let good_str = good_path.to_str().expect("good path");

        let woke = Arc::new(AtomicUsize::new(0));
        let woke_ref = Arc::clone(&woke);
        set_async_image_wakeup(Some(Arc::new(move || {
            woke_ref.fetch_add(1, Ordering::SeqCst);
        })));
        assert!(load_processed_image_async(good_str, 901, 4, 4, |_| {
            panic!("simulated async processor panic");
        })
        .is_none());
        for _ in 0..200 {
            if woke.load(Ordering::SeqCst) >= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(woke.load(Ordering::SeqCst) >= 1);

        assert!(load_processed_image_async(good_str, 902, 4, 4, |src| Some(src.clone())).is_none());
        let mut recovered = None;
        for _ in 0..200 {
            if let Some(tex) =
                load_processed_image_async(good_str, 902, 4, 4, |src| Some(src.clone()))
            {
                recovered = Some(tex);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let tex = recovered.expect("async decode worker recovered after job panic");
        assert_eq!(tex.pixels[0], 5);
        set_async_image_wakeup(None);

        let dec = async_decoder();
        let mut guard = dec
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev_running = guard.worker_running;
        guard.worker_running = true;
        drop(guard);
        let mut disarmed = WorkerRunningGuard::new();
        disarmed.disarm();
        drop(disarmed);
        let mut guard = dec
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(guard.worker_running);
        guard.worker_running = prev_running;
        drop(guard);

        let cb_calls = Arc::new(AtomicUsize::new(0));
        let cb_ref = Arc::clone(&cb_calls);
        set_async_image_wakeup(Some(Arc::new(move || {
            let n = cb_ref.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                panic!("simulated wakeup callback panic");
            }
        })));
        assert!(load_processed_image_async(good_str, 903, 4, 4, |src| Some(src.clone())).is_none());
        assert!(load_processed_image_async(good_str, 904, 4, 4, |src| Some(src.clone())).is_none());
        let mut after_cb_panic = None;
        for _ in 0..200 {
            if let Some(tex) =
                load_processed_image_async(good_str, 904, 4, 4, |src| Some(src.clone()))
            {
                after_cb_panic = Some(tex);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            after_cb_panic
                .expect("worker drained queue after panicking wakeup callback")
                .pixels[0],
            5
        );
        assert!(cb_calls.load(Ordering::SeqCst) >= 2);
        set_async_image_wakeup(None);

        #[cfg(unix)]
        {
            let fifo_path = dir.path().join("trap.fifo");
            let c_fifo = std::ffi::CString::new(fifo_path.to_str().expect("fifo utf8"))
                .expect("fifo cstring");
            assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
            let fifo_str = fifo_path.to_str().expect("fifo str");
            assert!(decode_dynamic_image_oriented(&fifo_path).is_none());
            assert!(read_svg_string(fifo_str).is_none());
            assert!(load_image_file_conformance(fifo_str).is_err());
        }
    }
}
