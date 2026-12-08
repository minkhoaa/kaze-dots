use std::convert::TryFrom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenPositionAnchor {
    pub anchor: u32,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
}

pub fn screen_position_anchor(position: &str, edge: i32) -> ScreenPositionAnchor {
    let top = matches!(position, "top_left" | "top_center" | "top_right");
    let bottom = matches!(position, "bottom_left" | "bottom_center" | "bottom_right");
    let left = matches!(position, "top_left" | "center_left" | "bottom_left");
    let right = matches!(position, "top_right" | "center_right" | "bottom_right");
    let mut anchor = 0;
    if top {
        anchor |= 1;
    }
    if bottom {
        anchor |= 2;
    }
    if left {
        anchor |= 4;
    }
    if right {
        anchor |= 8;
    }
    ScreenPositionAnchor {
        anchor,
        margin_top: if top { edge } else { 0 },
        margin_right: if right { edge } else { 0 },
        margin_bottom: if bottom { edge } else { 0 },
        margin_left: if left { edge } else { 0 },
    }
}

pub fn screen_position_anchor_from_i64(position: &str, edge: i64) -> Option<ScreenPositionAnchor> {
    i32::try_from(edge)
        .ok()
        .map(|value| screen_position_anchor(position, value))
}
