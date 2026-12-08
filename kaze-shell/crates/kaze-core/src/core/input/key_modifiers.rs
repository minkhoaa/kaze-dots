pub const SHIFT: u32 = 1 << 0;
pub const CTRL: u32 = 1 << 1;
pub const ALT: u32 = 1 << 2;
pub const SUPER: u32 = 1 << 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_masks_match_wire_bits() {
        assert_eq!([SHIFT, CTRL, ALT, SUPER], [1, 2, 4, 8]);
    }
}
