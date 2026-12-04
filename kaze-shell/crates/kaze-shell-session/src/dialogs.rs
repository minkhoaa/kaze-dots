use kaze_ui::input::InputEvent;
use kaze_ui::paint::{DrawCommand, DrawList};
use kaze_ui::{Palette, Point, Rect, ThemeStyle};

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
        if count > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(count as isize) as usize;
        }
    }
    pub fn accept(&mut self) -> Option<String> {
        let value = self
            .filtered()
            .get(self.selected)
            .map(|item| item.value.clone());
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
}

impl Default for ConfirmDialog {
    fn default() -> Self {
        Self {
            title: String::new(),
            message: String::new(),
            open: false,
            selected: ConfirmAction::Confirm,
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
        }
    }
    pub fn paint_styled(&self, style: &ThemeStyle, width: u32, height: u32) -> DrawList {
        let mut draw = DrawList::new();
        if !self.open {
            return draw;
        }
        let panel_width = (width as f32 - 48.0).clamp(280.0, 520.0).min(width as f32);
        let panel_height = 220.0_f32.min(height as f32);
        let panel = Rect {
            x: (width as f32 - panel_width) / 2.0,
            y: (height as f32 - panel_height) / 2.0,
            width: panel_width,
            height: panel_height,
        };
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
        draw.push(DrawCommand::Text {
            origin: Point {
                x: panel.x + 24.0,
                y: panel.y + 82.0,
            },
            text: self.message.clone(),
            color: style.muted,
            size: 14.0,
        });
        let button_y = panel.y + panel.height - 56.0;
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
        draw.push(DrawCommand::FillRect {
            rect: cancel,
            color: style.surface_variant,
            radius: style.radius,
        });
        draw.push(DrawCommand::FillRect {
            rect: confirm,
            color: style.primary,
            radius: style.radius,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: cancel.x + 18.0,
                y: cancel.y + (cancel.height - 16.0) * 0.5 + 12.0,
            },
            text: "Cancel".to_owned(),
            color: style.text,
            size: 14.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: confirm.x + 19.0,
                y: confirm.y + (confirm.height - 16.0) * 0.5 + 12.0,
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
                match draw.hit_test(position.x, position.y) {
                    Some("confirm") => self.finish(ConfirmAction::Confirm),
                    Some("cancel") => self.finish(ConfirmAction::Cancel),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    fn finish(&mut self, action: ConfirmAction) -> Option<ConfirmAction> {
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
            Some(ConfirmAction::Cancel)
        );
    }
}
