use image::RgbaImage;
use kaze_config::color_spec::{ColorRole as CfgColorRole, ColorSpec};
use kaze_config::config_types::{WallpaperConfig, WallpaperFillMode as CfgFillMode};
use kaze_render::core::styles::{ColorF, FillStyle, ImageFitMode, ImageStyle, Mat3, RectStyle};
use kaze_render::core::Texture;
use kaze_render::{
    load_processed_dynamic_image_async, load_scaled_image_texture, Color, PaintOp, PaintScene,
    Rect, Scene,
};
use kaze_ui::kit_controls::ControlPalette;
use kaze_ui::kit_layout::{ColorRole as UiRole, Palette};
use kaze_ui::ThemeStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperFillMode {
    Fill,
    Fit,
    Center,
    Stretch,
    Tile,
    Span,
}

impl WallpaperFillMode {
    pub fn from_str_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "fit" => Self::Fit,
            "stretch" => Self::Stretch,
            "center" => Self::Center,
            "tile" | "repeat" => Self::Tile,
            "span" => Self::Span,
            _ => Self::Fill,
        }
    }
}

impl From<CfgFillMode> for WallpaperFillMode {
    fn from(mode: CfgFillMode) -> Self {
        match mode {
            CfgFillMode::Center => Self::Center,
            CfgFillMode::Crop => Self::Fill,
            CfgFillMode::Fit => Self::Fit,
            CfgFillMode::Stretch => Self::Stretch,
            CfgFillMode::Repeat => Self::Tile,
            CfgFillMode::Span => Self::Span,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WallpaperSpanParams {
    pub offset_x: f64,
    pub offset_y: f64,
    pub monitor_width: f64,
    pub monitor_height: f64,
    pub total_width: f64,
    pub total_height: f64,
}

pub fn compute_wallpaper_span_params(
    outputs: &[OutputRect],
    target_index: usize,
) -> Option<WallpaperSpanParams> {
    let target = outputs.get(target_index)?;
    if target.width == 0 || target.height == 0 {
        return None;
    }
    let mut have_bounds = false;
    let mut min_x = 0_i64;
    let mut min_y = 0_i64;
    let mut max_x = 0_i64;
    let mut max_y = 0_i64;
    for output in outputs {
        if output.width == 0 || output.height == 0 {
            continue;
        }
        let left = i64::from(output.x);
        let top = i64::from(output.y);
        let right = left + i64::from(output.width);
        let bottom = top + i64::from(output.height);
        if !have_bounds {
            min_x = left;
            min_y = top;
            max_x = right;
            max_y = bottom;
            have_bounds = true;
        } else {
            min_x = min_x.min(left);
            min_y = min_y.min(top);
            max_x = max_x.max(right);
            max_y = max_y.max(bottom);
        }
    }
    if !have_bounds {
        return None;
    }
    let total_width = (max_x - min_x).max(1) as f64;
    let total_height = (max_y - min_y).max(1) as f64;
    Some(WallpaperSpanParams {
        offset_x: (i64::from(target.x) - min_x) as f64,
        offset_y: (i64::from(target.y) - min_y) as f64,
        monitor_width: f64::from(target.width),
        monitor_height: f64::from(target.height),
        total_width,
        total_height,
    })
}

pub fn wallpaper_transition_duration_ms(config: &WallpaperConfig) -> f32 {
    if config.transitions.is_empty() {
        return 0.0;
    }
    if config.transition_duration_ms.is_finite() {
        config.transition_duration_ms.max(0.0)
    } else {
        0.0
    }
}

pub fn resolve_fill_color(spec: Option<&ColorSpec>, style: &ThemeStyle) -> Color {
    let fallback = Color::rgba(
        (style.surface.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.surface.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.surface.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        255,
    );
    let Some(spec) = spec else {
        return fallback;
    };
    let palette = Palette::from_theme_style(style);
    let cf = match *spec {
        ColorSpec::Fixed([r, g, b, a]) => return Color::rgba(r, g, b, a),
        ColorSpec::Role(role) => {
            let ui_role = match role {
                CfgColorRole::Primary => UiRole::Primary,
                CfgColorRole::OnPrimary => UiRole::OnPrimary,
                CfgColorRole::PrimaryContainer => UiRole::PrimaryContainer,
                CfgColorRole::OnPrimaryContainer => UiRole::OnPrimaryContainer,
                CfgColorRole::Secondary => UiRole::Secondary,
                CfgColorRole::OnSecondary => UiRole::OnSecondary,
                CfgColorRole::SecondaryContainer => UiRole::SecondaryContainer,
                CfgColorRole::OnSecondaryContainer => UiRole::OnSecondaryContainer,
                CfgColorRole::Tertiary => UiRole::Tertiary,
                CfgColorRole::OnTertiary => UiRole::OnTertiary,
                CfgColorRole::TertiaryContainer => UiRole::TertiaryContainer,
                CfgColorRole::OnTertiaryContainer => UiRole::OnTertiaryContainer,
                CfgColorRole::Error => UiRole::Error,
                CfgColorRole::OnError => UiRole::OnError,
                CfgColorRole::ErrorContainer => UiRole::ErrorContainer,
                CfgColorRole::OnErrorContainer => UiRole::OnErrorContainer,
                CfgColorRole::Surface => UiRole::Surface,
                CfgColorRole::OnSurface => UiRole::OnSurface,
                CfgColorRole::OnSurfaceVariant => UiRole::OnSurfaceVariant,
                CfgColorRole::SurfaceContainerLow => UiRole::SurfaceContainerLow,
                CfgColorRole::SurfaceContainer => UiRole::SurfaceContainer,
                CfgColorRole::SurfaceContainerHigh => UiRole::SurfaceContainerHigh,
                CfgColorRole::SurfaceContainerHighest => UiRole::SurfaceContainerHighest,
                CfgColorRole::OutlineVariant => UiRole::OutlineVariant,
                CfgColorRole::Shadow => UiRole::Shadow,
                CfgColorRole::Scrim => UiRole::Scrim,
                CfgColorRole::Hover => UiRole::Hover,
                CfgColorRole::OnHover => UiRole::OnHover,
            };
            ControlPalette(&palette).color(ui_role)
        }
    };
    Color::rgba(
        (cf.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (cf.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (cf.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (cf.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

pub fn wallpaper_scene(
    width: u32,
    height: u32,
    path: Option<&str>,
    mode: WallpaperFillMode,
    fallback: Color,
) -> Scene {
    wallpaper_scene_with_span(width, height, path, mode, fallback, None)
}

pub fn wallpaper_scene_with_span(
    width: u32,
    height: u32,
    path: Option<&str>,
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> Scene {
    wallpaper_scene_status(width, height, path, mode, fallback, span).0
}

pub fn wallpaper_scene_status(
    width: u32,
    height: u32,
    path: Option<&str>,
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> (Scene, bool) {
    let size = (width.max(1), height.max(1));
    if let Some(solid) = path.and_then(parse_solid_color) {
        return (
            Scene::from_paint_scene(wallpaper_paint(size, None, solid)),
            false,
        );
    }
    let texture = path.and_then(|p| wallpaper_texture(p, size, mode, fallback, span));
    let pending = path.is_some_and(|p| {
        let trimmed = p.trim();
        !trimmed.is_empty() && std::path::Path::new(trimmed).is_file() && texture.is_none()
    });
    (
        Scene::from_paint_scene(wallpaper_paint(size, texture, fallback)),
        pending,
    )
}

pub fn is_solid_color_spec(spec: &str) -> bool {
    parse_solid_color(spec).is_some()
}

pub fn parse_solid_color(spec: &str) -> Option<Color> {
    let hex = spec
        .trim()
        .strip_prefix("color:")?
        .trim()
        .trim_start_matches('#');
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Color::rgba(r, g, b, a))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color::rgba(r, g, b, 255))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Color::rgba(r, g, b, 255))
        }
        _ => None,
    }
}

fn fnv1a_extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

fn wallpaper_process_tag(
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mode_byte = match mode {
        WallpaperFillMode::Fill => 1,
        WallpaperFillMode::Fit => 2,
        WallpaperFillMode::Center => 3,
        WallpaperFillMode::Stretch => 4,
        WallpaperFillMode::Tile => 5,
        WallpaperFillMode::Span => 6,
    };
    hash = fnv1a_extend(hash, &[mode_byte]);
    if matches!(mode, WallpaperFillMode::Center | WallpaperFillMode::Fit) {
        hash = fnv1a_extend(hash, &[fallback.r, fallback.g, fallback.b, fallback.a]);
    }
    if let Some(span) = span.filter(|_| mode == WallpaperFillMode::Span) {
        for val in [
            span.offset_x,
            span.offset_y,
            span.monitor_width,
            span.monitor_height,
            span.total_width,
            span.total_height,
        ] {
            hash = fnv1a_extend(hash, &val.to_bits().to_le_bytes());
        }
    }
    hash
}

fn is_svg_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("svgz"))
}

fn wallpaper_texture(
    path: &str,
    size: (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> Option<Texture> {
    if is_svg_path(path) {
        return load_scaled_image_texture(path, size.0, size.1);
    }
    let tag = wallpaper_process_tag(mode, fallback, span);
    load_processed_dynamic_image_async(path, tag, size.0, size.1, move |image| {
        sample_wallpaper_dynamic_image(image, size, mode, fallback, span)
    })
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
        WallpaperFillMode::Fill | WallpaperFillMode::Span => {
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

fn span_axis_taps(
    screen: u32,
    source: u32,
    scale: f64,
    total_extent: f64,
    offset: f64,
    monitor_extent: f64,
) -> Vec<Option<LinearTap>> {
    let extent = f64::from(source);
    let step = 1.0 / scale;
    let crop = (extent - total_extent * step) * 0.5;
    let logical_per_px = monitor_extent / f64::from(screen.max(1));
    (0..screen)
        .map(|i| {
            let virtual_pos = offset + (f64::from(i) + 0.5) * logical_per_px;
            let center = virtual_pos * step + crop;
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

pub fn sample_wallpaper(
    image: &RgbaImage,
    size: (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
) -> Option<Texture> {
    let (sw, sh) = image.dimensions();
    sample_wallpaper_raw(image.as_raw(), sw, sh, size, mode, fallback, None)
}

pub fn sample_wallpaper_span(
    image: &RgbaImage,
    size: (u32, u32),
    span: WallpaperSpanParams,
    fallback: Color,
) -> Option<Texture> {
    let (sw, sh) = image.dimensions();
    sample_wallpaper_raw(
        image.as_raw(),
        sw,
        sh,
        size,
        WallpaperFillMode::Span,
        fallback,
        Some(span),
    )
}

fn sample_wallpaper_dynamic_image(
    image: &image::DynamicImage,
    size: (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> Option<Texture> {
    match image {
        image::DynamicImage::ImageRgb8(rgb) => {
            let (sw, sh) = rgb.dimensions();
            sample_wallpaper_raw_channels(rgb.as_raw(), 3, sw, sh, size, mode, fallback, span)
        }
        image::DynamicImage::ImageRgba8(rgba) => {
            let (sw, sh) = rgba.dimensions();
            sample_wallpaper_raw_channels(rgba.as_raw(), 4, sw, sh, size, mode, fallback, span)
        }
        _ => {
            let rgba = image.to_rgba8();
            let (sw, sh) = rgba.dimensions();
            sample_wallpaper_raw_channels(rgba.as_raw(), 4, sw, sh, size, mode, fallback, span)
        }
    }
}

#[allow(dead_code)]
fn sample_wallpaper_raw(
    source: &[u8],
    sw: u32,
    sh: u32,
    size: (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> Option<Texture> {
    sample_wallpaper_raw_channels(source, 4, sw, sh, size, mode, fallback, span)
}

#[allow(clippy::too_many_arguments)]
fn sample_wallpaper_raw_channels(
    source: &[u8],
    channels: usize,
    sw: u32,
    sh: u32,
    (width, height): (u32, u32),
    mode: WallpaperFillMode,
    fallback: Color,
    span: Option<WallpaperSpanParams>,
) -> Option<Texture> {
    if sw == 0 || sh == 0 || width == 0 || height == 0 || (channels != 3 && channels != 4) {
        return None;
    }
    let expected_len = (sw as usize)
        .checked_mul(sh as usize)?
        .checked_mul(channels)?;
    if source.len() < expected_len {
        return None;
    }
    let (xs, ys) = if mode == WallpaperFillMode::Span {
        let valid_span = span.filter(|s| {
            s.offset_x.is_finite()
                && s.offset_y.is_finite()
                && s.monitor_width.is_finite()
                && s.monitor_height.is_finite()
                && s.total_width.is_finite()
                && s.total_height.is_finite()
                && s.total_width > 0.0
                && s.total_height > 0.0
                && s.monitor_width > 0.0
                && s.monitor_height > 0.0
        });
        let valid_scale = valid_span.and_then(|s| {
            let x_scale = s.total_width / f64::from(sw);
            let y_scale = s.total_height / f64::from(sh);
            let scale = x_scale.max(y_scale);
            (scale.is_finite() && scale > 0.0 && (1.0 / scale).is_finite()).then_some((s, scale))
        });
        if let Some((span, scale)) = valid_scale {
            (
                span_axis_taps(
                    width,
                    sw,
                    scale,
                    span.total_width,
                    span.offset_x,
                    span.monitor_width,
                ),
                span_axis_taps(
                    height,
                    sh,
                    scale,
                    span.total_height,
                    span.offset_y,
                    span.monitor_height,
                ),
            )
        } else {
            let x_scale = f64::from(width) / f64::from(sw);
            let y_scale = f64::from(height) / f64::from(sh);
            let scale = x_scale.max(y_scale);
            (
                axis_taps(width, sw, scale, WallpaperFillMode::Fill),
                axis_taps(height, sh, scale, WallpaperFillMode::Fill),
            )
        }
    } else {
        let x_scale = f64::from(width) / f64::from(sw);
        let y_scale = f64::from(height) / f64::from(sh);
        let scale = match mode {
            WallpaperFillMode::Fill => x_scale.max(y_scale),
            WallpaperFillMode::Fit => x_scale.min(y_scale),
            _ => 1.0,
        };
        (
            axis_taps(width, sw, scale, mode),
            axis_taps(height, sh, scale, mode),
        )
    };
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    let stride = sw as usize * channels;
    let fallback = [fallback.r, fallback.g, fallback.b, fallback.a];
    for y in ys {
        for &x in &xs {
            let (Some(x), Some(y)) = (x, y) else {
                pixels.extend_from_slice(&fallback);
                continue;
            };
            let a = y.first * stride + x.first * channels;
            let b = y.first * stride + x.second * channels;
            let c = y.second * stride + x.first * channels;
            let d = y.second * stride + x.second * channels;
            let weights = [
                (1.0 - x.fraction) * (1.0 - y.fraction),
                x.fraction * (1.0 - y.fraction),
                (1.0 - x.fraction) * y.fraction,
                x.fraction * y.fraction,
            ];
            let rgb = std::array::from_fn::<_, 3, _>(|ch| {
                let value = f64::from(source[a + ch]) * weights[0]
                    + f64::from(source[b + ch]) * weights[1]
                    + f64::from(source[c + ch]) * weights[2]
                    + f64::from(source[d + ch]) * weights[3];
                value.round() as u8
            });
            let alpha = if channels == 4 {
                let value = f64::from(source[a + 3]) * weights[0]
                    + f64::from(source[b + 3]) * weights[1]
                    + f64::from(source[c + 3]) * weights[2]
                    + f64::from(source[d + 3]) * weights[3];
                value.round() as u8
            } else {
                255
            };
            pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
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

    #[test]
    fn parse_solid_color_rejects_multibyte_utf8_without_panicking() {
        assert_eq!(parse_solid_color("color:#\u{65e5}"), None);
        assert_eq!(parse_solid_color("color:#\u{65e5}\u{65e5}"), None);
        assert_eq!(parse_solid_color("color:#\u{1f525}\u{1f525}"), None);
        assert_eq!(
            parse_solid_color("color:#123456"),
            Some(Color::rgba(0x12, 0x34, 0x56, 0xff))
        );
    }

    #[test]
    fn dynamic_rgb8_sampling_matches_rgba_sampling() {
        let rgb = image::RgbImage::from_fn(24, 18, |x, y| {
            image::Rgb([
                ((x * 31 + y * 17) % 256) as u8,
                ((x * 13 + y * 43) % 256) as u8,
                ((x * 59 + y * 7) % 256) as u8,
            ])
        });
        let rgba = RgbaImage::from_fn(24, 18, |x, y| {
            let px = rgb.get_pixel(x, y).0;
            image::Rgba([px[0], px[1], px[2], 255])
        });
        let dyn_img = image::DynamicImage::ImageRgb8(rgb);
        let from_dyn = sample_wallpaper_dynamic_image(
            &dyn_img,
            (16, 12),
            WallpaperFillMode::Fill,
            Color::BLACK,
            None,
        )
        .expect("dynamic rgb8");
        let from_rgba =
            sample_wallpaper(&rgba, (16, 12), WallpaperFillMode::Fill, Color::BLACK).expect("rgba");
        assert_eq!(from_dyn.width, from_rgba.width);
        assert_eq!(from_dyn.height, from_rgba.height);
        assert_eq!(*from_dyn.pixels, *from_rgba.pixels);
    }

    #[test]
    fn span_params_avoid_i32_overflow_and_invalid_span_falls_back_to_fill() {
        let outputs = [
            OutputRect {
                x: -2_000_000_000,
                y: 0,
                width: 1920,
                height: 1080,
            },
            OutputRect {
                x: 2_000_000_000,
                y: 0,
                width: u32::MAX,
                height: 1080,
            },
        ];
        let params = compute_wallpaper_span_params(&outputs, 1).expect("wide span params");
        assert_eq!(params.offset_x, 4_000_000_000.0);
        assert_eq!(params.total_width, 4_000_000_000.0 + f64::from(u32::MAX));
        assert_eq!(params.monitor_width, f64::from(u32::MAX));

        let solid = RgbaImage::from_fn(8, 8, |_, _| image::Rgba([180, 90, 45, 255]));
        let fill = sample_wallpaper(&solid, (4, 4), WallpaperFillMode::Fill, Color::BLACK)
            .expect("fill texture");

        for bad_span in [
            WallpaperSpanParams {
                offset_x: f64::NAN,
                offset_y: 0.0,
                monitor_width: 4.0,
                monitor_height: 4.0,
                total_width: 8.0,
                total_height: 8.0,
            },
            WallpaperSpanParams {
                offset_x: 0.0,
                offset_y: 0.0,
                monitor_width: 4.0,
                monitor_height: 4.0,
                total_width: f64::INFINITY,
                total_height: 8.0,
            },
            WallpaperSpanParams {
                offset_x: 0.0,
                offset_y: 0.0,
                monitor_width: 4.0,
                monitor_height: 4.0,
                total_width: 1.0e-320,
                total_height: 1.0e-320,
            },
        ] {
            let sampled = sample_wallpaper_span(&solid, (4, 4), bad_span, Color::BLACK)
                .expect("fallback fill texture");
            assert_eq!(*sampled.pixels, *fill.pixels);
        }
    }
}
