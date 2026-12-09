use crate::{
    annotation_document::{
        annotation_bounds, arrow_head, point_segment_distance, Annotation, AnnotationDocument,
        AnnotationPoint as Point, AnnotationRect as Rect, AnnotationTool,
    },
    canvas,
    screenshot_geometry::device_bounds,
    screenshot_image::blend,
    CaptureError, Result, ScreencopyImage,
};
use image::{imageops, Rgba};

pub trait TextRasterizer {
    fn measure(&self, annotation: &Annotation) -> Rect;
    fn caret(&self, annotation: &Annotation, width: f64) -> Rect;
    fn coverage(&self, annotation: &Annotation, point: Point) -> bool;
}

#[derive(Clone, Copy, Default)]
pub struct BitmapText;

impl TextRasterizer for BitmapText {
    fn measure(&self, a: &Annotation) -> Rect {
        let Some(p) = a.points.first() else {
            return Rect::default();
        };
        let unit = a.width.max(0.0) / 7.0;
        let width = a
            .text
            .split('\n')
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0) as f64
            * 6.0
            * unit;
        Rect {
            x: p.x,
            y: p.y - 7.0 * unit,
            width,
            height: (a.text.split('\n').count() as f64 * 9.0 - 2.0) * unit,
        }
    }
    fn caret(&self, a: &Annotation, width: f64) -> Rect {
        let rect = self.measure(a);
        let col = a.text.rsplit('\n').next().map_or(0, |s| s.chars().count());
        Rect {
            x: rect.x + col as f64 * a.width * 6.0 / 7.0,
            y: rect.bottom() - a.width,
            width,
            height: a.width,
        }
    }
    fn coverage(&self, a: &Annotation, p: Point) -> bool {
        let Some(anchor) = a.points.first() else {
            return false;
        };
        let unit = a.width / 7.0;
        if !unit.is_finite()
            || unit <= 0.0
            || !p.finite()
            || !anchor.finite()
            || p.x < anchor.x
            || p.y < anchor.y - a.width
        {
            return false;
        }
        let x = ((p.x - anchor.x) / unit) as usize;
        let y = ((p.y - anchor.y + a.width) / unit) as usize;
        if x % 6 >= 5 || y % 9 >= 7 {
            return false;
        }
        a.text
            .split('\n')
            .nth(y / 9)
            .and_then(|line| line.chars().nth(x / 6))
            .is_some_and(|c| glyph(c)[y % 9] & (16 >> (x % 6)) != 0)
    }
}

fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        ' ' => [0; 7],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 0, 4, 8],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        ':' => [0, 4, 4, 0, 4, 4, 0],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '#' => [10, 31, 10, 10, 31, 10, 0],
        '|' => [4, 4, 4, 4, 4, 4, 4],
        '%' => [25, 25, 2, 4, 8, 19, 19],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}

pub fn measure_text(annotation: &Annotation) -> Rect {
    BitmapText.measure(annotation)
}
pub fn measure_text_caret(annotation: &Annotation, width: f64) -> Rect {
    BitmapText.caret(annotation, width)
}

pub(crate) fn measure_bitmap_text(text: &str, px_height: f64) -> (f64, f64) {
    let unit = px_height.max(1.0) / 7.0;
    let cols = text
        .split('\n')
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let rows = text.split('\n').count().max(1);
    let w = if cols == 0 {
        0.0
    } else {
        (cols as f64 * 6.0 - 1.0) * unit
    };
    let h = (rows as f64 * 9.0 - 2.0) * unit;
    (w, h)
}

pub(crate) fn draw_bitmap_text(
    image: &mut ScreencopyImage,
    text: &str,
    x: f64,
    y: f64,
    px_height: f64,
    color: Rgba<u8>,
) {
    let (w, h) = image.dimensions();
    if w == 0
        || h == 0
        || color[3] == 0
        || !x.is_finite()
        || !y.is_finite()
        || !px_height.is_finite()
    {
        return;
    }
    let px_height = px_height.clamp(1.0, 2048.0);
    let unit = px_height / 7.0;
    let (text_w, text_h) = measure_bitmap_text(text, px_height);
    let x0 = (x.floor() as i64).clamp(0, i64::from(w)) as u32;
    let y0 = (y.floor() as i64).clamp(0, i64::from(h)) as u32;
    let x1 = ((x + text_w).ceil() as i64).clamp(0, i64::from(w)) as u32;
    let y1 = ((y + text_h).ceil() as i64).clamp(0, i64::from(h)) as u32;
    for py in y0..y1 {
        let row_f = (f64::from(py) + 0.5 - y) / unit;
        if row_f < 0.0 {
            continue;
        }
        let row = row_f as usize;
        if row % 9 >= 7 {
            continue;
        }
        let line_idx = row / 9;
        let Some(line) = text.split('\n').nth(line_idx) else {
            continue;
        };
        for px in x0..x1 {
            let col_f = (f64::from(px) + 0.5 - x) / unit;
            if col_f < 0.0 {
                continue;
            }
            let col = col_f as usize;
            if col % 6 >= 5 {
                continue;
            }
            if line
                .chars()
                .nth(col / 6)
                .is_some_and(|ch| glyph(ch)[row % 9] & (16 >> (col % 6)) != 0)
            {
                blend(image.get_pixel_mut(px, py), color);
            }
        }
    }
}

