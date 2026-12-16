use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::paint::{DrawCommand, DrawList};
use kaze_ui::{Palette, Point, Rect, ThemeStyle};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextFieldBuffer {
    pub text: String,
    pub caret: usize,
    pub blink_since_ms: u64,
}

impl TextFieldBuffer {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let caret = text.len();
        Self {
            text,
            caret,
            blink_since_ms: 0,
        }
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.caret = self.caret.min(self.text.len());
        self.clamp_caret();
    }

    pub fn clamp_caret(&mut self) {
        self.caret = self.caret.min(self.text.len());
        while self.caret > 0 && !self.text.is_char_boundary(self.caret) {
            self.caret -= 1;
        }
    }

    pub fn insert_str(&mut self, inserted: &str, now_ms: u64) -> bool {
        let clean: String = inserted
            .chars()
            .filter(|ch| !ch.is_ascii_control())
            .collect();
        if clean.is_empty() {
            return false;
        }
        self.clamp_caret();
        self.text.insert_str(self.caret, &clean);
        self.caret += clean.len();
        self.blink_since_ms = now_ms;
        true
    }

    pub fn move_left(&mut self, now_ms: u64) {
        self.clamp_caret();
        if self.caret > 0 {
            let prev = self.text[..self.caret]
                .char_indices()
                .last()
                .map_or(0, |(idx, _)| idx);
            self.caret = prev;
        }
        self.blink_since_ms = now_ms;
    }

    pub fn move_right(&mut self, now_ms: u64) {
        self.clamp_caret();
        if self.caret < self.text.len() {
            if let Some(ch) = self.text[self.caret..].chars().next() {
                self.caret += ch.len_utf8();
            }
        }
        self.blink_since_ms = now_ms;
    }

    pub fn move_home(&mut self, now_ms: u64) {
        self.caret = 0;
        self.blink_since_ms = now_ms;
    }

    pub fn move_end(&mut self, now_ms: u64) {
        self.caret = self.text.len();
        self.blink_since_ms = now_ms;
    }

    pub fn backspace(&mut self, now_ms: u64) -> bool {
        self.clamp_caret();
        if self.caret == 0 {
            return false;
        }
        let prev = self.text[..self.caret]
            .char_indices()
            .last()
            .map_or(0, |(idx, _)| idx);
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
        self.blink_since_ms = now_ms;
        true
    }

    pub fn delete_forward(&mut self, now_ms: u64) -> bool {
        self.clamp_caret();
        if self.caret >= self.text.len() {
            return false;
        }
        let Some(ch) = self.text[self.caret..].chars().next() else {
            return false;
        };
        let next = self.caret + ch.len_utf8();
        self.text.replace_range(self.caret..next, "");
        self.blink_since_ms = now_ms;
        true
    }

    pub fn clear_to_caret(&mut self, now_ms: u64) -> bool {
        self.clamp_caret();
        if self.caret == 0 {
            return false;
        }
        self.text.replace_range(0..self.caret, "");
        self.caret = 0;
        self.blink_since_ms = now_ms;
        true
    }

    pub fn delete_prev_word(&mut self, now_ms: u64) -> bool {
        self.clamp_caret();
        if self.caret == 0 {
            return false;
        }
        let prefix = &self.text[..self.caret];
        let mut cut = 0;
        let mut iter = prefix.char_indices().rev().peekable();
        while iter.peek().is_some_and(|&(_, ch)| ch.is_whitespace()) {
            iter.next();
        }
        while let Some(&(idx, ch)) = iter.peek() {
            if ch.is_whitespace() {
                cut = idx + ch.len_utf8();
                break;
            }
            cut = idx;
            iter.next();
        }
        self.text.replace_range(cut..self.caret, "");
        self.caret = cut;
        self.blink_since_ms = now_ms;
        true
    }

    pub fn handle_input(&mut self, event: &InputEvent, now_ms: u64) -> (bool, bool) {
        match event {
            InputEvent::TextInput(TextEvent::DeleteSurrounding {
                before_bytes,
                after_bytes,
            }) => {
                self.clamp_caret();
                let mut start = self.caret.saturating_sub(*before_bytes);
                while start > 0 && !self.text.is_char_boundary(start) {
                    start -= 1;
                }
                let mut end = self.caret.saturating_add(*after_bytes).min(self.text.len());
                while end < self.text.len() && !self.text.is_char_boundary(end) {
                    end += 1;
                }
                if start < end {
                    self.text.replace_range(start..end, "");
                    self.caret = start;
                    self.blink_since_ms = now_ms;
                    (true, true)
                } else {
                    (false, false)
                }
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                let changed = self.insert_str(text, now_ms);
                (changed, changed)
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "a" | "A" if modifiers.control => {
                    self.move_home(now_ms);
                    (true, false)
                }
                "e" | "E" if modifiers.control => {
                    self.move_end(now_ms);
                    (true, false)
                }
                "u" | "U" if modifiers.control => {
                    let changed = self.clear_to_caret(now_ms);
                    (true, changed)
                }
                "w" | "W" if modifiers.control => {
                    let changed = self.delete_prev_word(now_ms);
                    (true, changed)
                }
                "b" | "B" if modifiers.control => {
                    self.move_left(now_ms);
                    (true, false)
                }
                "f" | "F" if modifiers.control => {
                    self.move_right(now_ms);
                    (true, false)
                }
                "Left" | "ArrowLeft" => {
                    self.move_left(now_ms);
                    (true, false)
                }
                "Right" | "ArrowRight" => {
                    self.move_right(now_ms);
                    (true, false)
                }
                "Home" => {
                    self.move_home(now_ms);
                    (true, false)
                }
                "End" => {
                    self.move_end(now_ms);
                    (true, false)
                }
                "Backspace" | "BackSpace" => {
                    let changed = self.backspace(now_ms);
                    (true, changed)
                }
                "Delete" => {
                    let changed = self.delete_forward(now_ms);
                    (true, changed)
                }
                _ => (false, false),
            },
            _ => (false, false),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPicker {
    pub color: String,
    pub open: bool,
}

impl ColorPicker {
    pub fn new(color: impl Into<String>) -> Self {
        Self {
            color: color.into(),
            open: true,
        }
    }
    pub fn choose(&mut self, color: impl Into<String>) -> String {
        self.color = color.into();
        self.open = false;
        self.color.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchItem {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct SearchPicker {
    pub query: String,
    pub items: Vec<SearchItem>,
    selected: usize,
    pub open: bool,
}

impl SearchPicker {
    pub fn filtered(&self) -> Vec<&SearchItem> {
        self.items
            .iter()
            .filter(|item| {
                item.label
                    .to_lowercase()
                    .contains(&self.query.to_lowercase())
            })
            .collect()
    }
    pub fn move_selection(&mut self, delta: isize) {
        let count = self.filtered().len();
        if count == 0 {
            self.selected = 0;
        } else {
            let cur = self.selected.min(count - 1) as i128;
            self.selected = (cur + delta as i128).rem_euclid(count as i128) as usize;
        }
    }
    pub fn accept(&mut self) -> Option<String> {
        let (idx, value) = {
            let filtered = self.filtered();
            let idx = self.selected.min(filtered.len().saturating_sub(1));
            let value = filtered.get(idx).map(|item| item.value.clone());
            (idx, value)
        };
        self.selected = idx;
        self.open = false;
        value
    }
}

#[derive(Clone, Debug, Default)]
pub struct FileDialog {
    pub directory: String,
    pub entries: Vec<String>,
    pub selected: Option<String>,
    pub open: bool,
}

impl FileDialog {
    pub fn select(&mut self, entry: &str) -> bool {
        if self.entries.iter().any(|item| item == entry) {
            self.selected = Some(entry.to_owned());
            true
        } else {
            false
        }
    }
    pub fn accept(&mut self) -> Option<String> {
        self.open = false;
        self.selected.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    Confirm,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmDialog {
    pub title: String,
    pub message: String,
    pub open: bool,
    pub selected: ConfirmAction,
    pressed_hit: Option<String>,
}

impl Default for ConfirmDialog {
    fn default() -> Self {
        Self {
            title: String::new(),
            message: String::new(),
            open: false,
            selected: ConfirmAction::Confirm,
            pressed_hit: None,
        }
    }
}

impl ConfirmDialog {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            open: true,
            selected: ConfirmAction::Confirm,
            pressed_hit: None,
        }
    }
    fn panel_bounds(width: u32, height: u32) -> Rect {
        let panel_width = (width as f32 - 48.0).clamp(280.0, 520.0).min(width as f32);
        let panel_height = 220.0_f32.min(height as f32);
        Rect {
            x: (width as f32 - panel_width) / 2.0,
            y: (height as f32 - panel_height) / 2.0,
            width: panel_width,
            height: panel_height,
        }
    }

    const BUTTON_ROW_FROM_BOTTOM: f32 = 56.0;

    pub fn message_bounds(width: u32, height: u32) -> Rect {
        let panel = Self::panel_bounds(width, height);
        Rect {
            x: panel.x + 24.0,
            y: panel.y + 82.0,
            width: (panel.width - 48.0).max(0.0),
            height: (panel.height - Self::BUTTON_ROW_FROM_BOTTOM - 82.0 - 12.0).max(0.0),
        }
    }

    pub fn paint_styled(&self, style: &ThemeStyle, width: u32, height: u32) -> DrawList {
        let mut draw = DrawList::new();
        if !self.open {
            return draw;
        }
        let panel = Self::panel_bounds(width, height);
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
            },
            color: Palette::with_alpha(Palette::from_theme_style(style).scrim, 0.62),
            radius: 0.0,
        });
        draw.push(DrawCommand::Shadow {
            rect: panel,
            color: Palette::with_alpha(Palette::from_theme_style(style).shadow, 0.32),
            blur: 32.0,
            offset_x: 0.0,
            offset_y: 8.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: panel,
            color: Palette::with_alpha(style.surface, 0.94),
            radius: 20.0,
        });
        draw.push(DrawCommand::StrokeRect {
            rect: panel,
            color: style.outline,
            width: 1.0,
            radius: 20.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: panel.x + 24.0,
                y: panel.y + 38.0,
            },
            text: self.title.clone(),
            color: style.text,
            size: 20.0,
        });
        let message = Self::message_bounds(width, height);
        draw.push(DrawCommand::Text {
            origin: Point {
                x: message.x,
                y: message.y,
            },
            text: self.message.clone(),
            color: style.muted,
            size: 14.0,
        });
        let button_y = panel.y + panel.height - Self::BUTTON_ROW_FROM_BOTTOM;
        let cancel = Rect {
            x: panel.x + panel.width - 208.0,
            y: button_y,
            width: 88.0,
            height: 40.0,
        };
        let confirm = Rect {
            x: panel.x + panel.width - 104.0,
            y: button_y,
            width: 88.0,
            height: 40.0,
        };
        let cancel_focused = self.selected == ConfirmAction::Cancel;
        let confirm_focused = self.selected == ConfirmAction::Confirm;
        draw.push(DrawCommand::FillRect {
            rect: cancel,
            color: style.surface_variant,
            radius: style.radius,
        });
        if cancel_focused {
            draw.push(DrawCommand::StrokeRect {
                rect: cancel,
                color: style.primary,
                width: 2.0,
                radius: style.radius,
            });
        }
        draw.push(DrawCommand::FillRect {
            rect: confirm,
            color: style.primary,
            radius: style.radius,
        });
        if confirm_focused {
            draw.push(DrawCommand::StrokeRect {
                rect: confirm,
                color: style.text,
                width: 2.0,
                radius: style.radius,
            });
        }
        draw.push(DrawCommand::Text {
            origin: Point {
                x: cancel.x + 18.0,
                y: cancel.y + (cancel.height - 16.0) * 0.5,
            },
            text: "Cancel".to_owned(),
            color: style.text,
            size: 14.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: confirm.x + 19.0,
                y: confirm.y + (confirm.height - 16.0) * 0.5,
            },
            text: "Confirm".to_owned(),
            color: style.on_primary,
            size: 14.0,
        });
        draw.push_hit("cancel", cancel);
        draw.push_hit("confirm", confirm);
        draw
    }
    pub fn handle_input(
        &mut self,
        event: &InputEvent,
        width: u32,
        height: u32,
    ) -> Option<ConfirmAction> {
        if !self.open {
            return None;
        }
        match event {
            InputEvent::KeyPress { key, .. } => match key.as_str() {
                "Enter" | "Return" | "KP_Enter" => {
                    let chosen = self.selected.clone();
                    self.finish(chosen)
                }
                "Escape" => self.finish(ConfirmAction::Cancel),
                "Tab" => {
                    self.selected = if self.selected == ConfirmAction::Confirm {
                        ConfirmAction::Cancel
                    } else {
                        ConfirmAction::Confirm
                    };
                    None
                }
                _ => None,
            },
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let draw = self.paint_styled(&ThemeStyle::dark_default(), width, height);
                self.pressed_hit = draw.hit_test(position.x, position.y).map(str::to_owned);
                None
            }
            InputEvent::Release { position, button } if *button == 1 || *button == 0x110 => {
                let pressed = self.pressed_hit.take();
                let draw = self.paint_styled(&ThemeStyle::dark_default(), width, height);
                let hit = draw.hit_test(position.x, position.y);
                match (pressed.as_deref(), hit) {
                    (Some("confirm"), Some("confirm")) => self.finish(ConfirmAction::Confirm),
                    (Some("cancel"), Some("cancel")) => self.finish(ConfirmAction::Cancel),
                    _ => None,
                }
            }
            InputEvent::Leave => {
                self.pressed_hit = None;
                None
            }
            _ => None,
        }
    }
    fn finish(&mut self, action: ConfirmAction) -> Option<ConfirmAction> {
        self.pressed_hit = None;
        self.open = false;
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_theme::palette::UiPalette;
    use kaze_ui::input::Modifiers;

    #[test]
    fn confirm_button_labels_are_centered_in_their_hit_regions() {
        let dialog = ConfirmDialog::new("Confirm", "Proceed?");
        let style = ThemeStyle::dark_default();
        for (width, height) in [(460, 240), (300, 200)] {
            let draw = dialog.paint_styled(&style, width, height);
            assert_eq!(draw.hit_regions.len(), 2);
            for hit in &draw.hit_regions {
                let centered = draw.commands.iter().any(|command| {
                    matches!(command, DrawCommand::Text { origin, text, size, .. }
                        if text.eq_ignore_ascii_case(&hit.id)
                            && hit.rect.contains(*origin)
                            && (origin.y + size * 0.5 - hit.rect.y - hit.rect.height * 0.5).abs() < 2.0)
                });
                assert!(centered, "misaligned {}", hit.id);
            }
        }
    }

    #[test]
    fn modal_paints_and_confirms_or_cancels_from_keyboard_and_pointer() {
        let style = ThemeStyle::from(&UiPalette::default());
        let mut dialog = ConfirmDialog::new("Delete", "Remove this item?");
        let draw = dialog.paint_styled(&style, 800, 600);
        assert_eq!(draw.hit_regions.len(), 2);
        assert!(!draw.commands.is_empty());
        assert_eq!(
            dialog.handle_input(
                &InputEvent::KeyPress {
                    key: "Tab".into(),
                    modifiers: Modifiers::default()
                },
                800,
                600
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::KeyPress {
                    key: "Enter".into(),
                    modifiers: Modifiers::default()
                },
                800,
                600
            ),
            Some(ConfirmAction::Cancel)
        );
        let mut dialog = ConfirmDialog::new("Delete", "Remove this item?");
        assert_eq!(
            dialog.handle_input(
                &InputEvent::KeyPress {
                    key: "Escape".into(),
                    modifiers: Modifiers::default()
                },
                800,
                600
            ),
            Some(ConfirmAction::Cancel)
        );
        let mut dialog = ConfirmDialog::new("Delete", "Remove this item?");
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point { x: 600.0, y: 380.0 },
                    button: 0x110
                },
                800,
                600
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point { x: 20.0, y: 20.0 },
                    button: 0x110
                },
                800,
                600
            ),
            None
        );
        assert!(dialog.open);
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point { x: 600.0, y: 380.0 },
                    button: 0x110
                },
                800,
                600
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point { x: 600.0, y: 380.0 },
                    button: 0x110
                },
                800,
                600
            ),
            Some(ConfirmAction::Confirm)
        );
        let mut dialog = ConfirmDialog::new("Delete", "Remove this item?");
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point { x: 500.0, y: 380.0 },
                    button: 0x110
                },
                800,
                600
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point { x: 500.0, y: 380.0 },
                    button: 0x110
                },
                800,
                600
            ),
            Some(ConfirmAction::Cancel)
        );
    }

    #[test]
    fn search_picker_clamps_stale_selection_and_avoids_move_overflow() {
        let mut picker = SearchPicker {
            items: vec![
                SearchItem {
                    label: "Alpha".to_owned(),
                    value: "a".to_owned(),
                },
                SearchItem {
                    label: "Beta".to_owned(),
                    value: "b".to_owned(),
                },
                SearchItem {
                    label: "Gamma".to_owned(),
                    value: "g".to_owned(),
                },
            ],
            open: true,
            ..SearchPicker::default()
        };
        picker.move_selection(2);
        picker.move_selection(isize::MAX);
        picker.move_selection(isize::MIN);
        picker.selected = 2;
        picker.query = "Alpha".to_owned();
        assert_eq!(picker.accept(), Some("a".to_owned()));
        assert_eq!(picker.selected, 0);
        assert!(!picker.open);

        picker.query = "nomatch".to_owned();
        picker.selected = 5;
        picker.move_selection(1);
        assert_eq!(picker.selected, 0);
        assert_eq!(picker.accept(), None);
    }
}
