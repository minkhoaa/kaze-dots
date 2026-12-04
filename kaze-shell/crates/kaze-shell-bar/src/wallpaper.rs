use std::sync::Mutex;
use std::time::SystemTime;

use image::{ImageDecoder, ImageReader, RgbaImage};
use kaze_render::core::styles::{ColorF, FillStyle, ImageFitMode, ImageStyle, Mat3, RectStyle};
use kaze_render::core::Texture;
use kaze_render::{Color, PaintOp, PaintScene, Rect, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperFillMode {
    Fill,
    Fit,
    Center,
    Stretch,
    Tile,
}

#[derive(PartialEq)]
struct TextureKey {
    path: String,
    size: (u32, u32),
    mode: WallpaperFillMode,
    letterbox: Option<Color>,
    modified: SystemTime,
    bytes: u64,
}

static WALLPAPER_TEXTURE: Mutex<Vec<(TextureKey, Texture)>> = Mutex::new(Vec::new());

pub fn wallpaper_scene(
    width: u32,
    height: u32,
    path: Option<&str>,
    mode: WallpaperFillMode,
    fallback: Color,
) -> Scene {
    let size = (width.max(1), height.max(1));
    let texture = path.and_then(|path| wallpaper_texture(path, size, mode, fallback));
    Scene::from_paint_scene(wallpaper_paint(size, texture, fallback))
}

fn wallpaper_texture(
    path: &str,
    size: (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
) -> Option<Texture> {
    let meta = std::fs::metadata(path).ok()?;
    let key = meta.modified().ok().map(|modified| TextureKey {
        path: path.to_owned(),
        size,
        mode,
        letterbox: matches!(mode, WallpaperFillMode::Center | WallpaperFillMode::Fit)
            .then_some(fallback),
        modified,
        bytes: meta.len(),
    });
    if let Some(texture) = key.as_ref().and_then(|lookup| {
        let mut cache = WALLPAPER_TEXTURE.lock().ok()?;
        let pos = cache
            .iter()
            .position(|(cached_key, _)| cached_key == lookup)?;
        let entry = cache.remove(pos);
        let tex = entry.1.clone();
        cache.push(entry);
        Some(tex)
    }) {
        return Some(texture);
    }

    let mut decoder = ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let texture = sample_wallpaper(&image.into_rgba8(), size, mode, fallback)?;
    if let (Some(key), Ok(mut cache)) = (key, WALLPAPER_TEXTURE.lock()) {
        cache.retain(|(cached_key, _)| cached_key != &key);
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push((key, texture.clone()));
    }
    Some(texture)
}

#[derive(Clone, Copy)]
struct LinearTap {
    first: usize,
    second: usize,
    fraction: f64,
}

fn axis_taps(
    screen: u32,
    source: u32,
    scale: f64,
    mode: WallpaperFillMode,
) -> Vec<Option<LinearTap>> {
    let extent = f64::from(source);
    let screen_size = f64::from(screen);
    let (step, offset) = match mode {
        WallpaperFillMode::Fill => {
            let step = 1.0 / scale;
            let crop = (extent - screen_size * step) * 0.5;
            let offset = if step >= 1.0 && step.fract() == 0.0 {
                crop.floor()
            } else {
                crop
            };
            (step, offset)
        }
        WallpaperFillMode::Fit => (1.0 / scale, (extent - screen_size / scale) * 0.5),
        WallpaperFillMode::Center => (1.0, (extent - screen_size) * 0.5),
        WallpaperFillMode::Stretch => (extent / screen_size, 0.0),
        WallpaperFillMode::Tile => (1.0, 0.0),
    };
    (0..screen)
        .map(|i| {
            let i = if mode == WallpaperFillMode::Tile {
                i % source
            } else {
                i
            };
            let center = (f64::from(i) + 0.5) * step + offset;
            if matches!(mode, WallpaperFillMode::Center | WallpaperFillMode::Fit)
                && !(0.0..=extent).contains(&center)
            {
                return None;
            }
            let position = (center - 0.5).clamp(0.0, extent - 1.0);
            let first = position.floor() as usize;
            Some(LinearTap {
                first,
                second: (first + 1).min(source as usize - 1),
                fraction: position - first as f64,
            })
        })
        .collect()
}

fn sample_wallpaper(
    image: &RgbaImage,
    (width, height): (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
) -> Option<Texture> {
    let (sw, sh) = image.dimensions();
    if sw == 0 || sh == 0 || width == 0 || height == 0 {
        return None;
    }
    let x_scale = f64::from(width) / f64::from(sw);
    let y_scale = f64::from(height) / f64::from(sh);
    let scale = match mode {
        WallpaperFillMode::Fill => x_scale.max(y_scale),
        WallpaperFillMode::Fit => x_scale.min(y_scale),
        _ => 1.0,
    };
    let xs = axis_taps(width, sw, scale, mode);
    let ys = axis_taps(height, sh, scale, mode);
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    let stride = sw as usize * 4;
    let source = image.as_raw();
    let fallback = [fallback.r, fallback.g, fallback.b, fallback.a];
    for y in ys {
        for &x in &xs {
            let (Some(x), Some(y)) = (x, y) else {
                pixels.extend_from_slice(&fallback);
                continue;
            };
            let a = y.first * stride + x.first * 4;
            let b = y.first * stride + x.second * 4;
            let c = y.second * stride + x.first * 4;
            let d = y.second * stride + x.second * 4;
            let weights = [
                (1.0 - x.fraction) * (1.0 - y.fraction),
                x.fraction * (1.0 - y.fraction),
                (1.0 - x.fraction) * y.fraction,
                x.fraction * y.fraction,
            ];
            pixels.extend(std::array::from_fn::<_, 4, _>(|ch| {
                let value = f64::from(source[a + ch]) * weights[0]
                    + f64::from(source[b + ch]) * weights[1]
                    + f64::from(source[c + ch]) * weights[2]
                    + f64::from(source[d + ch]) * weights[3];
                value.round() as u8
            }));
        }
    }
    Texture::new(width, height, pixels)
}

fn wallpaper_paint(
    (width, height): (u32, u32),
    texture: Option<Texture>,
    fallback: Color,
) -> PaintScene {
    let rect = Rect::new(0.0, 0.0, width as f32, height as f32);
    let op = match texture {
        Some(texture) => PaintOp::Image {
            rect,
            texture,
            style: ImageStyle {
                fit_mode: ImageFitMode::Stretch,
                ..ImageStyle::default()
            },
            transform: Mat3::identity(),
        },
        None => PaintOp::Rect {
            rect,
            style: RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(
                    f32::from(fallback.r) / 255.0,
                    f32::from(fallback.g) / 255.0,
                    f32::from(fallback.b) / 255.0,
                    f32::from(fallback.a) / 255.0,
                )),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        },
    };
    PaintScene {
        width,
        height,
        scale: 1.0,
        ops: vec![op],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_render::render_paint_scene;

    #[test]
    fn fill_uses_exact_two_by_two_average_for_3840_by_2649() {
        let image = RgbaImage::from_fn(3840, 2649, |x, y| {
            image::Rgba([
                ((x * 23 + y * 59) % 251) as u8,
                ((x * 173 + y * 43) % 256) as u8,
                ((x * 97 + y * 131) % 256) as u8,
                255,
            ])
        });
        let (w, h) = (1920, 1080);
        let texture = sample_wallpaper(&image, (w, h), WallpaperFillMode::Fill, Color::BLACK)
            .expect("fill texture");
        assert_eq!((texture.width, texture.height), (w, h));
        let points = [(0, 0), (3, 41), (1279, 734), (w - 1, h - 1)];
        let mut expected = Vec::new();
        for (x, y) in points {
            let (sx, sy) = (2 * x, 2 * y + 244);
            let pixel = std::array::from_fn::<_, 4, _>(|ch| {
                let sum: u16 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| u16::from(image.get_pixel(sx + dx, sy + dy)[ch]))
                    .sum();
                ((sum + 2) / 4) as u8
            });
            let dst = ((y * w + x) * 4) as usize;
            assert_eq!(texture.pixels[dst..dst + 4], pixel, "at ({x}, {y})");
            expected.push(pixel);
        }
        let scene = wallpaper_paint((w, h), Some(texture), Color::BLACK);
        let output = render_paint_scene(&scene).expect("wallpaper render");
        for ((x, y), pixel) in points.into_iter().zip(expected) {
            let rendered = output.pixel(x, y).expect("rendered sample");
            assert_eq!(
                [rendered.red(), rendered.green(), rendered.blue()],
                pixel[..3]
            );
        }
    }

    #[test]
    fn fit_and_center_letterbox_without_resampling_the_background() {
        let image = RgbaImage::from_fn(2, 1, |x, _| image::Rgba([200 * x as u8, 0, 0, 255]));
        let fallback = Color::rgba(20, 40, 60, 128);
        let background = [20, 40, 60, 128];
        for mode in [WallpaperFillMode::Fit, WallpaperFillMode::Center] {
            let texture =
                sample_wallpaper(&image, (4, 5), mode, fallback).expect("letterboxed texture");
            assert_eq!(texture.pixels[..4], background);
            let row = &texture.pixels[32..48];
            let reds = [row[0], row[4], row[8], row[12]];
            if mode == WallpaperFillMode::Fit {
                assert_eq!(reds, [0, 50, 150, 200]);
            } else {
                assert_eq!(reds, [20, 0, 200, 20]);
            }
            let scene = wallpaper_paint((4, 5), Some(texture), fallback);
            let output = render_paint_scene(&scene).expect("wallpaper render");
            assert_eq!(output.pixel(0, 0).expect("margin").alpha(), 128);
        }
    }

    #[test]
    fn stretch_clamps_edges_and_tile_repeats_at_native_resolution() {
        let image = RgbaImage::from_fn(2, 2, |x, y| {
            image::Rgba([(x * 100 + y * 120) as u8, 0, 0, 255])
        });
        let reds = |mode| {
            sample_wallpaper(&image, (4, 3), mode, Color::BLACK)
                .expect("texture")
                .pixels
                .iter()
                .step_by(4)
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            reds(WallpaperFillMode::Stretch),
            [0, 25, 75, 100, 60, 85, 135, 160, 120, 145, 195, 220]
        );
        assert_eq!(
            reds(WallpaperFillMode::Tile),
            [0, 100, 0, 100, 120, 220, 120, 220, 0, 100, 0, 100]
        );
    }
}