pub(crate) fn fill_rect_alpha(image: &mut ScreencopyImage, rect: Rect, color: Rgba<u8>) {
    let (w, h) = image.dimensions();
    if w == 0
        || h == 0
        || color[3] == 0
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return;
    }
    let x0 = (rect.x.floor() as i64).clamp(0, i64::from(w)) as u32;
    let y0 = (rect.y.floor() as i64).clamp(0, i64::from(h)) as u32;
    let x1 = (rect.right().ceil() as i64).clamp(0, i64::from(w)) as u32;
    let y1 = (rect.bottom().ceil() as i64).clamp(0, i64::from(h)) as u32;
    for py in y0..y1 {
        for px in x0..x1 {
            blend(image.get_pixel_mut(px, py), color);
        }
    }
}

pub(crate) fn fill_rounded_rect(
    image: &mut ScreencopyImage,
    rect: Rect,
    radius: f64,
    color: Rgba<u8>,
) {
    let (w, h) = image.dimensions();
    if w == 0
        || h == 0
        || color[3] == 0
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return;
    }
    let max_r = (rect.width.min(rect.height) * 0.5).max(0.0);
    let r = if radius.is_finite() {
        radius.clamp(0.0, max_r)
    } else {
        0.0
    };
    let x0 = (rect.x.floor() as i64).clamp(0, i64::from(w)) as u32;
    let y0 = (rect.y.floor() as i64).clamp(0, i64::from(h)) as u32;
    let x1 = (rect.right().ceil() as i64).clamp(0, i64::from(w)) as u32;
    let y1 = (rect.bottom().ceil() as i64).clamp(0, i64::from(h)) as u32;
    let cx = rect.x + rect.width * 0.5;
    let cy = rect.y + rect.height * 0.5;
    let half_w = rect.width * 0.5 - r;
    let half_h = rect.height * 0.5 - r;
    for py in y0..y1 {
        let dy = (f64::from(py) + 0.5 - cy).abs() - half_h;
        for px in x0..x1 {
            let dx = (f64::from(px) + 0.5 - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let mut c = color;
                c[3] = (f64::from(c[3]) * cov).round() as u8;
                blend(image.get_pixel_mut(px, py), c);
            }
        }
    }
}

pub(crate) fn stroke_rect(
    image: &mut ScreencopyImage,
    rect: Rect,
    thickness: f64,
    color: Rgba<u8>,
) {
    if !thickness.is_finite()
        || thickness <= 0.0
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return;
    }
    let t = thickness.min(rect.width * 0.5).min(rect.height * 0.5);
    fill_rect_alpha(
        image,
        Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: t,
        },
        color,
    );
    fill_rect_alpha(
        image,
        Rect {
            x: rect.x,
            y: rect.bottom() - t,
            width: rect.width,
            height: t,
        },
        color,
    );
    fill_rect_alpha(
        image,
        Rect {
            x: rect.x,
            y: rect.y + t,
            width: t,
            height: (rect.height - 2.0 * t).max(0.0),
        },
        color,
    );
    fill_rect_alpha(
        image,
        Rect {
            x: rect.right() - t,
            y: rect.y + t,
            width: t,
            height: (rect.height - 2.0 * t).max(0.0),
        },
        color,
    );
}

#[derive(Clone, Copy)]
struct RasterBounds {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}
impl RasterBounds {
    fn new(rect: Rect, scale: (f64, f64), size: (u32, u32)) -> Self {
        let (x0, x1) = device_bounds(rect.x, rect.right(), scale.0, size.0);
        let (y0, y1) = device_bounds(rect.y, rect.bottom(), scale.1, size.1);
        Self { x0, y0, x1, y1 }
    }
    fn empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

const SAMPLES: [(f64, f64); 4] = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];

