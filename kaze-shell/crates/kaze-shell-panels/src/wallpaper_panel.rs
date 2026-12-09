use kaze_ui::{
    geometry::{Point, Rect},
    input::{InputEvent, TextEvent},
    paint::{DrawCommand, DrawList},
    style::ThemeStyle,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WallpaperSortMode {
    #[default]
    NameAsc,
    NameDesc,
    DateAsc,
    DateDesc,
    Random,
}

impl WallpaperSortMode {
    pub fn next(self) -> Self {
        match self {
            Self::NameAsc => Self::NameDesc,
            Self::NameDesc => Self::DateAsc,
            Self::DateAsc => Self::DateDesc,
            Self::DateDesc => Self::Random,
            Self::Random => Self::NameAsc,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::NameAsc => 0,
            Self::NameDesc => 1,
            Self::DateAsc => 2,
            Self::DateDesc => 3,
            Self::Random => 4,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index % 5 {
            1 => Self::NameDesc,
            2 => Self::DateAsc,
            3 => Self::DateDesc,
            4 => Self::Random,
            _ => Self::NameAsc,
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::NameAsc => "sort-a-z",
            Self::NameDesc => "sort-z-a",
            Self::DateAsc => "sort-ascending-2",
            Self::DateDesc => "sort-descending-2",
            Self::Random => "arrows-shuffle",
        }
    }
}

pub fn parse_solid_color_hex(spec: &str) -> Option<(u8, u8, u8)> {
    let raw = spec.trim().strip_prefix("color:")?.trim();
    let hex = raw.strip_prefix('#').unwrap_or(raw);
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some((r * 17, g * 17, b * 17))
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WallpaperEntry {
    pub path: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WallpaperPanelAction {
    Select(String),
    Shuffle,
    CycleFillMode(String),
    Close,
}

#[derive(Clone, Debug)]
pub struct WallpaperPanel {
    pub items: Vec<WallpaperEntry>,
    pub query: String,
    pub preedit: String,
    pub selected: usize,
    pub scroll_offset: usize,
    pub fill_mode: String,
    pub hovered: Option<usize>,
    last_width: f32,
}

const FILL_MODES: [&str; 6] = ["crop", "fit", "stretch", "center", "repeat", "span"];

pub(crate) fn fill_mode_label(mode: &str) -> &str {
    match mode {
        "crop" | "fill" | "Fill" => "Crop",
        "fit" => "Fit",
        "stretch" => "Stretch",
        "center" => "Center",
        "repeat" | "tile" => "Repeat",
        "span" => "Span",
        other => other,
    }
}

impl Default for WallpaperPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl WallpaperPanel {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            query: String::new(),
            preedit: String::new(),
            selected: 0,
            scroll_offset: 0,
            fill_mode: FILL_MODES[0].into(),
            hovered: None,
            last_width: 400.0,
        }
    }

    pub fn set_items(&mut self, items: Vec<WallpaperEntry>) {
        self.items = items;
        self.selected = self
            .selected
            .min(self.filtered_indices().len().saturating_sub(1));
        self.scroll_offset = 0;
    }

    pub fn set_active(&mut self, path: &str) {
        for item in &mut self.items {
            item.active = item.path == path;
        }
    }

    pub fn sync_scroll_to_selection(&mut self) {
        const COLS: usize = 5;
        const VISIBLE_ROWS: usize = 4;
        let sel_row = self.selected / COLS;
        if sel_row < self.scroll_offset {
            self.scroll_offset = sel_row;
        } else if sel_row >= self.scroll_offset + VISIBLE_ROWS {
            self.scroll_offset = sel_row + 1 - VISIBLE_ROWS;
        }
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let query = self.query.to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (query.is_empty()
                    || item.name.to_lowercase().contains(&query)
                    || item.path.to_lowercase().contains(&query))
                .then_some(index)
            })
            .collect()
    }

    pub fn paint_styled(&mut self, style: &ThemeStyle, width: f32) -> DrawList {
        self.last_width = width.max(120.0);
        let mut draw = DrawList::default();
        let indices = self.filtered_indices();
        let card_width = ((width - 32.0) / 3.0).max(1.0);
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
            origin: Point { x: 12.0, y: 12.0 },
            text: if self.query.is_empty() {
                "Search wallpapers".into()
            } else {
                self.query.clone()
            },
            color: style.muted,
            size: 13.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: width - 132.0,
                y: 12.0,
            },
            text: "Shuffle".into(),
            color: style.primary,
            size: 13.0,
        });
        draw.push_hit(
            "shuffle",
            Rect {
                x: width - 140.0,
                y: 0.0,
                width: 140.0,
                height: 40.0,
            },
        );
        draw.push(DrawCommand::Text {
            origin: Point { x: 12.0, y: 56.0 },
            text: fill_mode_label(&self.fill_mode).into(),
            color: style.text,
            size: 13.0,
        });
        draw.push_hit(
            "fill",
            Rect {
                x: 0.0,
                y: 44.0,
                width: 120.0,
                height: 36.0,
            },
        );
        for (visible, index) in indices.iter().skip(self.scroll_offset).enumerate() {
            let column = visible % 3;
            let row = visible / 3;
            let rect = Rect {
                x: 8.0 + column as f32 * card_width,
                y: 88.0 + row as f32 * 112.0,
                width: card_width - 8.0,
                height: 100.0,
            };
            let filtered_pos = self.scroll_offset + visible;
            if filtered_pos == self.selected || self.hovered == Some(*index) {
                draw.push(DrawCommand::FillRect {
                    rect,
                    color: style.surface_variant,
                    radius: style.radius,
                });
            }
            if let Some(item) = self.items.get(*index) {
                draw.push(DrawCommand::Image {
                    rect: Rect {
                        x: rect.x + 4.0,
                        y: rect.y + 4.0,
                        width: rect.width - 8.0,
                        height: 68.0,
                    },
                    source: item.path.clone(),
                });
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: rect.x + 6.0,
                        y: rect.y + 78.0,
                    },
                    text: item.name.clone(),
                    color: if item.active {
                        style.primary
                    } else {
                        style.text
                    },
                    size: 12.0,
                });
                draw.push_hit(format!("wallpaper:{index}"), rect);
            }
        }
        draw
    }

    pub fn display_query(&self) -> String {
        if self.preedit.is_empty() {
            self.query.clone()
        } else {
            format!("{}{}", self.query, self.preedit)
        }
    }

    pub fn handle_input(&mut self, event: InputEvent) -> Option<WallpaperPanelAction> {
        match event {
            InputEvent::TextInput(TextEvent::Preedit(text)) => {
                self.preedit = text;
                None
            }
            InputEvent::TextInput(TextEvent::DeleteSurrounding { before_bytes, .. }) => {
                let mut start = self.query.len().saturating_sub(before_bytes);
                while start > 0 && !self.query.is_char_boundary(start) {
                    start -= 1;
                }
                self.query.truncate(start);
                self.selected = 0;
                self.scroll_offset = 0;
                None
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                self.preedit.clear();
                self.query.push_str(&text);
                self.selected = 0;
                self.scroll_offset = 0;
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "u" | "U" if modifiers.control => {
                    self.query.clear();
                    self.selected = 0;
                    self.scroll_offset = 0;
                    None
                }
                "BackSpace" | "Backspace" => {
                    self.query.pop();
                    self.selected = 0;
                    self.scroll_offset = 0;
                    None
                }
                "Escape" => Some(WallpaperPanelAction::Close),
                "ArrowUp" | "Up" => {
                    self.selected = self.selected.saturating_sub(5);
                    self.sync_scroll_to_selection();
                    None
                }
                "ArrowDown" | "Down" => {
                    let count = self.filtered_indices().len();
                    if count > 0 {
                        self.selected = (self.selected + 5).min(count - 1);
                        self.sync_scroll_to_selection();
                    }
                    None
                }
                "ArrowLeft" | "Left" => {
                    self.selected = self.selected.saturating_sub(1);
                    self.sync_scroll_to_selection();
                    None
                }
                "ArrowRight" | "Right" => {
                    let count = self.filtered_indices().len();
                    if count > 0 {
                        self.selected = (self.selected + 1).min(count - 1);
                        self.sync_scroll_to_selection();
                    }
                    None
                }
                "Enter" | "Return" | "KP_Enter" => self
                    .filtered_indices()
                    .get(self.selected)
                    .and_then(|index| self.items.get(*index))
                    .map(|item| WallpaperPanelAction::Select(item.path.clone())),
                _ => None,
            },
            InputEvent::Move(point) => {
                self.hovered = self.hit_card(point);
                None
            }
            InputEvent::Leave => {
                self.hovered = None;
                None
            }
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                if position.y < 40.0 && position.x > 260.0 {
                    return Some(WallpaperPanelAction::Shuffle);
                }
                if position.y >= 44.0 && position.y < 80.0 && position.x < 120.0 {
                    let current = match self.fill_mode.as_str() {
                        "fill" | "Fill" => FILL_MODES[0],
                        "tile" => "repeat",
                        other => other,
                    };
                    let next = FILL_MODES
                        .iter()
                        .position(|mode| *mode == current)
                        .map_or(0, |index| (index + 1) % FILL_MODES.len());
                    self.fill_mode = FILL_MODES[next].into();
                    return Some(WallpaperPanelAction::CycleFillMode(self.fill_mode.clone()));
                }
                let index = self.hit_card(position)?;
                self.selected = self
                    .filtered_indices()
                    .iter()
                    .position(|item| *item == index)
                    .unwrap_or(0);
                self.items
                    .get(index)
                    .map(|item| WallpaperPanelAction::Select(item.path.clone()))
            }
            _ => None,
        }
    }

    fn hit_card(&self, point: Point) -> Option<usize> {
        if point.y < 88.0 {
            return None;
        }
        let column =
            ((point.x - 8.0) / (((self.last_width - 32.0) / 3.0).max(1.0))).floor() as usize;
        if column >= 3 {
            return None;
        }
        let row = ((point.y - 88.0) / 112.0).floor() as usize;
        self.filtered_indices()
            .get(self.scroll_offset + row * 3 + column)
            .copied()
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

    fn panel() -> WallpaperPanel {
        let mut panel = WallpaperPanel::new();
        panel.set_items(vec![
            WallpaperEntry {
                path: "/one.jpg".into(),
                name: "One".into(),
                active: false,
            },
            WallpaperEntry {
                path: "/two.jpg".into(),
                name: "Two".into(),
                active: false,
            },
        ]);
        panel
    }

    #[test]
    fn filters_navigates_and_draws() {
        let mut panel = panel();
        panel.query = "two".into();
        assert_eq!(panel.filtered_indices(), vec![1]);
        assert_eq!(
            panel.handle_input(InputEvent::KeyPress {
                key: "Enter".into(),
                modifiers: Default::default()
            }),
            Some(WallpaperPanelAction::Select("/two.jpg".into()))
        );
        assert!(!panel.paint_styled(&style(), 400.0).commands.is_empty());
    }

    #[test]
    fn fill_alias_displays_and_cycles_like_crop() {
        let mut panel = panel();
        assert_eq!(panel.fill_mode, "crop");
        for mode in ["crop", "fill"] {
            panel.fill_mode = mode.into();
            assert!(panel.paint_styled(&style(), 400.0).commands.iter().any(
                |command| matches!(command, DrawCommand::Text { text, .. } if text == "Crop")
            ));
            assert_eq!(
                panel.handle_input(InputEvent::Press {
                    position: Point { x: 20.0, y: 60.0 },
                    button: 1,
                }),
                Some(WallpaperPanelAction::CycleFillMode("fit".into()))
            );
        }
        panel.fill_mode = "span".into();
        assert!(panel
            .paint_styled(&style(), 400.0)
            .commands
            .iter()
            .any(|command| matches!(command, DrawCommand::Text { text, .. } if text == "Span")));
    }

    #[test]
    fn pointer_controls_emit_actions() {
        let mut panel = panel();
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 320.0, y: 10.0 },
                button: 0x110,
            }),
            Some(WallpaperPanelAction::Shuffle)
        );
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 20.0, y: 60.0 },
                button: 1
            }),
            Some(WallpaperPanelAction::CycleFillMode("fit".into()))
        );
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 10.0, y: 100.0 },
                button: 1
            }),
            Some(WallpaperPanelAction::Select("/one.jpg".into()))
        );
    }

    #[test]
    fn parse_solid_color_hex_rejects_multibyte_utf8_without_panicking() {
        assert_eq!(parse_solid_color_hex("color:#\u{65e5}"), None);
        assert_eq!(parse_solid_color_hex("color:#\u{65e5}\u{65e5}"), None);
        assert_eq!(parse_solid_color_hex("color:#\u{1f525}\u{1f525}"), None);
        assert_eq!(
            parse_solid_color_hex("color:#123456"),
            Some((0x12, 0x34, 0x56))
        );
    }
}
