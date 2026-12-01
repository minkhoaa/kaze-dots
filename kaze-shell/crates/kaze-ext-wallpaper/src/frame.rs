use crate::decode;
use crate::extract_dynamic_palette_with_seed;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};
use kaze_core::config::WallpaperFillMode;
use kaze_core::wallpaper_render::{validate_dimensions, OverviewBackdrop};
use kaze_core::{Color, ResolvedPalette};
use std::path::Path;

pub type WallpaperFrame = (String, u32, u32, Vec<u8>);

/// Output dimensions and origin in the compositor's logical coordinate space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperOutput {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

pub fn load_wallpaper_job(
    path: &Path,
    outputs: &[(String, u32, u32)],
    extract_palette: bool,
) -> Result<(Option<ResolvedPalette>, Vec<WallpaperFrame>), String> {
    let outputs = outputs
        .iter()
        .map(|(name, width, height)| WallpaperOutput {
            name: name.clone(),
            width: *width,
            height: *height,
            x: 0,
            y: 0,
        })
        .collect::<Vec<_>>();
    load_wallpaper_job_with_layout(
        path,
        &outputs,
        extract_palette,
        WallpaperFillMode::Fill,
        Color::rgba(0, 0, 0, 255),
    )
}

/// Decode once and prepare opaque, native little-endian wl_shm frames on the worker.
pub fn load_wallpaper_job_with_layout(
    path: &Path,
    outputs: &[WallpaperOutput],
    extract_palette: bool,
    fill_mode: WallpaperFillMode,
    background: Color,
) -> Result<(Option<ResolvedPalette>, Vec<WallpaperFrame>), String> {
    load_wallpaper_job_with_seed(path, outputs, extract_palette, fill_mode, background)
        .map(|loaded| (loaded.palette, loaded.frames))
}

pub struct WallpaperJobOutput {
    pub palette: Option<ResolvedPalette>,
    pub seed: Option<Color>,
    pub frames: Vec<WallpaperFrame>,
}

pub fn load_wallpaper_job_with_seed(
    path: &Path,
    outputs: &[WallpaperOutput],
    extract_palette: bool,
    fill_mode: WallpaperFillMode,
    background: Color,
) -> Result<WallpaperJobOutput, String> {
    let outputs = outputs
        .iter()
        .filter(|output| output.width > 0 && output.height > 0 && output.name != "kaze-share")
        .collect::<Vec<_>>();
    for output in &outputs {
        validate_dimensions(output.width, output.height)?;
    }
    if let Some(color) = decode::solid_color(path)? {
        let palette = ResolvedPalette::from_seed(format!("Dynamic:{}", color.to_hex_rgb()), color);
        let frames = outputs
            .into_iter()
            .map(|output| make_frame(output, solid_frame(output.width, output.height, color)))
            .collect();
        return Ok(WallpaperJobOutput {
            palette: Some(palette),
            seed: Some(color),
            frames,
        });
    }

    let image = decode::decode(path)?;
    validate_dimensions(image.width(), image.height())?;
    let (palette, seed) = extract_palette
        .then(|| {
            extract_dynamic_palette_with_seed(
                &image,
                path.file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Wallpaper"),
            )
        })
        .unzip();
    let frames = if fill_mode == WallpaperFillMode::Span {
        let rgba = image.into_rgba8();
        let bounds = SpanBounds::new(&outputs);
        outputs
            .into_iter()
            .map(|output| make_frame(output, span_frame(&rgba, bounds, output, background)))
            .collect()
    } else {
        outputs
            .into_iter()
            .map(|output| {
                make_frame(
                    output,
                    scale_to_bgra(&image, output.width, output.height, fill_mode, background),
                )
            })
            .collect()
    };
    Ok(WallpaperJobOutput {
        palette,
        seed,
        frames,
    })
}

fn make_frame(output: &WallpaperOutput, frame: Vec<u8>) -> WallpaperFrame {
    (output.name.clone(), output.width, output.height, frame)
}

pub fn cover_scale_to_bgra(img: &DynamicImage, width: u32, height: u32) -> Vec<u8> {
    scale_to_bgra(
        img,
        width,
        height,
        WallpaperFillMode::Fill,
        Color::rgba(0, 0, 0, 255),
    )
}

