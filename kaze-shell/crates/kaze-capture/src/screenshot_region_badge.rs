use crate::annotation_document::{AnnotationPoint as Point, AnnotationRect as Rect};

pub fn place_region_badge(surface: (f64, f64), selection: Rect, badge: (f64, f64)) -> Point {
    let margin = 4.0_f64;
    let gap = 8.0_f64;
    let max_x = (surface.0 - badge.0 - margin).max(margin);
    let max_y = (surface.1 - badge.1 - margin).max(margin);
    let x = selection.x.clamp(margin, max_x);
    let y = selection.y.clamp(margin, max_y);
    let above = selection.y - gap - badge.1;
    let below = selection.bottom() + gap;
    let right = selection.right() + gap;
    let left = selection.x - gap - badge.0;
    if above >= margin {
        Point::new(x, above)
    } else if below <= max_y {
        Point::new(x, below)
    } else if right <= max_x {
        Point::new(right, y)
    } else if left >= margin {
        Point::new(left.min(max_x), y)
    } else {
        Point::new(
            (selection.x + gap).clamp(margin, max_x),
            (selection.y + gap).clamp(margin, max_y),
        )
    }
}
