use crate::core::{Color, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorF {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for ColorF {
    fn default() -> Self {
        Self::rgba(0.0, 0.0, 0.0, 1.0)
    }
}

impl ColorF {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn transparent() -> Self {
        Self::rgba(0.0, 0.0, 0.0, 0.0)
    }

    pub const fn white() -> Self {
        Self::rgba(1.0, 1.0, 1.0, 1.0)
    }

    pub const fn black() -> Self {
        Self::rgba(0.0, 0.0, 0.0, 1.0)
    }

    pub fn from_u8_color(color: Color) -> Self {
        Self::rgba(
            f32::from(color.r) / 255.0,
            f32::from(color.g) / 255.0,
            f32::from(color.b) / 255.0,
            f32::from(color.a) / 255.0,
        )
    }

    pub fn to_u8_color(self) -> Color {
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color::rgba(
            channel(self.r),
            channel(self.g),
            channel(self.b),
            channel(self.a),
        )
    }

    pub const fn to_premultiplied(self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }

    pub fn lerp_srgb(self, other: Self, t: f32) -> Self {
        Self::rgba(
            self.r + (other.r - self.r) * t,
            self.g + (other.g - self.g) * t,
            self.b + (other.b - self.b) * t,
            self.a + (other.a - self.a) * t,
        )
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn multiply_alpha(self, factor: f32) -> Self {
        Self {
            a: self.a * factor,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    pub m: [f32; 9],
}

impl Default for Mat3 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Mat3 {
    pub const fn identity() -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        }
    }

    pub const fn translate(x: f32, y: f32) -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, 1.0],
        }
    }

    pub const fn scale_about(cx: f32, cy: f32, sx: f32, sy: f32) -> Self {
        Self {
            m: [
                sx,
                0.0,
                0.0,
                0.0,
                sy,
                0.0,
                cx * (1.0 - sx),
                cy * (1.0 - sy),
                1.0,
            ],
        }
    }

    pub fn rotate_about(cx: f32, cy: f32, radians: f32) -> Self {
        let (sin, cos) = radians.sin_cos();
        Self {
            m: [
                cos,
                sin,
                0.0,
                -sin,
                cos,
                0.0,
                cx - cos * cx + sin * cy,
                cy - sin * cx - cos * cy,
                1.0,
            ],
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Self) -> Self {
        let mut out = [0.0; 9];
        for col in 0..3 {
            for row in 0..3 {
                out[col * 3 + row] = self.m[row] * other.m[col * 3]
                    + self.m[3 + row] * other.m[col * 3 + 1]
                    + self.m[6 + row] * other.m[col * 3 + 2];
            }
        }
        Self { m: out }
    }

    pub fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.m[0] * x + self.m[3] * y + self.m[6],
            self.m[1] * x + self.m[4] * y + self.m[7],
        )
    }

    pub fn inverse(self) -> Option<Self> {
        let m = self.m;
        if !m.iter().all(|v| v.is_finite()) {
            return None;
        }
        let det = m[0] * (m[4] * m[8] - m[7] * m[5]) - m[3] * (m[1] * m[8] - m[7] * m[2])
            + m[6] * (m[1] * m[5] - m[4] * m[2]);
        if !det.is_finite() || det.abs() <= 0.000001 {
            return None;
        }
        let d = 1.0 / det;
        let inv = Self {
            m: [
                (m[4] * m[8] - m[7] * m[5]) * d,
                (m[7] * m[2] - m[1] * m[8]) * d,
                (m[1] * m[5] - m[4] * m[2]) * d,
                (m[6] * m[5] - m[3] * m[8]) * d,
                (m[0] * m[8] - m[6] * m[2]) * d,
                (m[3] * m[2] - m[0] * m[5]) * d,
                (m[3] * m[7] - m[6] * m[4]) * d,
                (m[6] * m[1] - m[0] * m[7]) * d,
                (m[0] * m[4] - m[3] * m[1]) * d,
            ],
        };
        inv.m.iter().all(|v| v.is_finite()).then_some(inv)
    }

    pub fn is_unit_axis_aligned(self) -> bool {
        const EPSILON: f32 = 0.0001;
        (self.m[0].abs() - 1.0).abs() <= EPSILON
            && (self.m[4].abs() - 1.0).abs() <= EPSILON
            && self.m[1].abs() <= EPSILON
            && self.m[3].abs() <= EPSILON
    }

    pub fn translation(self) -> (f32, f32) {
        (self.m[6], self.m[7])
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CornerShape {
    #[default]
    Convex,
    Concave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerShapes {
    pub tl: CornerShape,
    pub tr: CornerShape,
    pub br: CornerShape,
    pub bl: CornerShape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Radii {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Radii {
    pub const fn uniform(r: f32) -> Self {
        Self {
            tl: r,
            tr: r,
            br: r,
            bl: r,
        }
    }

    pub fn is_zero(self) -> bool {
        self.tl == 0.0 && self.tr == 0.0 && self.br == 0.0 && self.bl == 0.0
    }

    pub fn clamped_for(self, w: f32, h: f32) -> Self {
        let limit = (w.max(0.0) * 0.5).min(h.max(0.0) * 0.5);
        Self {
            tl: self.tl.max(0.0).min(limit),
            tr: self.tr.max(0.0).min(limit),
            br: self.br.max(0.0).min(limit),
            bl: self.bl.max(0.0).min(limit),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectInsets {
    pub const fn uniform(value: f32) -> Self {
        Self {
            left: value,
            top: value,
            right: value,
            bottom: value,
        }
    }

    pub fn clamp_nonneg(self) -> Self {
        Self {
            left: self.left.max(0.0),
            top: self.top.max(0.0),
            right: self.right.max(0.0),
            bottom: self.bottom.max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GradientStop {
    pub color: ColorF,
    pub position: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gradient4 {
    pub stops: [GradientStop; 4],
    pub count: u8,
    pub angle_rad: f32,
}

impl Gradient4 {
    pub fn sanitize(&mut self) {
        if !self.angle_rad.is_finite() {
            self.angle_rad = 0.0;
        }
        let clamp_ch = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let count = usize::from(self.count.min(4));
        self.count = count as u8;
        let mut previous = 0.0_f32;
        for stop in self.stops.iter_mut().take(count) {
            let pos = if stop.position.is_finite() {
                stop.position.clamp(0.0, 1.0)
            } else {
                previous
            };
            stop.position = pos.max(previous);
            stop.color = ColorF::rgba(
                clamp_ch(stop.color.r),
                clamp_ch(stop.color.g),
                clamp_ch(stop.color.b),
                clamp_ch(stop.color.a),
            );
            previous = stop.position;
        }
    }

    pub fn evaluate(self, t: f32) -> ColorF {
        let count = usize::from(self.count.min(4));
        if count == 0 {
            return ColorF::transparent();
        }
        if count == 1 || t <= self.stops[0].position {
            return self.stops[0].color;
        }
        for pair in self.stops[..count].windows(2) {
            if t <= pair[1].position {
                let amount = ((t - pair[0].position)
                    / (pair[1].position - pair[0].position).max(0.0001))
                .clamp(0.0, 1.0);
                return pair[0].color.lerp_srgb(pair[1].color, amount);
            }
        }
        self.stops[count - 1].color
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FillStyle {
    #[default]
    None,
    Solid(ColorF),
    LinearGradient(Gradient4),
    Inverted(ColorF),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectCutout {
    pub rect: Rect,
    pub radii: Radii,
    pub corners: CornerShapes,
    pub insets: RectInsets,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectStyle {
    pub fill: FillStyle,
    pub border_color: ColorF,
    pub border_width: f32,
    pub radii: Radii,
    pub corners: CornerShapes,
    pub insets: RectInsets,
    pub softness: f32,
    pub hard_edges: bool,
    pub cutout: Option<RectCutout>,
    pub exclusion: Option<RectCutout>,
}

impl Default for RectStyle {
    fn default() -> Self {
        Self {
            fill: FillStyle::None,
            border_color: ColorF::default(),
            border_width: 0.0,
            radii: Radii::default(),
            corners: CornerShapes::default(),
            insets: RectInsets::default(),
            softness: 1.0,
            hard_edges: false,
            cutout: None,
            exclusion: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShadowDirection {
    Center,
    #[default]
    Down,
    Up,
    Left,
    Right,
    DownLeft,
    DownRight,
    UpLeft,
    UpRight,
}

impl ShadowDirection {
    pub const fn offset(self) -> (i32, i32) {
        match self {
            Self::Center => (0, 0),
            Self::Down => (0, 2),
            Self::Up => (0, -2),
            Self::Left => (-2, 0),
            Self::Right => (2, 0),
            Self::DownLeft => (-2, 2),
            Self::DownRight => (2, 2),
            Self::UpLeft => (-2, -2),
            Self::UpRight => (2, -2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowStyle {
    pub direction: ShadowDirection,
    pub alpha: f32,
}

impl Default for ShadowStyle {
    fn default() -> Self {
        Self {
            direction: ShadowDirection::Down,
            alpha: 0.55,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SurfaceShadowBleed {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl SurfaceShadowBleed {
    pub fn compute(shadow: ShadowStyle, enabled: bool, safety_pad: i32) -> Self {
        if !enabled {
            return Self::default();
        }
        let (x, y) = shadow.direction.offset();
        let base = 12 + safety_pad.max(0);
        Self {
            left: base + (-x).max(0),
            top: base + (-y).max(0),
            right: base + x.max(0),
            bottom: base + y.max(0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ImageFitMode {
    #[default]
    Stretch,
    Cover,
    Contain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageScrim {
    pub stops: [GradientStop; 4],
    pub count: u8,
    pub angle_rad: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageStyle {
    pub tint: ColorF,
    pub saturation: f32,
    pub monochrome_tint: bool,
    pub alpha_mask_tint: bool,
    pub opacity: f32,
    pub radius: f32,
    pub border_color: ColorF,
    pub border_width: f32,
    pub fit_mode: ImageFitMode,
    pub scrim: Option<ImageScrim>,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            tint: ColorF::white(),
            saturation: 1.0,
            monochrome_tint: false,
            alpha_mask_tint: false,
            opacity: 1.0,
            radius: 0.0,
            border_color: ColorF::default(),
            border_width: 0.0,
            fit_mode: ImageFitMode::Stretch,
            scrim: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphStyle {
    pub tint: ColorF,
    pub tinted: bool,
    pub opacity: f32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl Default for GlyphStyle {
    fn default() -> Self {
        Self {
            tint: ColorF::white(),
            tinted: true,
            opacity: 1.0,
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingStyle {
    pub track_color: ColorF,
    pub fill_color: ColorF,
    pub thickness: f32,
    pub progress: f32,
    pub opacity: f32,
}

impl Default for RingStyle {
    fn default() -> Self {
        Self {
            track_color: ColorF::default(),
            fill_color: ColorF::default(),
            thickness: 2.0,
            progress: 0.0,
            opacity: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpinnerStyle {
    pub track_color: ColorF,
    pub fill_color: ColorF,
    pub thickness: f32,
    pub opacity: f32,
}

impl Default for SpinnerStyle {
    fn default() -> Self {
        Self {
            track_color: ColorF::default(),
            fill_color: ColorF::default(),
            thickness: 2.0,
            opacity: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PipelineBlend {
    Disabled,
    #[default]
    StraightAlpha,
    PremultipliedAlpha,
    DestinationOut,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Scissor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_bleed_matches_default_contract() {
        let bleed = SurfaceShadowBleed::compute(ShadowStyle::default(), true, 2);
        assert_eq!(
            bleed,
            SurfaceShadowBleed {
                left: 14,
                top: 14,
                right: 14,
                bottom: 16
            }
        );
        assert_eq!(
            SurfaceShadowBleed::compute(ShadowStyle::default(), false, 2),
            SurfaceShadowBleed::default()
        );
    }

    #[test]
    fn matrix_transform_and_inverse_round_trip() {
        let matrix = Mat3::translate(7.0, -3.0).mul(Mat3::rotate_about(2.0, 4.0, 0.4));
        let point = matrix.transform_point(5.0, 8.0);
        let inverse = matrix.inverse();
        assert!(inverse.is_some());
        let restored = inverse.map(|value| value.transform_point(point.0, point.1));
        assert!(restored
            .is_some_and(|value| (value.0 - 5.0).abs() < 0.0001 && (value.1 - 8.0).abs() < 0.0001));
        assert!(Mat3 { m: [0.0; 9] }.inverse().is_none());
        assert!(Mat3 {
            m: [1.0e-2, 0.0, 0.0, 0.0, 1.0e-2, 0.0, 1.0e38, 0.0, 1.0]
        }
        .inverse()
        .is_none());
        assert!(Mat3::translate(f32::NAN, 0.0).inverse().is_none());
    }

    #[test]
    fn gradient_positions_are_clamped_and_ordered() {
        let mut gradient = Gradient4 {
            stops: [
                GradientStop {
                    color: ColorF::black(),
                    position: 0.7,
                },
                GradientStop {
                    color: ColorF::white(),
                    position: 0.2,
                },
                GradientStop {
                    color: ColorF::white(),
                    position: 1.4,
                },
                GradientStop {
                    color: ColorF::black(),
                    position: -1.0,
                },
            ],
            count: 4,
            angle_rad: 0.0,
        };
        gradient.sanitize();
        assert_eq!(
            gradient.stops.map(|stop| stop.position),
            [0.7, 0.7, 1.0, 1.0]
        );
        assert_eq!(gradient.evaluate(0.7), ColorF::black());

        let mut nan_grad = Gradient4 {
            stops: [
                GradientStop {
                    color: ColorF::rgba(f32::NAN, 2.0, -1.0, f32::INFINITY),
                    position: f32::NAN,
                },
                GradientStop::default(),
                GradientStop::default(),
                GradientStop::default(),
            ],
            count: 1,
            angle_rad: f32::NAN,
        };
        nan_grad.sanitize();
        assert_eq!(nan_grad.angle_rad, 0.0);
        assert_eq!(nan_grad.stops[0].color, ColorF::rgba(0.0, 1.0, 0.0, 0.0));
    }

    #[test]
    fn color_premultiplication_scales_rgb_by_alpha() {
        let color = ColorF::rgba(0.8, 0.4, 0.2, 0.5);
        assert_eq!(color.to_premultiplied(), [0.4, 0.2, 0.1, 0.5]);
    }
}
