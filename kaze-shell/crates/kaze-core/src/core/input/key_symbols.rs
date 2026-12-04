use xkeysym::key;

use super::key_modifiers::{ALT, CTRL, SHIFT, SUPER};

pub const fn is_enter(sym: u32) -> bool {
    matches!(sym, key::Return | key::KP_Enter)
}
pub const fn is_escape(sym: u32) -> bool {
    sym == key::Escape
}
pub const fn is_space(sym: u32) -> bool {
    sym == key::space
}
pub const fn is_enter_or_space(sym: u32) -> bool {
    is_enter(sym) || is_space(sym)
}
pub const fn is_backspace(sym: u32) -> bool {
    sym == key::BackSpace
}
pub const fn is_delete(sym: u32) -> bool {
    sym == key::Delete
}
pub const fn is_backspace_or_delete(sym: u32) -> bool {
    is_backspace(sym) || is_delete(sym)
}
pub const fn is_insert(sym: u32) -> bool {
    sym == key::Insert
}
pub const fn is_left(sym: u32) -> bool {
    sym == key::Left
}
pub const fn is_right(sym: u32) -> bool {
    sym == key::Right
}
pub const fn is_up(sym: u32) -> bool {
    sym == key::Up
}
pub const fn is_down(sym: u32) -> bool {
    sym == key::Down
}
pub const fn is_page_up(sym: u32) -> bool {
    matches!(sym, key::Page_Up | key::KP_Page_Up)
}
pub const fn is_page_down(sym: u32) -> bool {
    matches!(sym, key::Page_Down | key::KP_Page_Down)
}
pub const fn is_home(sym: u32) -> bool {
    sym == key::Home
}
pub const fn is_end(sym: u32) -> bool {
    sym == key::End
}
pub const fn is_tab(sym: u32) -> bool {
    matches!(sym, key::Tab | key::ISO_Left_Tab)
}

pub const fn is_modifier(sym: u32) -> bool {
    matches!(
        sym,
        key::Shift_L
            | key::Shift_R
            | key::Control_L
            | key::Control_R
            | key::Caps_Lock
            | key::Shift_Lock
            | key::Meta_L
            | key::Meta_R
            | key::Alt_L
            | key::Alt_R
            | key::Super_L
            | key::Super_R
            | key::Hyper_L
            | key::Hyper_R
            | key::ISO_Level3_Shift
            | key::ISO_Level5_Shift
            | key::Mode_switch
            | key::Num_Lock
    )
}

pub const fn is_super_modifier(sym: u32) -> bool {
    matches!(
        sym,
        key::Super_L | key::Super_R | key::Hyper_L | key::Hyper_R | key::Meta_L | key::Meta_R
    )
}

pub const fn modifier_mask(sym: u32) -> u32 {
    match sym {
        key::Shift_L | key::Shift_R => SHIFT,
        key::Control_L | key::Control_R => CTRL,
        key::Alt_L | key::Alt_R => ALT,
        _ if is_super_modifier(sym) => SUPER,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_aliases_and_modifier_distinctions() {
        assert!(is_enter_or_space(key::KP_Enter));
        assert!(is_page_up(key::KP_Prior));
        assert!(is_page_down(key::KP_Next));
        assert!(is_tab(key::ISO_Left_Tab));
        assert_eq!(modifier_mask(key::Hyper_R), SUPER);
        assert_eq!(modifier_mask(key::Control_L), CTRL);
        assert!(is_modifier(key::Num_Lock));
        assert_eq!(modifier_mask(key::Num_Lock), 0);
        assert!(!is_modifier(key::KP_Enter));
    }
}