pub fn scale_to_bgra(
    img: &DynamicImage,
    width: u32,
    height: u32,
    mode: WallpaperFillMode,
    background: Color,
) -> Vec<u8> {
    if validate_dimensions(width, height).is_err() || img.width() == 0 || img.height() == 0 {
        return Vec::new();
    }
    let scaled = match mode {
        WallpaperFillMode::Fill | WallpaperFillMode::Span => cover_resize(img, width, height),
        WallpaperFillMode::Fit => img.resize(width, height, FilterType::Triangle),
        WallpaperFillMode::Stretch => img.resize_exact(width, height, FilterType::Triangle),
        WallpaperFillMode::Center | WallpaperFillMode::Tile => {
            return place_image(
                &img.to_rgba8(),
                width,
                height,
                mode == WallpaperFillMode::Tile,
                background,
            );
        }
    };
    if let DynamicImage::ImageRgb8(rgb) = &scaled {
        if rgb.width() == width && rgb.height() == height {
            let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
            for &[r, g, b] in rgb.as_raw().as_chunks::<3>().0 {
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
            return bgra;
        }
    }
    place_image(&scaled.into_rgba8(), width, height, false, background)
}

fn cover_resize(img: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    let (source_width, source_height) = (img.width(), img.height());
    let equal_width = u64::from(width) * u64::from(source_height);
    let equal_height = u64::from(height) * u64::from(source_width);
    let (cx, cy, crop_width, crop_height) = match equal_width.cmp(&equal_height) {
        std::cmp::Ordering::Equal => (0, 0, source_width, source_height),
        std::cmp::Ordering::Less => {
            let crop_width = equal_width.div_ceil(u64::from(height)) as u32;
            (
                (source_width - crop_width) / 2,
                0,
                crop_width,
                source_height,
            )
        }
        std::cmp::Ordering::Greater => {
            let crop_height = equal_height.div_ceil(u64::from(width)) as u32;
            (
                0,
                (source_height - crop_height) / 2,
                source_width,
                crop_height,
            )
        }
    };
    // Avoid `crop_imm()` allocating a second 4K buffer before downscaling.
    match img {
        DynamicImage::ImageRgb8(rgb) => {
            let sub = rgb.view(cx, cy, crop_width, crop_height);
            DynamicImage::ImageRgb8(imageops::resize(&*sub, width, height, FilterType::Triangle))
        }
        DynamicImage::ImageRgba8(rgba) => {
            let sub = rgba.view(cx, cy, crop_width, crop_height);
            DynamicImage::ImageRgba8(imageops::resize(&*sub, width, height, FilterType::Triangle))
        }
        _ => img.crop_imm(cx, cy, crop_width, crop_height).resize_exact(
            width,
            height,
            FilterType::Triangle,
        ),
    }
}

fn place_image(img: &RgbaImage, width: u32, height: u32, tile: bool, background: Color) -> Vec<u8> {
    let mut bgra = solid_frame(width, height, background);
    if tile {
        for (y, row) in bgra.chunks_exact_mut(width as usize * 4).enumerate() {
            let source_y = y as u32 % img.height();
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = opaque_bgra(*img.get_pixel(x as u32 % img.width(), source_y), background);
            }
        }
        return bgra;
    }
    let src_x = img.width().saturating_sub(width) / 2;
    let src_y = img.height().saturating_sub(height) / 2;
    let dst_x = width.saturating_sub(img.width()) / 2;
    let dst_y = height.saturating_sub(img.height()) / 2;
    let copy_width = width.min(img.width());
    let copy_height = height.min(img.height());
    for y in 0..copy_height {
        let row_start = ((dst_y + y) as usize * width as usize + dst_x as usize) * 4;
        let row_end = row_start + copy_width as usize * 4;
        for (x, pixel) in bgra[row_start..row_end]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *pixel = opaque_bgra(*img.get_pixel(src_x + x as u32, src_y + y), background);
        }
    }
    bgra
}

fn solid_frame(width: u32, height: u32, color: Color) -> Vec<u8> {
    [color.b, color.g, color.r, 255].repeat(width as usize * height as usize)
}

fn opaque_bgra(rgba: Rgba<u8>, background: Color) -> [u8; 4] {
    let [r, g, b, a] = rgba.0;
    if a == 255 {
        return [b, g, r, 255];
    }
    let alpha = u16::from(a);
    let composite =
        |fg, bg| ((u16::from(fg) * alpha + u16::from(bg) * (255 - alpha) + 127) / 255) as u8;
    [
        composite(b, background.b),
        composite(g, background.g),
        composite(r, background.r),
        255,
    ]
}

#[derive(Clone, Copy)]
struct SpanBounds {
    left: i64,
    top: i64,
    width: i64,
    height: i64,
}

impl SpanBounds {
    fn new(outputs: &[&WallpaperOutput]) -> Self {
        let left = outputs
            .iter()
            .map(|output| i64::from(output.x))
            .min()
            .unwrap_or(0);
        let top = outputs
            .iter()
            .map(|output| i64::from(output.y))
            .min()
            .unwrap_or(0);
        let right = outputs
            .iter()
            .map(|output| i64::from(output.x) + i64::from(output.width))
            .max()
            .unwrap_or(0);
        let bottom = outputs
            .iter()
            .map(|output| i64::from(output.y) + i64::from(output.height))
            .max()
            .unwrap_or(0);
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }
}

