use std::io::Cursor;
use std::path::Path;

use kaze_core::util::file_utils::read_regular_file_bounded;

use crate::scheme::{is_material_scheme, Scheme};

pub const TARGET_SIZE: usize = 112;
const MAX_IMAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_DIM: u32 = 16_384;
const MAX_IMAGE_ALLOC_BYTES: u64 = 160 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedImage {
    pub rgb: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

fn triangle_kernel(x: f32) -> f32 {
    let ax = x.abs();
    if ax < 1.0 {
        1.0 - ax
    } else {
        0.0
    }
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 255.0) + 0.5).floor() as u8
}

fn vertical_box_sample_u8_to_f32(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst: &mut [f32],
    dst_h: usize,
) {
    let epsilon = 1.0e-12_f64;
    let factor = dst_h as f64 / src_h as f64;
    let scale = (1.0 / factor + epsilon).max(1.0);
    let support = (scale * 0.5).max(0.5);

    for outy in 0..dst_h {
        let bisect = (outy as f64 + 0.5) / factor + epsilon;
        let start = (bisect - support + 0.5).max(0.0) as usize;
        let stop = (bisect + support + 0.5).min(src_h as f64) as usize;
        if stop <= start {
            continue;
        }
        let weight = 1.0 / (stop - start) as f32;
        for x in 0..src_w {
            let mut t0 = 0.0_f32;
            let mut t1 = 0.0_f32;
            let mut t2 = 0.0_f32;
            let mut t3 = 0.0_f32;
            for i in start..stop {
                let idx = (i * src_w + x) * 4;
                t0 += src[idx] as f32 * weight;
                t1 += src[idx + 1] as f32 * weight;
                t2 += src[idx + 2] as f32 * weight;
                t3 += src[idx + 3] as f32 * weight;
            }
            let didx = (outy * src_w + x) * 4;
            dst[didx] = t0;
            dst[didx + 1] = t1;
            dst[didx + 2] = t2;
            dst[didx + 3] = t3;
        }
    }
}

fn horizontal_box_sample_f32_to_u8(
    src: &[f32],
    src_w: usize,
    src_h: usize,
    dst: &mut [u8],
    dst_w: usize,
) {
    let epsilon = 1.0e-12_f64;
    let factor = dst_w as f64 / src_w as f64;
    let scale = (1.0 / factor + epsilon).max(1.0);
    let support = (scale * 0.5).max(0.5);

    for outx in 0..dst_w {
        let bisect = (outx as f64 + 0.5) / factor + epsilon;
        let start = (bisect - support + 0.5).max(0.0) as usize;
        let stop = (bisect + support + 0.5).min(src_w as f64) as usize;
        if stop <= start {
            continue;
        }
        let weight = 1.0 / (stop - start) as f32;
        for y in 0..src_h {
            let mut t0 = 0.0_f32;
            let mut t1 = 0.0_f32;
            let mut t2 = 0.0_f32;
            let mut t3 = 0.0_f32;
            for i in start..stop {
                let idx = (y * src_w + i) * 4;
                t0 += src[idx] * weight;
                t1 += src[idx + 1] * weight;
                t2 += src[idx + 2] * weight;
                t3 += src[idx + 3] * weight;
            }
            let didx = (y * dst_w + outx) * 4;
            dst[didx] = to_u8(t0);
            dst[didx + 1] = to_u8(t1);
            dst[didx + 2] = to_u8(t2);
            dst[didx + 3] = to_u8(t3);
        }
    }
}

fn vertical_sample_u8_to_f32(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst: &mut [f32],
    dst_h: usize,
) {
    let ratio = src_h as f32 / dst_h as f32;
    let sratio = ratio.max(1.0);
    let src_support = sratio;
    let mut ws = Vec::new();

    for outy in 0..dst_h {
        let inputy_orig = (outy as f32 + 0.5) * ratio;
        let left = (inputy_orig - src_support)
            .floor()
            .max(0.0)
            .min((src_h - 1) as f32) as usize;
        let right = (inputy_orig + src_support)
            .ceil()
            .max((left + 1) as f32)
            .min(src_h as f32) as usize;
        let inputy = inputy_orig - 0.5;

        ws.clear();
        let mut sum = 0.0_f32;
        for i in left..right {
            let w = triangle_kernel((i as f32 - inputy) / sratio);
            ws.push(w);
            sum += w;
        }
        if sum > 0.0 {
            for w in &mut ws {
                *w /= sum;
            }
        }

        for x in 0..src_w {
            let mut t0 = 0.0_f32;
            let mut t1 = 0.0_f32;
            let mut t2 = 0.0_f32;
            let mut t3 = 0.0_f32;
            for (k, &w) in ws.iter().enumerate() {
                let idx = ((left + k) * src_w + x) * 4;
                t0 += src[idx] as f32 * w;
                t1 += src[idx + 1] as f32 * w;
                t2 += src[idx + 2] as f32 * w;
                t3 += src[idx + 3] as f32 * w;
            }
            let didx = (outy * src_w + x) * 4;
            dst[didx] = t0;
            dst[didx + 1] = t1;
            dst[didx + 2] = t2;
            dst[didx + 3] = t3;
        }
    }
}

