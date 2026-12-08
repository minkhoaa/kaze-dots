#![deny(clippy::unwrap_used)]

pub mod controls;
pub mod focus;
pub mod geometry;
pub mod input;
pub mod kit_controls;
pub mod kit_layout;
pub mod layout;
pub mod paint;
pub mod palette;
pub mod signal;
pub mod style;
pub mod tree;
pub mod virtual_grid_layout;
pub mod widget;

pub use geometry::{Alignment, Axis, Constraints, EdgeInsets, Point, Rect, Size};
pub use paint::{DrawCommand, DrawList, HitRegion};
pub use palette::{ColorRole, Palette};
pub use style::{
    ThemeStyle, BAR_CAPSULE_PADDING, BAR_THICKNESS_DEFAULT, BASE_GLYPH_SIZE, BORDER_WIDTH,
    CARD_PADDING, CONTROL_HEIGHT, CONTROL_HEIGHT_LG, CONTROL_HEIGHT_SM, FOCUS_RING_WIDTH,
    FONT_SIZE_BODY, FONT_SIZE_CAPTION, FONT_SIZE_HEADER, FONT_SIZE_MINI, FONT_SIZE_TITLE,
    PANEL_PADDING, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, SCROLL_WHEEL_STEP,
    SLIDER_MIN_THUMB_RADIUS, SLIDER_THUMB_RADIUS, SLIDER_TRACK_HEIGHT, SPACE_LG, SPACE_MD,
    SPACE_SM, SPACE_XS, TOGGLE_HEIGHT, TOGGLE_THUMB_PADDING, TOGGLE_THUMB_SIZE, TOGGLE_WIDTH,
};
pub use tree::{UiRoot, WidgetId};
pub use virtual_grid_layout::{GridSection, VirtualGridLayout};
pub use widget::WidgetKind;

pub(crate) fn zeroize_string(text: &mut String) {
    let vec = unsafe { text.as_mut_vec() };
    vec.clear();
    for slot in vec.spare_capacity_mut() {
        unsafe {
            std::ptr::write_volatile(slot.as_mut_ptr(), 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod zeroize_tests {
    use super::zeroize_string;

    #[test]
    fn zeroize_string_overwrites_entire_capacity() {
        let mut secret = String::with_capacity(32);
        secret.push_str("super-secret-passphrase");
        let cap = secret.capacity();
        assert!(cap >= 32);
        zeroize_string(&mut secret);
        assert!(secret.is_empty());
        assert_eq!(secret.capacity(), cap);
        let vec = unsafe { secret.as_mut_vec() };
        for slot in vec.spare_capacity_mut() {
            assert_eq!(unsafe { slot.assume_init_read() }, 0);
        }

        let mut empty = String::new();
        zeroize_string(&mut empty);
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);
    }
}
