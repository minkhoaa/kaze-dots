use crate::annotation_document::AnnotationRect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl LogicalRect {
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }
    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }
    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let width = self.right().min(other.right()).saturating_sub(x);
        let height = self.bottom().min(other.bottom()).saturating_sub(y);
        (width > 0 && height > 0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }
    pub fn as_rect(self) -> AnnotationRect {
        AnnotationRect {
            x: self.x.into(),
            y: self.y.into(),
            width: self.width.into(),
            height: self.height.into(),
        }
    }
}

pub fn device_bounds(lo: f64, hi: f64, scale: f64, extent: u32) -> (u32, u32) {
    if !lo.is_finite() || !hi.is_finite() || !scale.is_finite() || scale <= 0.0 || hi <= lo {
        return (0, 0);
    }
    (
        ((lo * scale).floor() as u32).min(extent),
        ((hi * scale).ceil() as u32).min(extent),
    )
}

pub fn device_selection_extent(lo: i32, hi: i32, scale: f64, extent: u32) -> u32 {
    let (lo, hi) = device_bounds(lo.into(), hi.into(), scale, extent);
    hi.saturating_sub(lo)
}

pub fn device_pixels_per_logical_unit(mode: i32, logical: i32, fallback: f64) -> f64 {
    if mode > 0 && logical > 0 {
        f64::from(mode) / f64::from(logical)
    } else if fallback > 1.0 && fallback.is_finite() {
        fallback
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RegionPieceRatio {
    pub crop: (u32, u32),
    pub scale: (f64, f64),
}

pub fn region_canvas_scale(pieces: &[RegionPieceRatio]) -> f64 {
    pieces.iter().fold(1.0_f64, |s, p| {
        let sx = if p.scale.0.is_finite() && p.scale.0 > 0.0 {
            p.scale.0
        } else {
            1.0
        };
        let sy = if p.scale.1.is_finite() && p.scale.1 > 0.0 {
            p.scale.1
        } else {
            1.0
        };
        s.max(sx).max(sy)
    })
}

pub fn region_canvas_size(width: i32, height: i32, pieces: &[RegionPieceRatio]) -> (u32, u32) {
    match pieces {
        [] => (0, 0),
        [one] => one.crop,
        _ => {
            let scale = region_canvas_scale(pieces);
            (
                (f64::from(width) * scale).ceil() as u32,
                (f64::from(height) * scale).ceil() as u32,
            )
        }
    }
}
