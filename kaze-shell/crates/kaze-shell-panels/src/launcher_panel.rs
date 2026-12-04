use kaze_launcher::{
    fuzzy_match::score,
    launcher_provider::{Activation, LauncherResult},
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    widget::{Widget, WidgetKind},
    UiRoot,
};

const MAX_VISIBLE_ROWS: usize = 8;
const ROW_HEIGHT: f32 = 48.0;
const LIST_TOP: f32 = 64.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherAction {
    Activate(String),
    Close,
}

#[derive(Clone, Debug, Default)]
pub struct LauncherPanel {
    query: String,
    results: Vec<LauncherResult>,
    source_results: Vec<LauncherResult>,
    extra_results: Vec<LauncherResult>,
    selected: usize,
    category: Option<String>,
    hovered: Option<usize>,
    pub prompt_title: Option<String>,
    pub scroll_offset: usize,
}

impl LauncherPanel {
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn results(&self) -> &[LauncherResult] {
        &self.results
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn max_visible_rows(&self) -> usize {
        MAX_VISIBLE_ROWS
    }
    pub fn mode_indicator(&self) -> &'static str {
        match self.query.chars().next() {
            Some('>') => "Command",
            Some('=') => "Calc",
            Some(':') => "Emoji",
            Some('@') => "Window",
            Some('#') => "Wallpaper",
            _ => "Apps",
        }
    }
    pub fn set_category(&mut self, category: Option<String>) {
        self.category = category;
        self.filter();
    }
    pub fn category(&self) -> Option<&str> {
        self.category.as_deref()
    }
    pub fn set_results(&mut self, items: Vec<LauncherResult>) {
        self.source_results = items;
        self.filter();
    }
    pub fn set_extra_results(&mut self, extras: Vec<LauncherResult>) {
        self.extra_results = extras;
        self.filter();
    }
    pub fn search(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.filter();
    }
    fn sync_viewport(&mut self) {
        let max_offset = self.results.len().saturating_sub(MAX_VISIBLE_ROWS);
        self.scroll_offset = self.scroll_offset.min(max_offset);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset.saturating_add(MAX_VISIBLE_ROWS) {
            self.scroll_offset = self.selected + 1 - MAX_VISIBLE_ROWS;
        }
        self.scroll_offset = self.scroll_offset.min(max_offset);
    }
    fn filter(&mut self) {
        self.results = self
            .extra_results
            .iter()
            .chain(self.source_results.iter())
            .filter(|item| {
                self.category
                    .as_deref()
                    .is_none_or(|category| category == item.category)
                    && (score(&self.query, &format!("{} {}", item.title, item.subtitle))
                        .is_finite()
                        || self.query.is_empty())
            })
            .cloned()
            .collect();
        self.selected = self.selected.min(self.results.len().saturating_sub(1));
        self.sync_viewport();
    }
    fn move_selection(&mut self, selected: usize) {
        if !self.results.is_empty() {
            self.selected = selected.min(self.results.len() - 1);
            self.sync_viewport();
        }
    }
    fn scroll_by(&mut self, amount: isize) {
        let max_offset = self.results.len().saturating_sub(MAX_VISIBLE_ROWS);
        self.scroll_offset = if amount < 0 {
            self.scroll_offset.saturating_sub(amount.unsigned_abs())
        } else {
            self.scroll_offset
                .saturating_add(amount as usize)
                .min(max_offset)
        };
        if self.selected < self.scroll_offset {
            self.selected = self.scroll_offset;
        } else if self.selected >= self.scroll_offset.saturating_add(MAX_VISIBLE_ROWS) {
            self.selected = self.scroll_offset + MAX_VISIBLE_ROWS - 1;
        }
        self.selected = self.selected.min(self.results.len().saturating_sub(1));
    }
    pub fn handle_input(&mut self, event: &InputEvent) -> Option<LauncherAction> {
        match event {
            InputEvent::TextInput(
                kaze_ui::input::TextEvent::Commit(text) | kaze_ui::input::TextEvent::Paste(text),
            ) => {
                self.query.push_str(text);
                self.filter();
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "ArrowDown" | "Down" => {
                    self.move_selection(self.selected.saturating_add(1));
                    None
                }
                "ArrowUp" | "Up" => {
                    self.move_selection(self.selected.saturating_sub(1));
                    None
                }
                "PageDown" | "Next" => {
                    self.move_selection(self.selected.saturating_add(MAX_VISIBLE_ROWS));
                    None
                }
                "PageUp" | "Prior" => {
                    self.move_selection(self.selected.saturating_sub(MAX_VISIBLE_ROWS));
                    None
                }
                "Home" => {
                    self.move_selection(0);
                    None
                }
                "End" => {
                    self.move_selection(self.results.len().saturating_sub(1));
                    None
                }
                "Tab" if modifiers.shift => {
                    self.move_selection(self.selected.saturating_sub(1));
                    None
                }
                "Tab" => {
                    self.move_selection(self.selected.saturating_add(1));
                    None
                }
                "ISO_Left_Tab" => {
                    self.move_selection(self.selected.saturating_sub(1));
                    None
                }
                "Backspace" | "BackSpace" => {
                    self.query.pop();
                    self.filter();
                    None
                }
                "Enter" | "Return" | "KP_Enter" => self
                    .results
                    .get(self.selected)
                    .map(|item| LauncherAction::Activate(item.id.clone())),
                "Escape" => Some(LauncherAction::Close),
                _ => None,
            },
            InputEvent::Scroll { dy, .. } => {
                self.scroll_by(if *dy > 0.0 {
                    dy.ceil() as isize
                } else {
                    -((-dy).ceil() as isize)
                });
                None
            }
            _ => None,
        }
    }
    pub fn activate(
        &self,
        result: &LauncherResult,
        activation: Option<Activation>,
    ) -> Option<LauncherAction> {
        activation.map(|_| LauncherAction::Activate(result.id.clone()))
    }
    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> Option<LauncherAction> {
        let list_y = bounds.y + LIST_TOP;
        match event {
            InputEvent::Move(p) => {
                self.hovered = if p.y >= list_y {
                    Some(self.scroll_offset + ((p.y - list_y) / ROW_HEIGHT) as usize).filter(|i| {
                        *i < self.results.len() && *i < self.scroll_offset + MAX_VISIBLE_ROWS
                    })
                } else {
                    None
                };
                None
            }
            InputEvent::Scroll { .. } => None,
            InputEvent::Press { position, button }
                if (button == 1 || button == 0x110) && position.y >= list_y =>
            {
                let index = self.scroll_offset + ((position.y - list_y) / ROW_HEIGHT) as usize;
                if index < self.results.len() && index < self.scroll_offset + MAX_VISIBLE_ROWS {
                    self.selected = index;
                    self.results
                        .get(index)
                        .map(|item| LauncherAction::Activate(item.id.clone()))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let palette = Palette::from_theme_style(style);
        let mut draw = kaze_ui::DrawList::default();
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
        let search = Rect {
            x: bounds.x + 12.0,
            y: bounds.y + 12.0,
            width: (bounds.width - 24.0).max(0.0),
            height: 44.0,
        };
        draw.push_pill(
            search,
            12.0,
            Palette::with_alpha(palette.surface_container_low, 0.95),
            Some(palette.outline_variant),
        );
        draw.push(DrawCommand::Icon {
            rect: Rect {
                x: search.x + 12.0,
                y: search.y + 12.0,
                width: 20.0,
                height: 20.0,
            },
            name: "search".into(),
            color: palette.on_surface_variant,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: search.x + 42.0,
                y: search.y + (search.height - 14.0 * 1.25).max(0.0) * 0.5,
            },
            text: if self.query.is_empty() {
                self.prompt_title
                    .clone()
                    .unwrap_or_else(|| "Search applications...".into())
            } else {
                self.query.clone()
            },
            color: if self.query.is_empty() {
                palette.on_surface_variant
            } else {
                palette.on_surface
            },
            size: 14.0,
        });
        let mode = self.mode_indicator();
        let mode_width = mode.chars().count() as f32 * 7.0 + 16.0;
        let mode_rect = Rect {
            x: search.x + search.width - mode_width - 8.0,
            y: search.y + 9.0,
            width: mode_width,
            height: 26.0,
        };
        draw.push_pill(
            mode_rect,
            13.0,
            palette.surface_container,
            Some(palette.outline_variant),
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: mode_rect.x + 8.0,
                y: mode_rect.y + (mode_rect.height - 11.0 * 1.25).max(0.0) * 0.5,
            },
            text: mode.into(),
            color: palette.on_secondary_container,
            size: 11.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: search.x + 42.0 + self.query.chars().count() as f32 * 8.0,
                y: search.y + 10.0,
                width: 1.0,
                height: 22.0,
            },
            color: palette.primary,
            radius: 0.0,
        });
        for (row, index) in (self.scroll_offset
            ..self
                .results
                .len()
                .min(self.scroll_offset + MAX_VISIBLE_ROWS))
            .enumerate()
        {
            let result = &self.results[index];
            let rect = Rect {
                x: bounds.x + 12.0,
                y: bounds.y + LIST_TOP + row as f32 * ROW_HEIGHT,
                width: (bounds.width - 24.0).max(0.0),
                height: 44.0,
            };
            draw.push_hit(format!("result:{index}"), rect);
            if index == self.selected {
                draw.push_pill(
                    rect,
                    10.0,
                    Palette::with_alpha(palette.primary, 0.16),
                    Some(palette.primary),
                );
                draw.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: rect.x,
                        y: rect.y + 6.0,
                        width: 3.0,
                        height: rect.height - 12.0,
                    },
                    color: palette.primary,
                    radius: 1.5,
                });
            } else if self.hovered == Some(index) {
                draw.push_pill(rect, 10.0, palette.hover, None);
            }
            let icon = Rect {
                x: rect.x + 7.0,
                y: rect.y + 7.0,
                width: 30.0,
                height: 30.0,
            };
            if result.icon_path.is_file() {
                draw.push(DrawCommand::Image {
                    rect: icon,
                    source: result.icon_path.to_string_lossy().into_owned(),
                });
            } else {
                draw.push(DrawCommand::Icon {
                    rect: icon,
                    name: match result.category.as_str() {
                        "math" => "calculator",
                        "emoji" => "mood-smile",
                        _ => "app-window",
                    }
                    .into(),
                    color: palette.primary,
                });
            }
            let color = if index == self.selected {
                palette.primary
            } else {
                palette.on_surface
            };
            let title_y = if result.subtitle.is_empty() {
                rect.y + (rect.height - 14.0 * 1.25).max(0.0) * 0.5
            } else {
                rect.y + 5.0
            };
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + 46.0,
                    y: title_y,
                },
                text: result.title.clone(),
                color,
                size: 14.0,
            });
            if !result.subtitle.is_empty() {
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: rect.x + 46.0,
                        y: rect.y + 25.0,
                    },
                    text: result.subtitle.clone(),
                    color: palette.on_surface_variant,
                    size: 11.0,
                });
            }
        }
        if draw.commands.is_empty() {
            draw.push(DrawCommand::FillRect {
                rect: bounds,
                color: RgbaColor::default(),
                radius: 14.0,
            });
        }
        let mut root = UiRoot::new();
        let mut input = Widget::new(WidgetKind::TextInput(self.query.clone()));
        input.rect = search;
        root.insert(input);
        (root, draw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_ui::input::Modifiers;

    fn results(count: usize) -> Vec<LauncherResult> {
        (0..count)
            .map(|index| LauncherResult {
                id: format!("item-{index}"),
                title: format!("Item {index}"),
                ..LauncherResult::default()
            })
            .collect()
    }

    fn key(key: &str) -> InputEvent {
        InputEvent::KeyPress {
            key: key.into(),
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn mode_badge_and_prompt_title_are_rendered() {
        let mut panel = LauncherPanel {
            prompt_title: Some("Run a command".into()),
            ..LauncherPanel::default()
        };
        assert_eq!(panel.mode_indicator(), "Apps");
        panel.search("> echo");
        assert_eq!(panel.mode_indicator(), "Command");
        let (_, draw) = panel.render(&ThemeStyle::dark_default(), Rect::default());
        assert!(draw
            .commands
            .iter()
            .any(|command| matches!(command, DrawCommand::Text { text, .. } if text == "Command")));
        panel.search("");
        let (_, draw) = panel.render(&ThemeStyle::dark_default(), Rect::default());
        assert!(draw.commands.iter().any(
            |command| matches!(command, DrawCommand::Text { text, .. } if text == "Run a command")
        ));
    }

    #[test]
    fn page_and_scroll_track_the_visible_selection() {
        let mut panel = LauncherPanel::default();
        panel.set_results(results(30));
        let _ = panel.handle_input(&key("PageDown"));
        assert_eq!(panel.selected(), 8);
        assert_eq!(panel.scroll_offset, 1);
        let _ = panel.handle_input(&InputEvent::Scroll {
            position: Point::default(),
            dx: 0.0,
            dy: 3.0,
        });
        assert_eq!(panel.scroll_offset, 4);
        assert!(panel.selected() >= panel.scroll_offset);
        assert!(panel.selected() < panel.scroll_offset + panel.max_visible_rows());
    }
}