fn draw_path(image: &mut ScreencopyImage, a: &Annotation, scale: (f64, f64), bounds: RasterBounds) {
    let w = (bounds.x1 - bounds.x0) as usize;
    let mut mask = vec![0_u8; w * (bounds.y1 - bounds.y0) as usize];
    let half = a.width / 2.0;
    let segments = a.points.iter().copied().zip(
        a.points
            .iter()
            .copied()
            .skip(1)
            .chain(a.points.last().copied()),
    );
    for (start, end) in segments {
        let local = RasterBounds::new(
            Rect::from_points(start, end).inflate(half),
            scale,
            image.dimensions(),
        );
        let y0 = local.y0.max(bounds.y0);
        let y1 = local.y1.min(bounds.y1);
        let x0 = local.x0.max(bounds.x0);
        let x1 = local.x1.min(bounds.x1);
        for y in y0..y1 {
            for x in x0..x1 {
                let index = (y - bounds.y0) as usize * w + (x - bounds.x0) as usize;
                for (i, (dx, dy)) in SAMPLES.into_iter().enumerate() {
                    let p =
                        Point::new((f64::from(x) + dx) / scale.0, (f64::from(y) + dy) / scale.1);
                    if point_segment_distance(p, start, end) <= half {
                        mask[index] |= 1 << i;
                    }
                }
            }
        }
    }
    for y in bounds.y0..bounds.y1 {
        for x in bounds.x0..bounds.x1 {
            let n = mask[(y - bounds.y0) as usize * w + (x - bounds.x0) as usize].count_ones();
            if n == 0 {
                continue;
            }
            let mut color = Rgba(a.stroke.0);
            if a.tool == AnnotationTool::Highlighter {
                color[3] = color[3].min(90);
            }
            color[3] = (u32::from(color[3]) * n / 4) as u8;
            blend(image.get_pixel_mut(x, y), color);
        }
    }
}

fn blur_rect(
    image: &mut ScreencopyImage,
    background: &ScreencopyImage,
    bounds: RasterBounds,
    sigma: f32,
) {
    if !sigma.is_finite() || sigma <= 0.0 {
        return;
    }
    let sigma = sigma.min(64.0);
    let pad = (3.0 * sigma).ceil() as u32;
    let x = bounds.x0.saturating_sub(pad).min(background.width());
    let y = bounds.y0.saturating_sub(pad).min(background.height());
    let w = bounds
        .x1
        .saturating_add(pad)
        .min(background.width())
        .saturating_sub(x);
    let h = bounds
        .y1
        .saturating_add(pad)
        .min(background.height())
        .saturating_sub(y);
    if w == 0 || h == 0 {
        return;
    }
    let blurred = imageops::blur(
        &imageops::crop_imm(background, x, y, w, h).to_image(),
        sigma,
    );
    for row in bounds.y0..bounds.y1 {
        for col in bounds.x0..bounds.x1 {
            blend(
                image.get_pixel_mut(col, row),
                *blurred.get_pixel(col - x, row - y),
            );
        }
    }
}

fn paint(
    image: &mut ScreencopyImage,
    bounds: RasterBounds,
    scale: (f64, f64),
    color: Rgba<u8>,
    inside: impl Fn(Point) -> bool,
) {
    if color[3] == 0 {
        return;
    }
    for y in bounds.y0..bounds.y1 {
        for x in bounds.x0..bounds.x1 {
            let count = SAMPLES
                .iter()
                .filter(|&&(dx, dy)| {
                    inside(Point::new(
                        (f64::from(x) + dx) / scale.0,
                        (f64::from(y) + dy) / scale.1,
                    ))
                })
                .count();
            if count > 0 {
                let mut src = color;
                src[3] = (usize::from(src[3]) * count / 4) as u8;
                blend(image.get_pixel_mut(x, y), src);
            }
        }
    }
}

fn pixelate(image: &mut ScreencopyImage, bounds: RasterBounds, step: u32) {
    let step = step.max(1);
    let mut top = bounds.y0;
    while top < bounds.y1 {
        let bottom = top.saturating_add(step).min(bounds.y1);
        let mut left = bounds.x0;
        while left < bounds.x1 {
            let right = left.saturating_add(step).min(bounds.x1);
            let mut sum = [0_u64; 4];
            for y in top..bottom {
                for x in left..right {
                    for (s, c) in sum.iter_mut().zip(image.get_pixel(x, y).0) {
                        *s += u64::from(c);
                    }
                }
            }
            let count = u64::from(right - left) * u64::from(bottom - top);
            let color = Rgba(sum.map(|s| (s / count) as u8));
            for y in top..bottom {
                for x in left..right {
                    image.put_pixel(x, y, color);
                }
            }
            left = right;
        }
        top = bottom;
    }
}

