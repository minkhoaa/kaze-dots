use kaze_render::core::styles::{ShadowStyle, SurfaceShadowBleed};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HorizontalAttachment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerticalAttachment {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attachment {
    pub horizontal: HorizontalAttachment,
    pub vertical: VerticalAttachment,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePaintGeometry {
    pub bleed: SurfaceShadowBleed,
    pub content_width: f32,
    pub content_height: f32,
    pub surface_width: u32,
    pub surface_height: u32,
    pub content_x: f32,
    pub content_y: f32,
    pub input_rect: LogicalRect,
}

pub fn compute_popup_geometry(
    content_w: f32,
    content_h: f32,
    shadow: ShadowStyle,
    component_shadow: bool,
) -> SurfacePaintGeometry {
    let content_width = content_w.max(1.0);
    let content_height = content_h.max(1.0);
    let bleed = if component_shadow {
        let (offset_x, offset_y) = shadow_offset(shadow.direction);
        SurfaceShadowBleed {
            left: 12 + (-offset_x).max(0) + 2,
            right: 12 + offset_x.max(0) + 2,
            top: 12 + (-offset_y).max(0) + 2,
            bottom: 12 + offset_y.max(0) + 2,
        }
    } else {
        SurfaceShadowBleed {
            left: 0,
            right: 0,
            top: 0,
            bottom: 0,
        }
    };
    let surface_width = (content_width + (bleed.left + bleed.right) as f32)
        .ceil()
        .max(1.0) as u32;
    let surface_height = (content_height + (bleed.top + bleed.bottom) as f32)
        .ceil()
        .max(1.0) as u32;
    let input_rect = LogicalRect {
        x: bleed.left,
        y: bleed.top,
        width: content_width.round() as i32,
        height: content_height.round() as i32,
    };
    SurfacePaintGeometry {
        bleed,
        content_width,
        content_height,
        surface_width,
        surface_height,
        content_x: bleed.left as f32,
        content_y: bleed.top as f32,
        input_rect,
    }
}

pub fn adjusted_offset_x(
    base_offset: i32,
    geom: &SurfacePaintGeometry,
    attachment: HorizontalAttachment,
) -> i32 {
    match attachment {
        HorizontalAttachment::Left => base_offset - geom.bleed.left,
        HorizontalAttachment::Right => base_offset + geom.bleed.right,
        HorizontalAttachment::Center => {
            base_offset + ((geom.bleed.right - geom.bleed.left) as f32 * 0.5).round() as i32
        }
    }
}

pub fn adjusted_offset_y(
    base_offset: i32,
    geom: &SurfacePaintGeometry,
    attachment: VerticalAttachment,
) -> i32 {
    match attachment {
        VerticalAttachment::Top => base_offset - geom.bleed.top,
        VerticalAttachment::Bottom => base_offset + geom.bleed.bottom,
        VerticalAttachment::Center => {
            base_offset + ((geom.bleed.bottom - geom.bleed.top) as f32 * 0.5).round() as i32
        }
    }
}

pub fn fractional_buffer_size(logical_w: u32, logical_h: u32, scale_120: u32) -> (u32, u32) {
    let scaled = |logical: u32| ((logical as u64 * scale_120 as u64 + 60) / 120).max(1) as u32;
    (scaled(logical_w), scaled(logical_h))
}

fn shadow_offset(direction: impl Into<ShadowDirection>) -> (i32, i32) {
    match direction.into() {
        ShadowDirection::Center => (0, 0),
        ShadowDirection::Down => (0, 2),
        ShadowDirection::Up => (0, -2),
        ShadowDirection::Left => (-2, 0),
        ShadowDirection::Right => (2, 0),
        ShadowDirection::DownLeft => (-2, 2),
        ShadowDirection::DownRight => (2, 2),
        ShadowDirection::UpLeft => (-2, -2),
        ShadowDirection::UpRight => (2, -2),
    }
}

#[derive(Clone, Copy)]
enum ShadowDirection {
    Center,
    Down,
    Up,
    Left,
    Right,
    DownLeft,
    DownRight,
    UpLeft,
    UpRight,
}

impl From<kaze_render::core::styles::ShadowDirection> for ShadowDirection {
    fn from(direction: kaze_render::core::styles::ShadowDirection) -> Self {
        match direction {
            kaze_render::core::styles::ShadowDirection::Center => Self::Center,
            kaze_render::core::styles::ShadowDirection::Down => Self::Down,
            kaze_render::core::styles::ShadowDirection::Up => Self::Up,
            kaze_render::core::styles::ShadowDirection::Left => Self::Left,
            kaze_render::core::styles::ShadowDirection::Right => Self::Right,
            kaze_render::core::styles::ShadowDirection::DownLeft => Self::DownLeft,
            kaze_render::core::styles::ShadowDirection::DownRight => Self::DownRight,
            kaze_render::core::styles::ShadowDirection::UpLeft => Self::UpLeft,
            kaze_render::core::styles::ShadowDirection::UpRight => Self::UpRight,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_popup_geometry, fractional_buffer_size};
    use kaze_render::core::styles::{ShadowDirection, ShadowStyle};

    fn down_shadow() -> ShadowStyle {
        ShadowStyle {
            direction: ShadowDirection::Down,
            alpha: 0.55,
        }
    }

    #[test]
    fn down_shadow_popup_geometry_matches_oracle() {
        let geometry = compute_popup_geometry(560.0, 500.0, down_shadow(), true);
        assert_eq!(geometry.bleed.left, 14);
        assert_eq!(geometry.bleed.top, 14);
        assert_eq!(geometry.bleed.right, 14);
        assert_eq!(geometry.bleed.bottom, 16);
        assert_eq!(
            (geometry.surface_width, geometry.surface_height),
            (588, 530)
        );
        assert_eq!(geometry.input_rect.x, 14);
        assert_eq!(geometry.input_rect.y, 14);
        assert_eq!(geometry.input_rect.width, 560);
        assert_eq!(geometry.input_rect.height, 500);
    }

    #[test]
    fn disabled_shadow_has_no_bleed_or_extent() {
        let geometry = compute_popup_geometry(560.0, 500.0, down_shadow(), false);
        assert_eq!(geometry.bleed.left, 0);
        assert_eq!(geometry.bleed.top, 0);
        assert_eq!(geometry.bleed.right, 0);
        assert_eq!(geometry.bleed.bottom, 0);
        assert_eq!(
            (geometry.surface_width, geometry.surface_height),
            (560, 500)
        );
    }

    #[test]
    fn fractional_extent_uses_nearest_120th_pixel() {
        assert_eq!(fractional_buffer_size(1, 2, 180), (2, 3));
        assert_eq!(fractional_buffer_size(0, 0, 120), (1, 1));
        assert_eq!(fractional_buffer_size(560, 500, 150), (700, 625));
    }
}
