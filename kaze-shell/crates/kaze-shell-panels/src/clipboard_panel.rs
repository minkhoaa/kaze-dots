use kaze_ui::{
    geometry::{Point, Rect},
    input::{InputEvent, TextEvent},
    paint::{DrawCommand, DrawList},
    palette::Palette,
    style::ThemeStyle,
    UiRoot,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardAction {
    Select(usize),
    Pin(usize),
    Delete(usize),
    Clear,
    Close,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub text: String,
    pub pinned: bool,
}
#[derive(Clone, Debug, Default)]
pub struct ClipboardPanel {
    pub entries: Vec<ClipboardEntry>,
    pub selected: usize,
}
impl ClipboardPanel {
    pub fn navigate(&mut self, key: &str) -> Option<ClipboardAction> {
        let indices = self.filtered_indices();
        match key {
            "ArrowDown" | "Down" if !indices.is_empty() => {
                self.selected = (self.selected + 1).min(indices.len() - 1);
                Some(ClipboardAction::Select(indices[self.selected]))
            }
            "ArrowUp" | "Up" => {
                self.selected = self.selected.saturating_sub(1);
                indices
                    .get(self.selected)
                    .copied()
                    .map(ClipboardAction::Select)
            }
            "Enter" if !indices.is_empty() => indices
                .get(self.selected)
                .copied()
                .map(ClipboardAction::Select),
            _ => None,
        }
    }
    pub fn pin_selected(&mut self) -> Option<ClipboardAction> {
        let index = *self.filtered_indices().get(self.selected)?;
        let entry = self.entries.get_mut(index)?;
        entry.pinned = !entry.pinned;
        Some(ClipboardAction::Pin(index))
    }
    pub fn clear(&mut self) -> ClipboardAction {
        self.entries.retain(|entry| entry.pinned);
        self.selected = self
            .selected
            .min(self.filtered_indices().len().saturating_sub(1));
        ClipboardAction::Clear
    }
    pub fn filtered_indices(&self) -> Vec<usize> {
        (0..self.entries.len()).collect()
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (query.is_empty() || entry.text.to_lowercase().contains(&query)).then_some(index)
            })
            .collect()
    }
    pub fn paint_styled(&mut self, style: &ThemeStyle, width: f32) -> DrawList {
        let mut draw = DrawList::default();
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width,
                height: 40.0,
            },
            color: style.surface_variant,
            radius: style.radius,
        });
        draw.push(DrawCommand::Text {
            origin: Point { x: 10.0, y: 12.0 },
            text: "Search clipboard".into(),
            color: style.muted,
            size: 13.0,
        });
        draw.push_hit(
            "search",
            Rect {
                x: 0.0,
                y: 0.0,
                width: width - 96.0,
                height: 40.0,
            },
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: width - 82.0,
                y: 12.0,
            },
            text: "Clear all".into(),
            color: style.danger,
            size: 13.0,
        });
        draw.push_hit(
            "clear",
            Rect {
                x: width - 96.0,
                y: 0.0,
                width: 96.0,
                height: 40.0,
            },
        );
        for (row, index) in self.filtered_indices().iter().enumerate() {
            let y = 48.0 + row as f32 * 48.0;
            let rect = Rect {
                x: 0.0,
                y,
                width,
                height: 44.0,
            };
            if row == self.selected {
                draw.push(DrawCommand::FillRect {
                    rect,
                    color: style.surface_variant,
                    radius: style.radius,
                });
            }
            if let Some(entry) = self.entries.get(*index) {
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: 8.0,
                        y: y + 12.0,
                    },
                    text: entry.text.clone(),
                    color: style.text,
                    size: 13.0,
                });
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: width - 96.0,
                        y: y + 12.0,
                    },
                    text: if entry.pinned { "Unpin" } else { "Pin" }.into(),
                    color: style.primary,
                    size: 12.0,
                });
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: width - 48.0,
                        y: y + 12.0,
                    },
                    text: "Delete".into(),
                    color: style.danger,
                    size: 12.0,
                });
                draw.push_hit(format!("entry:{index}"), rect);
            }
        }
        draw
    }
    pub fn handle_input(&mut self, event: InputEvent) -> Option<ClipboardAction> {
        match event {
            InputEvent::TextInput(TextEvent::Commit(_)) => None,
            InputEvent::KeyPress { key, .. } => match key.as_str() {
                "BackSpace" | "Backspace" => None,
                "ArrowDown" | "Down" => {
                    let indices = self.filtered_indices();
                    if !indices.is_empty() {
                        self.selected = (self.selected + 1).min(indices.len() - 1);
                    }
                    None
                }
                "ArrowUp" | "Up" => {
                    self.selected = self.selected.saturating_sub(1);
                    None
                }
                "Enter" | "Return" | "KP_Enter" => self.navigate("Enter"),
                "Delete" => {
                    let index = *self.filtered_indices().get(self.selected)?;
                    self.entries.remove(index);
                    self.selected = self
                        .selected
                        .min(self.filtered_indices().len().saturating_sub(1));
                    Some(ClipboardAction::Delete(index))
                }
                "p" | "P" => self.pin_selected(),
                "Escape" => Some(ClipboardAction::Close),
                _ => None,
            },
            InputEvent::Move(point) => {
                if let Some(index) = self.hit_entry(point) {
                    self.selected = self
                        .filtered_indices()
                        .iter()
                        .position(|candidate| *candidate == index)
                        .unwrap_or(self.selected);
                }
                None
            }
            InputEvent::Leave => None,
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                if position.y < 40.0 && position.x >= 300.0 {
                    return Some(self.clear());
                }
                let index = self.hit_entry(position)?;
                let row_y = (position.y - 48.0) % 48.0;
                self.selected = self
                    .filtered_indices()
                    .iter()
                    .position(|candidate| *candidate == index)
                    .unwrap_or(0);
                if position.x >= 0.0 && row_y >= 0.0 {
                    if position.x >= 370.0 {
                        self.entries.remove(index);
                        return Some(ClipboardAction::Delete(index));
                    }
                    if position.x >= 300.0 {
                        if let Some(entry) = self.entries.get_mut(index) {
                            entry.pinned = !entry.pinned;
                        }
                        return Some(ClipboardAction::Pin(index));
                    }
                }
                Some(ClipboardAction::Select(index))
            }
            _ => None,
        }
    }
    fn hit_entry(&self, point: Point) -> Option<usize> {
        if point.y < 48.0 {
            return None;
        }
        let row = ((point.y - 48.0) / 48.0).floor() as usize;
        self.filtered_indices().get(row).copied()
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let mut draw = kaze_ui::DrawList::default();
        let palette = Palette::from_theme_style(style);
        draw.push(DrawCommand::Shadow {
            rect: bounds,
            color: Palette::with_alpha(palette.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        draw.push_pill(
            bounds,
            20.0,
            Palette::with_alpha(palette.surface, 0.94),
            Some(palette.outline_variant),
        );
        for (index, entry) in self.entries.iter().enumerate() {
            let y = bounds.y + index as f32 * 32.0;
            if index == self.selected {
                draw.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: bounds.x,
                        y,
                        width: bounds.width,
                        height: 28.0,
                    },
                    color: Palette::with_alpha(palette.primary, 0.16),
                    radius: 10.0,
                });
            }
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: bounds.x + 8.0,
                    y: y + (28.0_f32 - 13.0 * 1.25).max(0.0) * 0.5,
                },
                text: entry.text.clone(),
                color: style.text,
                size: 13.0,
            });
        }
        (UiRoot::new(), draw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_theme::color::RgbaColor;

    fn style() -> ThemeStyle {
        let color = RgbaColor::rgb_hex(0x202020);
        ThemeStyle {
            surface: color,
            surface_variant: color,
            primary: color,
            on_primary: color,
            text: color,
            muted: color,
            outline: color,
            danger: color,
            radius: 4.0,
            spacing: 4.0,
            elevation: 0.0,
            typography_scale: 1.0,
            resolved_palette: None,
        }
    }

    fn panel() -> ClipboardPanel {
        ClipboardPanel {
            entries: vec![
                ClipboardEntry {
                    text: "alpha".into(),
                    pinned: false,
                },
                ClipboardEntry {
                    text: "beta".into(),
                    pinned: false,
                },
            ],
            ..ClipboardPanel::default()
        }
    }

    #[test]
    fn search_navigation_and_pinning_work() {
        let mut panel = panel();
        assert_eq!(panel.search("beta"), vec![1]);
        assert_eq!(panel.search("beta"), vec![1]);
        assert_eq!(
            panel.navigate("ArrowDown"),
            Some(ClipboardAction::Select(1))
        );
        assert_eq!(panel.pin_selected(), Some(ClipboardAction::Pin(1)));
        assert!(panel.entries[1].pinned);
        assert!(!panel.paint_styled(&style(), 400.0).commands.is_empty());
    }

    #[test]
    fn pointer_delete_and_clear_work() {
        let mut panel = panel();
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 380.0, y: 55.0 },
                button: 1
            }),
            Some(ClipboardAction::Delete(0))
        );
        assert_eq!(panel.entries.len(), 1);
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 380.0, y: 10.0 },
                button: 1
            }),
            Some(ClipboardAction::Clear)
        );
        assert!(panel.entries.is_empty());
    }
}
