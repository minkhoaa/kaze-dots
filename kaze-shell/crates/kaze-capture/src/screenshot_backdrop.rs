use crate::{canvas, screenshot_image::blend, CaptureError, Result, ScreencopyImage};
use image::{imageops, GrayImage, Rgba};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ColorSpec {
    Color([u8; 4]),
    Theme(String),
}

impl ColorSpec {
    fn resolve(&self, palette: &impl Fn(&str) -> Option<[u8; 4]>, fallback: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Color(color) => *color,
            Self::Theme(role) => palette(role).unwrap_or(fallback),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ScreenshotBackdropSettings {
    pub enabled: bool,
    pub gradient: bool,
    pub gradient_start: ColorSpec,
    pub gradient_end: ColorSpec,
    pub angle: f32,
    pub padding: u32,
    pub corner_radius: u32,
    pub shadow: bool,
    pub shadow_color: ColorSpec,
    pub shadow_opacity: f32,
    pub shadow_blur: u32,
    pub shadow_offset: (i32, i32),
}

impl Default for ScreenshotBackdropSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            gradient: true,
            gradient_start: ColorSpec::Theme("primary".into()),
            gradient_end: ColorSpec::Theme("secondary".into()),
            angle: 135.0,
            padding: 64,
            corner_radius: 12,
            shadow: true,
            shadow_color: ColorSpec::Color([0, 0, 0, 255]),
            shadow_opacity: 0.5,
            shadow_blur: 40,
            shadow_offset: (16, 16),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScreenshotBackdrop {
    pub gradient: Option<([u8; 4], [u8; 4], f32)>,
    pub padding: u32,
    pub corner_radius: u32,
    pub shadow: Option<BackdropShadow>,
}

#[derive(Clone, Debug)]
pub struct BackdropShadow {
    pub color: [u8; 4],
    pub opacity: f32,
    pub blur: u32,
    pub offset: (i32, i32),
}

pub fn resolve_screenshot_backdrop(
    settings: &ScreenshotBackdropSettings,
    palette: impl Fn(&str) -> Option<[u8; 4]>,
) -> Option<ScreenshotBackdrop> {
    settings.enabled.then(|| ScreenshotBackdrop {
        gradient: settings.gradient.then(|| {
            (
                settings
                    .gradient_start
                    .resolve(&palette, [55, 69, 112, 255]),
                settings.gradient_end.resolve(&palette, [111, 87, 143, 255]),
                settings.angle,
            )
        }),
        padding: settings.padding,
        corner_radius: settings.corner_radius,
        shadow: settings.shadow.then(|| BackdropShadow {
            color: settings.shadow_color.resolve(&palette, [0, 0, 0, 255]),
            opacity: settings.shadow_opacity,
            blur: settings.shadow_blur,
            offset: settings.shadow_offset,
        }),
    })
}

fn coverage(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let dx = (x - w / 2.0).abs() - (w / 2.0 - r);
    let dy = (y - h / 2.0).abs() - (h / 2.0 - r);
    let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

pub fn apply_screenshot_backdrop(
    source: &ScreencopyImage,
    style: &ScreenshotBackdrop,
) -> Result<ScreencopyImage> {
    let (w, h) = source.dimensions();
    if w == 0 || h == 0 {
        return Ok(source.clone());
    }
    let p = style.padding;
    let border = p.checked_mul(2).ok_or(CaptureError::Geometry)?;
    let mut result = canvas(
        w.checked_add(border).ok_or(CaptureError::Geometry)?,
        h.checked_add(border).ok_or(CaptureError::Geometry)?,
    )?;
    let (cw, ch) = result.dimensions();
    let radius = (style.corner_radius as f32).min(w.min(h) as f32 * 0.5);
    if let Some((a, b, angle)) = style.gradient {
        let angle = if angle.is_finite() { angle } else { 135.0 };
        let (dx, cy) = angle.to_radians().sin_cos();
        let dy = -cy;
        let extent = (dx.abs() * cw as f32 + dy.abs() * ch as f32).max(1.0e-5);
        const BAYER: [[f32; 4]; 4] = [
            [0., 8., 2., 10.],
            [12., 4., 14., 6.],
            [3., 11., 1., 9.],
            [15., 7., 13., 5.],
        ];
        for (x, y, px) in result.enumerate_pixels_mut() {
            let t = ((((x as f32 + 0.5) - cw as f32 / 2.0) * dx
                + ((y as f32 + 0.5) - ch as f32 / 2.0) * dy)
                / extent
                + 0.5)
                .clamp(0.0, 1.0);
            let dither = (BAYER[(y % 4) as usize][(x % 4) as usize] + 0.5) / 16.0 - 0.5;
            *px = Rgba(std::array::from_fn(|i| {
                (f32::from(a[i])
                    + (f32::from(b[i]) - f32::from(a[i])) * t
                    + if i < 3 { dither } else { 0.0 })
                .round()
                .clamp(0.0, 255.0) as u8
            }));
        }
    }
    if let Some(shadow) = style
        .shadow
        .as_ref()
        .filter(|s| s.opacity.is_finite() && s.opacity > 0.0 && s.color[3] > 0)
    {
        let left = i64::from(p) + i64::from(shadow.offset.0);
        let top = i64::from(p) + i64::from(shadow.offset.1);
        let mut mask = GrayImage::new(cw, ch);
        for (x, y, px) in mask.enumerate_pixels_mut() {
            let x = (i64::from(x) - left) as f32 + 0.5;
            let y = (i64::from(y) - top) as f32 + 0.5;
            px[0] = (coverage(x, y, w as f32, h as f32, radius) * 255.0).round() as u8;
        }
        if shadow.blur > 0 {
            mask = imageops::blur(&mask, (shadow.blur as f32 / 3.0).clamp(0.5, 64.0));
        }
        for (dst, alpha) in result.pixels_mut().zip(mask.pixels()) {
            let mut src = Rgba(shadow.color);
            src[3] = (f32::from(src[3]) * shadow.opacity.clamp(0.0, 1.0) * f32::from(alpha[0])
                / 255.0)
                .round() as u8;
            blend(dst, src);
        }
    }
    for (x, y, px) in source.enumerate_pixels() {
        let mut src = *px;
        src[3] = (f32::from(src[3])
            * coverage(x as f32 + 0.5, y as f32 + 0.5, w as f32, h as f32, radius))
        .round() as u8;
        blend(result.get_pixel_mut(x + p, y + p), src);
    }
    Ok(result)
}