pub fn render_annotation(
    image: &mut ScreencopyImage,
    a: &Annotation,
    background: Option<&ScreencopyImage>,
    scale: (f64, f64),
    text: &impl TextRasterizer,
) {
    use AnnotationTool::*;
    if scale.0 <= 0.0
        || scale.1 <= 0.0
        || !scale.0.is_finite()
        || !scale.1.is_finite()
        || !a.width.is_finite()
        || a.width <= 0.0
        || a.points.iter().any(|p| !p.finite())
    {
        return;
    }
    let Some(&start) = a.points.first() else {
        return;
    };
    let end = a.points.last().copied().unwrap_or(start);
    let rect = Rect::from_points(start, end);
    let half = a.width / 2.0;
    let bounds = RasterBounds::new(
        match a.tool {
            Text => text.measure(a),
            Redact | Pixelate | Blur => rect,
            _ => annotation_bounds(a),
        },
        scale,
        image.dimensions(),
    );
    if bounds.empty() {
        return;
    }
    let stroke = Rgba(a.stroke.0);
    let fill = Rgba(a.fill.0);
    let background = background.filter(|im| im.dimensions() == image.dimensions());
    match a.tool {
        Move | Eraser | Crop => {}
        Brush | Highlighter => draw_path(image, a, scale, bounds),
        Blur => {
            if let Some(background) = background {
                blur_rect(
                    image,
                    background,
                    bounds,
                    (a.width * scale.0.max(scale.1) / 5.0).clamp(0.5, 32.0) as f32,
                );
            }
        }
        Pixelate => pixelate(image, bounds, ((a.width * scale.0).round() as u32).max(2)),
        Redact => paint(
            image,
            bounds,
            scale,
            Rgba([stroke[0], stroke[1], stroke[2], 255]),
            |p| rect.contains(p),
        ),
        Line | Arrow => {
            let head = arrow_head(start, end, a.width);
            paint(image, bounds, scale, stroke, |p| {
                point_segment_distance(p, start, end) <= half
                    || (a.tool == Arrow
                        && head
                            .into_iter()
                            .any(|tip| point_segment_distance(p, end, tip) <= half))
            });
        }
        Rectangle => {
            paint(image, bounds, scale, fill, |p| rect.contains(p));
            paint(image, bounds, scale, stroke, |p| {
                rect.inflate(half).contains(p) && !rect.inflate(-half).contains(p)
            });
        }
        Circle => {
            let center = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
            let inside = |p: Point, delta: f64| {
                let rx = rect.width / 2.0 + delta;
                let ry = rect.height / 2.0 + delta;
                rx > 0.0 && ry > 0.0 && ((p.x - center.x) / rx).hypot((p.y - center.y) / ry) <= 1.0
            };
            paint(image, bounds, scale, fill, |p| inside(p, 0.0));
            paint(image, bounds, scale, stroke, |p| {
                inside(p, half) && !inside(p, -half)
            });
        }
        Text => paint(image, bounds, scale, stroke, |p| text.coverage(a, p)),
        Numbering => {
            paint(image, bounds, scale, stroke, |p| start.distance(p) <= half);
            let mut label = Annotation::new(Text, start);
            label.text = a.text.clone();
            label.width = a.width * 0.5;
            let width = text.measure(&label).width;
            if width > a.width * 0.84 {
                label.width *= a.width * 0.84 / width;
            }
            label.points[0] = Point::new(
                start.x - text.measure(&label).width / 2.0,
                start.y + label.width / 2.0,
            );
            let color = if u32::from(stroke[0]) * 299
                + u32::from(stroke[1]) * 587
                + u32::from(stroke[2]) * 114
                >= 150_000
            {
                Rgba([0, 0, 0, 255])
            } else {
                Rgba([255; 4])
            };
            paint(image, bounds, scale, color, |p| text.coverage(&label, p));
        }
    }
}

pub fn compose_export(
    background: Option<&ScreencopyImage>,
    logical: (f64, f64),
    document: &AnnotationDocument,
    text: &impl TextRasterizer,
) -> Result<ScreencopyImage> {
    if logical.0 <= 0.0 || logical.1 <= 0.0 || !logical.0.is_finite() || !logical.1.is_finite() {
        return Err(CaptureError::Geometry);
    }
    let mut image = match background {
        Some(im) if im.width() > 0 && im.height() > 0 => im.clone(),
        _ => canvas(logical.0.ceil() as u32, logical.1.ceil() as u32)?,
    };
    let scale = (
        f64::from(image.width()) / logical.0,
        f64::from(image.height()) / logical.1,
    );
    for annotation in document.annotations() {
        render_annotation(&mut image, annotation, background, scale, text);
    }
    if let Some(crop) = document.crop() {
        let b = RasterBounds::new(crop, scale, image.dimensions());
        if b.empty() {
            return Err(CaptureError::Geometry);
        }
        image = imageops::crop_imm(&image, b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0).to_image();
    }
    Ok(image)
}
