#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    pub const BLACK: Self = Self::rgba(0, 0, 0, 255);
    pub const WHITE: Self = Self::rgba(255, 255, 255, 255);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self {
            a: (f32::from(self.a) * opacity.clamp(0.0, 1.0)).round() as u8,
            ..self
        }
    }

    pub fn premultiplied(self) -> Self {
        let scale = f32::from(self.a) / 255.0;
        Self::rgba(
            (f32::from(self.r) * scale).round() as u8,
            (f32::from(self.g) * scale).round() as u8,
            (f32::from(self.b) * scale).round() as u8,
            self.a,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(self) -> f32 {
        self.x + self.width
    }
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
    pub fn is_empty(self) -> bool {
        !(self.width > 0.0 && self.height > 0.0)
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
    pub fn intersect(self, other: Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() || !self.is_finite() || !other.is_finite() {
            return None;
        }
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > x && bottom > y).then_some(Self::new(x, y, right - x, bottom - y))
    }
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadius {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl CornerRadius {
    pub const fn uniform(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
        }
    }
}

impl Transform {
    pub fn apply(self, point: Point) -> Point {
        Point::new(
            point.x * self.scale_x + self.translate_x,
            point.y * self.scale_y + self.translate_y,
        )
    }
    pub fn combine(self, next: Self) -> Self {
        Self {
            translate_x: self.translate_x * next.scale_x + next.translate_x,
            translate_y: self.translate_y * next.scale_y + next.translate_y,
            scale_x: self.scale_x * next.scale_x,
            scale_y: self.scale_y * next.scale_y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opacity(pub f32);

impl Default for Opacity {
    fn default() -> Self {
        Self(1.0)
    }
}
impl Opacity {
    pub fn combined(self, other: Self) -> Self {
        let a = if self.0.is_finite() {
            self.0.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let b = if other.0.is_finite() {
            other.0.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self((a * b).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlendMode {
    #[default]
    SourceOver,
    Source,
    Multiply,
    Screen,
}

#[derive(Clone, Debug, Default)]
pub struct DamageRegion {
    rects: Vec<Rect>,
    bounds: Option<Rect>,
    limit: usize,
}

impl DamageRegion {
    pub fn new() -> Self {
        Self {
            rects: Vec::new(),
            bounds: None,
            limit: 32,
        }
    }
    pub fn with_limit(limit: usize) -> Self {
        Self {
            rects: Vec::new(),
            bounds: None,
            limit: limit.max(1),
        }
    }
    pub fn add(&mut self, rect: Rect) {
        if rect.is_empty() || !rect.is_finite() {
            return;
        }
        self.bounds = Some(self.bounds.map_or(rect, |bound| bound.union(rect)));
        for existing in &mut self.rects {
            if existing.intersect(rect).is_some() {
                *existing = existing.union(rect);
                return;
            }
        }
        self.rects.push(rect);
        if self.rects.len() > self.limit {
            self.rects = self.bounds.into_iter().collect();
        }
    }
    pub fn clear(&mut self) {
        self.rects.clear();
        self.bounds = None;
    }
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    pub fn bounds(&self) -> Option<Rect> {
        self.bounds
    }
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }
}

impl From<Color> for tiny_skia::Color {
    fn from(value: Color) -> Self {
        Self::from_rgba8(value.r, value.g, value.b, value.a)
    }
}

pub fn is_unit_axis_aligned(m: [f32; 9]) -> bool {
    const EPSILON: f32 = 0.0001;
    (m[0].abs() - 1.0).abs() <= EPSILON
        && (m[4].abs() - 1.0).abs() <= EPSILON
        && m[1].abs() <= EPSILON
        && m[3].abs() <= EPSILON
}

pub fn snap_to_buffer_pixel(value: f32, scale: f32) -> f32 {
    let safe_scale = 1.0_f32.max(scale);
    (value * safe_scale).round() / safe_scale
}