fn span_frame(
    img: &RgbaImage,
    bounds: SpanBounds,
    output: &WallpaperOutput,
    background: Color,
) -> Vec<u8> {
    // Map each output into one center-cropped image. Sampling only the output
    // rectangles avoids allocating the potentially sparse bounding rectangle.
    let scale = (bounds.width as f64 / f64::from(img.width()))
        .max(bounds.height as f64 / f64::from(img.height()));
    let offset_x = (f64::from(img.width()) - bounds.width as f64 / scale) * 0.5;
    let offset_y = (f64::from(img.height()) - bounds.height as f64 / scale) * 0.5;
    let axis = |origin: i64, offset: f64, index: u32, size: u32| {
        let position = (offset + (origin as f64 + f64::from(index) + 0.5) / scale - 0.5)
            .clamp(0.0, f64::from(size - 1));
        let lower = position as u32;
        let upper = (lower + 1).min(size - 1);
        let weight = ((position - f64::from(lower)) * 256.0).round() as u16;
        (lower, upper, weight)
    };
    let x_start = i64::from(output.x) - bounds.left;
    let y_start = i64::from(output.y) - bounds.top;
    let columns = (0..output.width)
        .map(|x| axis(x_start, offset_x, x, img.width()))
        .collect::<Vec<_>>();
    let mut bgra = Vec::with_capacity(output.width as usize * output.height as usize * 4);
    for y in 0..output.height {
        let (low_y, high_y, y_weight) = axis(y_start, offset_y, y, img.height());
        for &(low_x, high_x, x_weight) in &columns {
            let top = interpolate(
                img.get_pixel(low_x, low_y).0,
                img.get_pixel(high_x, low_y).0,
                x_weight,
            );
            let bottom = interpolate(
                img.get_pixel(low_x, high_y).0,
                img.get_pixel(high_x, high_y).0,
                x_weight,
            );
            bgra.extend_from_slice(&opaque_bgra(
                Rgba(interpolate(top, bottom, y_weight)),
                background,
            ));
        }
    }
    bgra
}

fn interpolate(a: [u8; 4], b: [u8; 4], weight: u16) -> [u8; 4] {
    std::array::from_fn(|channel| {
        ((u16::from(a[channel]) * (256 - weight) + u16::from(b[channel]) * weight + 128) >> 8) as u8
    })
}

