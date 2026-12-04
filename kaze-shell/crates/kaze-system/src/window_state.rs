#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WindowMinimizeState {
    pub minimized: bool,
    pub minimizable: bool,
}
