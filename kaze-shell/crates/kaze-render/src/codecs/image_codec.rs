use crate::core::Texture;
use image::GenericImageView;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use thiserror::Error;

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
        let metadata =
            fs::metadata(path_or_data_uri).map_err(|_| "path is not a regular file".to_owned())?;
        if !metadata.is_file() || metadata.len() > MAX_IMAGE_FILE_BYTES as u64 {
            return Err("path is not a regular file".to_owned());
        }
        let file =
            File::open(path_or_data_uri).map_err(|_| "path is not a regular file".to_owned())?;
        let mut bytes = Vec::new();
        file.take((MAX_IMAGE_FILE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "path is not a regular file".to_owned())?;
        if bytes.len() > MAX_IMAGE_FILE_BYTES {
            return Err("path is not a regular file".to_owned());
        }
        bytes
    };
    let image = match image::load_from_memory(&bytes) {
        Ok(image) => image,
        Err(original) => {
            let repaired = repair_png_checksums(&bytes).ok_or_else(|| original.to_string())?;
            image::load_from_memory(&repaired).map_err(|error| error.to_string())?
        }
    };
    let decoded = image.to_rgba8();
    let w = i32::try_from(decoded.width()).map_err(|_| "invalid image dimensions".to_owned())?;
    let h = i32::try_from(decoded.height()).map_err(|_| "invalid image dimensions".to_owned())?;
    Ok((w, h, decoded.into_raw()))
}

pub fn decode_image(bytes: &[u8]) -> Result<Texture, CodecError> {
    let decoded = image::load_from_memory(bytes)?.to_rgba8();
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
    Texture::new(width, height, pixmap.data().to_vec()).ok_or(CodecError::InvalidDimensions)
}

pub fn load_icon_texture(path: &str, width: u32, height: u32) -> Option<Texture> {
    if width == 0 || height == 0 {
        return None;
    }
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
    } else if Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        let svg = std::fs::read_to_string(path).ok()?;
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
        rasterize_svg_size(&tree, width, height).ok()?
    } else {
        let image = image::open(path)
            .ok()?
            .resize_exact(width, height, image::imageops::FilterType::Triangle)
            .to_rgba8();
        Texture::new(width, height, image.into_raw())?
    };
    if let Ok(mut cache) = cache.lock() {
        cache.0.insert(key.clone(), texture.clone());
        cache.1.push_back(key);
        while cache.0.len() > 128 {
            if let Some(oldest) = cache.1.pop_front() {
                cache.0.remove(&oldest);
            }
        }
    }
    Some(texture)
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ScaledCacheKey(String, u128, u64, u32, u32);

type ScaledImageCache = Mutex<(HashMap<ScaledCacheKey, Texture>, VecDeque<ScaledCacheKey>)>;

static SCALED_IMAGE_CACHE: OnceLock<ScaledImageCache> = OnceLock::new();

pub fn load_scaled_image_texture(path: &str, max_w: u32, max_h: u32) -> Option<Texture> {
    if max_w == 0 || max_h == 0 {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key = ScaledCacheKey(path.to_owned(), modified, meta.len(), max_w, max_h);
    let cache = SCALED_IMAGE_CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        if let Some(texture) = guard.0.get(&key).cloned() {
            guard.1.retain(|entry| entry != &key);
            guard.1.push_back(key);
            return Some(texture);
        }
    }
    let image = image::open(path).ok()?;
    let (width, height) = image.dimensions();
    let scale = (max_w as f64 / width as f64)
        .min(max_h as f64 / height as f64)
        .min(1.0);
    let width = (width as f64 * scale).round().max(1.0) as u32;
    let height = (height as f64 * scale).round().max(1.0) as u32;
    let resized = image
        .resize_exact(width, height, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let texture = Texture::new(width, height, resized.into_raw())?;
    if let Ok(mut guard) = cache.lock() {
        guard.0.insert(key.clone(), texture.clone());
        guard.1.push_back(key);
        while guard.0.len() > 64 {
            if let Some(oldest) = guard.1.pop_front() {
                guard.0.remove(&oldest);
            }
        }
    }
    Some(texture)
}