/// Blur and darken on a compact worker-generated frame. BGRA channel ordering
/// is preserved through imageops, which filters each color channel separately.
pub fn prepare_overview(width: u32, height: u32, bgra: &[u8]) -> Option<OverviewBackdrop> {
    validate_dimensions(width, height).ok()?;
    if bgra.len() != width as usize * height as usize * 4 {
        return None;
    }
    let divisor = width.max(height).div_ceil(192).max(1);
    let (small_width, small_height) = (width.div_ceil(divisor), height.div_ceil(divisor));
    let reduced = RgbaImage::from_fn(small_width, small_height, |x, y| {
        let x = x * divisor;
        let y = y * divisor;
        let mut channels = [0u32; 3];
        let mut count = 0;
        // Three samples per axis are sufficient before the low-resolution blur.
        let step = (divisor / 3).max(1) as usize;
        for sample_y in (y..(y + divisor).min(height)).step_by(step) {
            for sample_x in (x..(x + divisor).min(width)).step_by(step) {
                let index = (sample_y as usize * width as usize + sample_x as usize) * 4;
                for channel in 0..3 {
                    channels[channel] += u32::from(bgra[index + channel]);
                }
                count += 1;
            }
        }
        let [b, g, r] = channels.map(|sum| (sum * 65 / (count * 100)) as u8);
        Rgba([b, g, r, 255])
    });
    let blurred = imageops::blur(&reduced, 2.8);
    OverviewBackdrop::from_bgra(small_width, small_height, blurred.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_source_is_exact_bgra_and_always_has_a_palette() {
        let (palette, buffers) = load_wallpaper_job(
            Path::new("color:#1A2B3C"),
            &[("DP-1".into(), 3, 2), ("kaze-share".into(), 5, 5)],
            false,
        )
        .expect("solid source");
        assert_eq!(palette.expect("solid palette").name, "Dynamic:#1a2b3c");
        assert_eq!(
            buffers,
            [("DP-1".into(), 3, 2, [0x3c, 0x2b, 0x1a, 255].repeat(6))]
        );
        let loaded = load_wallpaper_job_with_seed(
            Path::new("color:#1A2B3C"),
            &[],
            false,
            WallpaperFillMode::Fill,
            Color::TRANSPARENT,
        )
        .expect("solid seed");
        assert_eq!(loaded.seed, Some(Color::rgba(0x1a, 0x2b, 0x3c, 255)));
        assert_eq!(
            loaded.palette.expect("solid palette").name,
            "Dynamic:#1a2b3c"
        );
        for invalid in [
            "color:#\u{3b1}\u{3b2}ff",
            "color:#aabbccdd",
            "color:AABBCC",
            "color:#am0def",
        ] {
            assert!(
                load_wallpaper_job(Path::new(invalid), &[], true).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn fit_center_tile_stretch_and_fill_have_distinct_placement() {
        let background = Color::rgba(0, 0, 7, 255);
        let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(2, 1, |x, _| {
            Rgba([if x == 0 { 250 } else { 40 }, 0, 0, 255])
        }));
        let red = [0, 0, 250, 255];
        let dark_red = [0, 0, 40, 255];
        let bgra = [7, 0, 0, 255];
        let fill = |mode| scale_to_bgra(&image, 4, 4, mode, background);
        let fit = fill(WallpaperFillMode::Fit);
        let center = fill(WallpaperFillMode::Center);
        let tile = fill(WallpaperFillMode::Tile);
        let stretch = fill(WallpaperFillMode::Stretch);
        let cover = fill(WallpaperFillMode::Fill);
        assert_eq!(&fit[..4], &bgra);
        assert_eq!(&fit[16..20], &red);
        assert_eq!(&center[16..32], &[bgra, red, dark_red, bgra].concat());
        assert_eq!(&tile[..16], &[red, dark_red, red, dark_red].concat());
        assert_eq!(&stretch[..4], &red);
        assert_eq!(&stretch[12..16], &dark_red);
        assert!(!cover.as_chunks::<4>().0.contains(&bgra));
        assert_ne!(cover, stretch);
    }

    #[test]
    fn cover_crops_extreme_aspect_ratios_before_scaling() {
        let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(16_384, 1, |x, _| {
            if (8_191..=8_192).contains(&x) {
                Rgba([123, 34, 56, 255])
            } else {
                Rgba([0, 0, 0, 255])
            }
        }));
        let frame = cover_scale_to_bgra(&image, 810, 1080);
        assert_eq!(frame.len(), 810 * 1080 * 4);
        assert!(frame
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [56, 34, 123, 255]));
    }

    #[test]
    fn span_samples_one_image_across_negative_output_coordinates() {
        let image =
            RgbaImage::from_fn(8, 2, |x, y| Rgba([(x * 30) as u8, (y * 50) as u8, 15, 255]));
        let left = WallpaperOutput {
            name: "left".into(),
            width: 4,
            height: 2,
            x: -4,
            y: -1,
        };
        let right = WallpaperOutput {
            name: "right".into(),
            x: 0,
            ..left.clone()
        };
        let bounds = SpanBounds::new(&[&left, &right]);
        let left_pixels = span_frame(&image, bounds, &left, Color::TRANSPARENT);
        let right_pixels = span_frame(&image, bounds, &right, Color::TRANSPARENT);
        assert_eq!(&left_pixels[12..16], &[15, 0, 90, 255]);
        assert_eq!(&right_pixels[..4], &[15, 0, 120, 255]);
        assert_eq!(&right_pixels[28..32], &[15, 50, 210, 255]);
    }

    #[test]
    fn compact_blurred_backdrop_preserves_channel_order_and_darkens() {
        let (width, height) = (560, 420);
        let input = [75, 110, 230, 255].repeat(width as usize * height as usize);
        let overview = prepare_overview(width, height, &input).expect("overview");
        assert_eq!(overview.dimensions(), (187, 140));
        assert!(overview
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [48, 71, 149, 255]));
        assert!(prepare_overview(width, height, &input[..4]).is_none());
    }

    #[test]
    fn optional_decoder_reads_avif_and_heif_or_reports_unavailability() {
        for file in ["solid.avif", "solid.heic"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(file);
            decode::validate(&path).expect("recognized container");
            match decode::decode(&path) {
                Ok(image) => {
                    assert_eq!((image.width(), image.height()), (64, 64), "{file}");
                    let image = image.into_rgba8();
                    let [r, g, b, a] = image.get_pixel(32, 32).0;
                    assert!(
                        r.abs_diff(160) <= 12
                            && g.abs_diff(46) <= 12
                            && b.abs_diff(22) <= 12
                            && a == 255,
                        "{file}: {r} {g} {b} {a}"
                    );
                }
                Err(error)
                    if error.contains("support requires libheif")
                        || error.contains("No decoding plugin installed")
                        || error.contains("No matching decoder") => {}
                Err(error) => panic!("{file}: {error}"),
            }
        }
    }
}
