use crate::geometry::{Point, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Move(Point),
    Press { position: Point, button: u32 },
    Release { position: Point, button: u32 },
    Scroll { position: Point, dx: f32, dy: f32 },
    Leave,
    TouchCancel,
    KeyPress { key: String, modifiers: Modifiers },
    KeyRelease { key: String, modifiers: Modifiers },
    TextInput(TextEvent),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextEvent {
    Preedit(String),
    PreeditRange {
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
    },
    Commit(String),
    DeleteSurrounding {
        before_bytes: usize,
        after_bytes: usize,
    },
    Selection {
        start: usize,
        end: usize,
    },
    Caret(usize),
    Copy,
    Cut,
    Paste(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub target: u64,
    pub name: String,
}

pub fn hit_test(rects: &[(u64, Rect)], point: Point) -> Option<u64> {
    rects
        .iter()
        .rev()
        .find_map(|(id, rect)| rect.contains(point).then_some(*id))
}