fn horizontal_sample_f32_to_u8(
    src: &[f32],
    src_w: usize,
    src_h: usize,
    dst: &mut [u8],
    dst_w: usize,
) {
    let ratio = src_w as f32 / dst_w as f32;
    let sratio = ratio.max(1.0);
    let src_support = sratio;
    let mut ws = Vec::new();

    for outx in 0..dst_w {
        let inputx_orig = (outx as f32 + 0.5) * ratio;
        let left = (inputx_orig - src_support)
            .floor()
            .max(0.0)
            .min((src_w - 1) as f32) as usize;
        let right = (inputx_orig + src_support)
            .ceil()
            .max((left + 1) as f32)
            .min(src_w as f32) as usize;
        let inputx = inputx_orig - 0.5;

        ws.clear();
        let mut sum = 0.0_f32;
        for i in left..right {
            let w = triangle_kernel((i as f32 - inputx) / sratio);
            ws.push(w);
            sum += w;
        }
        if sum > 0.0 {
            for w in &mut ws {
                *w /= sum;
            }
        }

        for y in 0..src_h {
            let mut t0 = 0.0_f32;
            let mut t1 = 0.0_f32;
            let mut t2 = 0.0_f32;
            let mut t3 = 0.0_f32;
            for (k, &w) in ws.iter().enumerate() {
                let idx = (y * src_w + (left + k)) * 4;
                t0 += src[idx] * w;
                t1 += src[idx + 1] * w;
                t2 += src[idx + 2] * w;
                t3 += src[idx + 3] * w;
            }
            let didx = (y * dst_w + outx) * 4;
            dst[didx] = to_u8(t0);
            dst[didx + 1] = to_u8(t1);
            dst[didx + 2] = to_u8(t2);
            dst[didx + 3] = to_u8(t3);
        }
    }
}

pub fn resize_rgba_to_112_rgb(
    src_rgba: &[u8],
    src_w: usize,
    src_h: usize,
    scheme: Scheme,
) -> Result<LoadedImage, String> {
    if src_w == 0 || src_h == 0 {
        return Err("invalid image dimensions".to_owned());
    }
    let src_len = src_w
        .checked_mul(src_h)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow".to_owned())?;
    if src_rgba.len() < src_len {
        return Err("rgba buffer too small".to_owned());
    }

    let tmp_len = src_w
        .checked_mul(TARGET_SIZE * 4)
        .ok_or_else(|| "image dimensions overflow".to_owned())?;
    let mut tmp = vec![0.0_f32; tmp_len];
    let mut dst_rgba = vec![0_u8; TARGET_SIZE * TARGET_SIZE * 4];
    if is_material_scheme(scheme) {
        vertical_sample_u8_to_f32(src_rgba, src_w, src_h, &mut tmp, TARGET_SIZE);
        horizontal_sample_f32_to_u8(&tmp, src_w, TARGET_SIZE, &mut dst_rgba, TARGET_SIZE);
    } else {
        vertical_box_sample_u8_to_f32(src_rgba, src_w, src_h, &mut tmp, TARGET_SIZE);
        horizontal_box_sample_f32_to_u8(&tmp, src_w, TARGET_SIZE, &mut dst_rgba, TARGET_SIZE);
    }

    let mut rgb = vec![0_u8; TARGET_SIZE * TARGET_SIZE * 3];
    for i in 0..(TARGET_SIZE * TARGET_SIZE) {
        rgb[i * 3] = dst_rgba[i * 4];
        rgb[i * 3 + 1] = dst_rgba[i * 4 + 1];
        rgb[i * 3 + 2] = dst_rgba[i * 4 + 2];
    }

    Ok(LoadedImage {
        rgb,
        width: TARGET_SIZE,
        height: TARGET_SIZE,
    })
}

pub fn load_and_resize_bytes(bytes: &[u8], scheme: Scheme) -> Result<LoadedImage, String> {
    if bytes.is_empty() {
        return Err("empty image file".to_owned());
    }
    let decoded = if bytes.starts_with(&[0, 0, 1, 0]) {
        let ico = crate::ico_decoder::decode_ico(bytes)?;
        image::RgbaImage::from_raw(ico.width as u32, ico.height as u32, ico.pixels)
            .map(image::DynamicImage::ImageRgba8)
            .ok_or_else(|| "invalid ICO dimensions".to_owned())?
    } else {
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|err| format!("failed to detect image format: {err}"))?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_DIM);
        limits.max_image_height = Some(MAX_IMAGE_DIM);
        limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|err| format!("failed to decode image: {err}"))?
    };
    let rgba = decoded.into_rgba8();
    let (w, h) = rgba.dimensions();
    resize_rgba_to_112_rgb(rgba.as_raw(), w as usize, h as usize, scheme)
}

pub fn load_and_resize(path: impl AsRef<Path>, scheme: Scheme) -> Result<LoadedImage, String> {
    let bytes = read_regular_file_bounded(path.as_ref(), MAX_IMAGE_FILE_BYTES, false)
        .map_err(|_| "cannot open file".to_owned())?;
    load_and_resize_bytes(&bytes, scheme)
}
