#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(self, point: Point) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl EdgeInsets {
    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constraints {
    pub min: Size,
    pub max: Size,
}

fn constrain_axis(value: f32, min: f32, max: f32) -> f32 {
    let lo = if min.is_finite() { min.max(0.0) } else { 0.0 };
    let hi = if max.is_nan() {
        f32::INFINITY
    } else {
        max.max(lo)
    };
    let v = if value.is_nan() { lo } else { value };
    v.min(hi).max(lo)
}

impl Constraints {
    pub fn constrain(self, size: Size) -> Size {
        Size {
            width: constrain_axis(size.width, self.min.width, self.max.width),
            height: constrain_axis(size.height, self.min.height, self.max.height),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    Start,
    Center,
    End,
    Stretch,
    SpaceBetween,
    SpaceAround,
}
