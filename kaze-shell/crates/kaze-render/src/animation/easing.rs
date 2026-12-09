#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseOutCubic,
    EaseInOutCubic,
    EaseOutBack,
    ExpressiveFastSpatial,
    ExpressiveDefaultSpatial,
    ExpressiveSlowSpatial,
    ExpressiveFastEffects,
    ExpressiveDefaultEffects,
    EmphasizedDecel,
    EmphasizedAccel,
}

impl Easing {
    pub fn sample(self, t: f32) -> f32 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Self::Linear => t,
            Self::EaseIn | Self::EaseInQuad => t * t,
            Self::EaseOut | Self::EaseOutQuad => t * (2.0 - t),
            Self::EaseOutCubic => (t - 1.0).powi(3) + 1.0,
            Self::EaseOutBack => {
                let f = t - 1.0;
                1.0 + 2.70158 * f.powi(3) + 1.70158 * f.powi(2)
            }
            Self::EaseInOut | Self::EaseInOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Self::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t.powi(3)
                } else {
                    0.5 * (2.0 * t - 2.0).powi(3) + 1.0
                }
            }
            Self::ExpressiveFastSpatial => cubic_bezier(t, 0.42, 1.67, 0.21, 0.90),
            Self::ExpressiveDefaultSpatial => cubic_bezier(t, 0.38, 1.21, 0.22, 1.00),
            Self::ExpressiveSlowSpatial => cubic_bezier(t, 0.39, 1.29, 0.35, 0.98),
            Self::ExpressiveFastEffects => cubic_bezier(t, 0.31, 0.94, 0.34, 1.00),
            Self::ExpressiveDefaultEffects => cubic_bezier(t, 0.34, 0.80, 0.34, 1.00),
            Self::EmphasizedDecel => cubic_bezier(t, 0.05, 0.70, 0.10, 1.00),
            Self::EmphasizedAccel => cubic_bezier(t, 0.30, 0.00, 0.80, 0.15),
        }
    }
}

pub fn cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let target = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..20 {
        let u = (low + high) * 0.5;
        let x = bezier(u, x1, x2);
        if x < target {
            low = u;
        } else {
            high = u;
        }
    }
    bezier((low + high) * 0.5, y1, y2)
}

fn bezier(t: f32, p1: f32, p2: f32) -> f32 {
    3.0 * (1.0 - t).powi(2) * t * p1 + 3.0 * (1.0 - t) * t.powi(2) * p2 + t.powi(3)
}
