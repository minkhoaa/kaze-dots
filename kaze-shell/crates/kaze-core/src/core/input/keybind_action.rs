#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum KeybindAction {
    Validate = 0,
    Cancel = 1,
    Left = 2,
    Right = 3,
    Up = 4,
    Down = 5,
    TabNext = 6,
    TabPrevious = 7,
    Delete = 8,
    Copy = 9,
    Save = 10,
    SelectAll = 11,
    CategoryNext = 12,
    CategoryPrevious = 13,
}

impl KeybindAction {
    pub const COUNT: usize = Self::CategoryPrevious as usize + 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discriminants_are_stable() {
        assert_eq!(KeybindAction::Validate as u8, 0);
        assert_eq!(KeybindAction::SelectAll as u8, 11);
        assert_eq!(KeybindAction::COUNT, 14);
    }
}
