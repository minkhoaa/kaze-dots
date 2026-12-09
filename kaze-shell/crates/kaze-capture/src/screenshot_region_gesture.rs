use crate::annotation_document::{AnnotationPoint as Point, AnnotationRect as Rect};

pub const REGION_HANDLE_MARGIN: f64 = 15.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayCursorHint {
    #[default]
    Default,
    Crosshair,
    Move,
    NsResize,
    EwResize,
    NwseResize,
    NeswResize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragMode {
    #[default]
    None,
    NewSelection,
    TopEdge,
    BottomEdge,
    LeftEdge,
    RightEdge,
    TopLeftCorner,
    TopRightCorner,
    BottomLeftCorner,
    BottomRightCorner,
    Move,
}

impl DragMode {
    pub fn cursor_hint(self) -> OverlayCursorHint {
        match self {
            Self::TopEdge | Self::BottomEdge => OverlayCursorHint::NsResize,
            Self::LeftEdge | Self::RightEdge => OverlayCursorHint::EwResize,
            Self::TopLeftCorner | Self::BottomRightCorner => OverlayCursorHint::NwseResize,
            Self::TopRightCorner | Self::BottomLeftCorner => OverlayCursorHint::NeswResize,
            Self::Move => OverlayCursorHint::Move,
            Self::None | Self::NewSelection => OverlayCursorHint::Crosshair,
        }
    }
}

pub fn hit_test_selection(p: Point, r: Rect, margin: f64) -> DragMode {
    if !r.inflate(margin).contains(p) {
        return DragMode::None;
    }
    let side = |v: f64, lo: f64, hi: f64| {
        let l = (v - lo).abs();
        let h = (v - hi).abs();
        if l < h && l <= margin {
            -1
        } else if h <= margin {
            1
        } else {
            0
        }
    };
    let x = side(p.x, r.x, r.right());
    let y = side(p.y, r.y, r.bottom());
    if (x == 0 && (p.x < r.x || p.x > r.right())) || (y == 0 && (p.y < r.y || p.y > r.bottom())) {
        return DragMode::None;
    }
    edges(
        x,
        y,
        if r.contains(p) {
            DragMode::Move
        } else {
            DragMode::None
        },
    )
}

fn edges(x: i8, y: i8, center: DragMode) -> DragMode {
    use DragMode::*;
    match (x, y) {
        (-1, -1) => TopLeftCorner,
        (1, -1) => TopRightCorner,
        (-1, 1) => BottomLeftCorner,
        (1, 1) => BottomRightCorner,
        (-1, 0) => LeftEdge,
        (1, 0) => RightEdge,
        (0, -1) => TopEdge,
        (0, 1) => BottomEdge,
        _ => center,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RegionPress {
    pub selection: Option<Rect>,
    pub modifier_mode: bool,
    pub modifier_held: bool,
    pub right_button: bool,
    pub point: Point,
    pub margin: f64,
}

pub fn region_press_gesture(press: RegionPress) -> DragMode {
    use DragMode::*;
    if let Some(r) = press
        .selection
        .filter(|_| !press.modifier_mode || press.modifier_held)
    {
        if !press.modifier_mode {
            let mode = hit_test_selection(press.point, r, press.margin);
            return if mode == None { NewSelection } else { mode };
        }
        if !press.right_button {
            return Move;
        }
        if !r.inflate(press.margin).contains(press.point) {
            return None;
        }
        let third = |p: f64, start: f64, size: f64| {
            if p < start + size / 3.0 {
                -1
            } else if p >= start + 2.0 * size / 3.0 {
                1
            } else {
                0
            }
        };
        return edges(
            third(press.point.x, r.x, r.width),
            third(press.point.y, r.y, r.height),
            None,
        );
    }
    if press.right_button {
        None
    } else {
        NewSelection
    }
}

pub fn is_region_confirm_key(symbol: u32, space_modifier: bool) -> bool {
    matches!(symbol, 0xff0d | 0xff8d) || (!space_modifier && symbol == 0x20)
}

#[derive(Clone, Copy, Debug)]
pub struct RegionDrag {
    pub mode: DragMode,
    pub start: Point,
    pub original: Rect,
}

impl RegionDrag {
    pub fn update(self, p: Point, desktop: Rect) -> Rect {
        use DragMode::*;
        if !p.finite()
            || !desktop.x.is_finite()
            || !desktop.y.is_finite()
            || !desktop.width.is_finite()
            || !desktop.height.is_finite()
            || desktop.width <= 0.0
            || desktop.height <= 0.0
        {
            return self.original;
        }
        let p = Point::new(
            p.x.clamp(desktop.x, desktop.right()),
            p.y.clamp(desktop.y, desktop.bottom()),
        );
        let r = self.original;
        let dx = p.x - self.start.x;
        let dy = p.y - self.start.y;
        if self.mode == NewSelection {
            return Rect::from_points(self.start, p);
        }
        if self.mode == Move {
            return Rect {
                x: (r.x + dx).clamp(desktop.x, (desktop.right() - r.width).max(desktop.x)),
                y: (r.y + dy).clamp(desktop.y, (desktop.bottom() - r.height).max(desktop.y)),
                ..r
            };
        }
        let (mut left, mut top, mut right, mut bottom) = (r.x, r.y, r.right(), r.bottom());
        if matches!(self.mode, LeftEdge | TopLeftCorner | BottomLeftCorner) {
            left = (left + dx).clamp(desktop.x, desktop.right());
        }
        if matches!(self.mode, RightEdge | TopRightCorner | BottomRightCorner) {
            right = (right + dx).clamp(desktop.x, desktop.right());
        }
        if matches!(self.mode, TopEdge | TopLeftCorner | TopRightCorner) {
            top = (top + dy).clamp(desktop.y, desktop.bottom());
        }
        if matches!(self.mode, BottomEdge | BottomLeftCorner | BottomRightCorner) {
            bottom = (bottom + dy).clamp(desktop.y, desktop.bottom());
        }
        Rect::from_points(Point::new(left, top), Point::new(right, bottom))
    }
}
