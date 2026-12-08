use crate::ScreencopyImage;
use image::imageops;
use kaze_wayland::core_wl::wayland_connection::WaylandOutput;
use std::time::Duration;

pub const BLOCKING_CAPTURE_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Transform {
    #[default]
    Normal,
    Rot90,
    Rot180,
    Rot270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl From<i32> for Transform {
    fn from(value: i32) -> Self {
        use Transform::*;
        match value {
            1 => Rot90,
            2 => Rot180,
            3 => Rot270,
            4 => Flipped,
            5 => Flipped90,
            6 => Flipped180,
            7 => Flipped270,
            _ => Normal,
        }
    }
}

impl Transform {
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rot90 | Self::Rot270 | Self::Flipped90 | Self::Flipped270
        )
    }

    pub fn edge_point(self, x: i64, y: i64, w: i64, h: i64) -> (i64, i64) {
        use Transform::*;
        match self {
            Normal => (x, y),
            Rot90 => (h - y, x),
            Rot180 => (w - x, h - y),
            Rot270 => (y, w - x),
            Flipped => (w - x, y),
            Flipped90 => (h - y, w - x),
            Flipped180 => (x, h - y),
            Flipped270 => (y, x),
        }
    }

    pub fn apply(self, mut image: ScreencopyImage, y_invert: bool) -> ScreencopyImage {
        if y_invert {
            imageops::flip_vertical_in_place(&mut image);
        }
        use Transform::*;
        match self {
            Normal => image,
            Rot90 => imageops::rotate90(&image),
            Rot180 => {
                imageops::rotate180_in_place(&mut image);
                image
            }
            Rot270 => imageops::rotate270(&image),
            Flipped => {
                imageops::flip_horizontal_in_place(&mut image);
                image
            }
            Flipped90 => {
                imageops::flip_horizontal_in_place(&mut image);
                imageops::rotate90(&image)
            }
            Flipped180 => {
                imageops::flip_vertical_in_place(&mut image);
                image
            }
            Flipped270 => {
                imageops::flip_horizontal_in_place(&mut image);
                imageops::rotate270(&image)
            }
        }
    }
}

pub fn orient_capture_native(
    image: ScreencopyImage,
    y_invert: bool,
    output: &WaylandOutput,
) -> ScreencopyImage {
    let (w, h) = image.dimensions();
    let dims = (i64::from(w), i64::from(h));
    let logical = (
        i64::from(output.logical_width),
        i64::from(output.logical_height),
    );
    let physical = (i64::from(output.width), i64::from(output.height));
    let transform = if dims != logical || dims == physical {
        Transform::from(output.effective_transform())
    } else {
        Transform::Normal
    };
    transform.apply(image, y_invert)
}
