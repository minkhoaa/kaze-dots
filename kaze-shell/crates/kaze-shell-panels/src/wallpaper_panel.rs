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
    pub preedit_range: Option<(i32, i32)>,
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
            preedit_range: None,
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
        self.hovered = None;
    }

    pub fn set_active(&mut self, path: &str) {
        for item in &mut self.items {
            item.active = item.path == path;
        }
    }

    pub fn sync_scroll_to_selection(&mut self) {
        self.sync_scroll_to_selection_in_rows(4);
    }

    pub fn sync_scroll_to_selection_in_rows(&mut self, visible_rows: usize) {
        const COLS: usize = 5;
        let visible_rows = visible_rows.max(1);
        let sel_row = self.selected / COLS;
        if sel_row < self.scroll_offset {
            self.scroll_offset = sel_row;
        } else if sel_row >= self.scroll_offset.saturating_add(visible_rows) {
            self.scroll_offset = sel_row.saturating_add(1).saturating_sub(visible_rows);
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
        let width = if width.is_finite() {
            width.max(120.0)
        } else {
            120.0
        };
        self.last_width = width;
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
        let start = self.scroll_offset.saturating_mul(3);
        for (visible, index) in indices.iter().skip(start).enumerate() {
            let column = visible % 3;
            let row = visible / 3;
            let rect = Rect {
                x: 8.0 + column as f32 * card_width,
                y: 88.0 + row as f32 * 112.0,
                width: card_width - 8.0,
                height: 100.0,
            };
            let filtered_pos = start.saturating_add(visible);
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
            InputEvent::TextInput(TextEvent::PreeditRange {
                text,
                cursor_begin,
                cursor_end,
            }) => {
                self.preedit = text;
                self.preedit_range = Some((cursor_begin, cursor_end));
                None
            }
            InputEvent::TextInput(TextEvent::Preedit(text)) => {
                self.preedit_range = None;
                self.preedit = text;
                None
            }
            InputEvent::TextInput(TextEvent::DeleteSurrounding { before_bytes, .. }) => {
                self.preedit.clear();
                let mut start = self.query.len().saturating_sub(before_bytes);
                while start > 0 && !self.query.is_char_boundary(start) {
                    start -= 1;
                }
                self.query.truncate(start);
                self.selected = 0;
                self.scroll_offset = 0;
                self.hovered = None;
                None
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                self.preedit.clear();
                self.query.push_str(&text);
                self.selected = 0;
                self.scroll_offset = 0;
                self.hovered = None;
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "u" | "U" if modifiers.control => {
                    self.preedit.clear();
                    self.query.clear();
                    self.selected = 0;
                    self.scroll_offset = 0;
                    self.hovered = None;
                    None
                }
                "BackSpace" | "Backspace" => {
                    self.preedit.clear();
                    self.query.pop();
                    self.selected = 0;
                    self.scroll_offset = 0;
                    self.hovered = None;
                    None
                }
                "Escape" => Some(WallpaperPanelAction::Close),
                "ArrowUp" | "Up" => {
                    let count = self.filtered_indices().len();
                    if count == 0 {
                        self.selected = 0;
                    } else {
                        self.selected = self.selected.min(count - 1).saturating_sub(5);
                    }
                    self.sync_scroll_to_selection();
                    None
                }
                "ArrowDown" | "Down" => {
                    let count = self.filtered_indices().len();
                    if count > 0 {
                        self.selected = self.selected.saturating_add(5).min(count - 1);
                        self.sync_scroll_to_selection();
                    } else {
                        self.selected = 0;
                    }
                    None
                }
                "ArrowLeft" | "Left" => {
                    let count = self.filtered_indices().len();
                    if count == 0 {
                        self.selected = 0;
                    } else {
                        self.selected = self.selected.min(count - 1).saturating_sub(1);
                    }
                    self.sync_scroll_to_selection();
                    None
                }
                "ArrowRight" | "Right" => {
                    let count = self.filtered_indices().len();
                    if count > 0 {
                        self.selected = self.selected.saturating_add(1).min(count - 1);
                        self.sync_scroll_to_selection();
                    } else {
                        self.selected = 0;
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
                if position.y >= 0.0
                    && position.y < 40.0
                    && position.x >= (self.last_width - 140.0).max(0.0)
                    && position.x < self.last_width
                {
                    return Some(WallpaperPanelAction::Shuffle);
                }
                if position.y >= 44.0
                    && position.y < 80.0
                    && position.x >= 0.0
                    && position.x < 120.0
                {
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
        if !point.x.is_finite() || !point.y.is_finite() || point.x < 8.0 || point.y < 88.0 {
            return None;
        }
        let column =
            ((point.x - 8.0) / (((self.last_width - 32.0) / 3.0).max(1.0))).floor() as usize;
        if column >= 3 {
            return None;
        }
        let row = ((point.y - 88.0) / 112.0).floor() as usize;
        let idx = self
            .scroll_offset
            .saturating_mul(3)
            .saturating_add(row.saturating_mul(3))
            .saturating_add(column);
        self.filtered_indices().get(idx).copied()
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

    #[test]
    fn row_scroll_offset_hit_card_highlight_hovered_and_preedit_stay_synced() {
        let mut panel = WallpaperPanel::new();
        panel.set_items(
            (0..6)
                .map(|i| WallpaperEntry {
                    path: format!("/{i}.jpg"),
                    name: format!("W{i}"),
                    active: false,
                })
                .collect(),
        );
        panel.scroll_offset = 1;
        panel.selected = 3;
        let draw = panel.paint_styled(&style(), 400.0);
        let first_hit = draw
            .hit_regions
            .iter()
            .find(|h| h.id.starts_with("wallpaper:"))
            .expect("first visible wallpaper hit");
        assert_eq!(first_hit.id, "wallpaper:3");
        let highlighted_first_card = draw.commands.iter().any(|cmd| {
            matches!(
                cmd,
                DrawCommand::FillRect { rect, .. }
                    if (rect.x - first_hit.rect.x).abs() < 0.01
                        && (rect.y - first_hit.rect.y).abs() < 0.01
                        && (rect.height - 100.0).abs() < 0.01
            )
        });
        assert!(highlighted_first_card);
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: 20.0, y: 100.0 },
                button: 1,
            }),
            Some(WallpaperPanelAction::Select("/3.jpg".into()))
        );
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: -50.0, y: 100.0 },
                button: 1,
            }),
            None
        );
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point {
                    x: 10.0,
                    y: f32::INFINITY,
                },
                button: 1,
            }),
            None
        );

        panel.hovered = Some(3);
        panel.set_items(Vec::new());
        assert_eq!(panel.hovered, None);

        panel.preedit = "abc".into();
        let _ = panel.handle_input(InputEvent::KeyPress {
            key: "u".into(),
            modifiers: kaze_ui::input::Modifiers {
                control: true,
                ..kaze_ui::input::Modifiers::default()
            },
        });
        assert!(panel.preedit.is_empty());

        panel.preedit = "def".into();
        let _ = panel.handle_input(InputEvent::TextInput(TextEvent::DeleteSurrounding {
            before_bytes: 1,
            after_bytes: 0,
        }));
        assert!(panel.preedit.is_empty());

        let _ = panel.paint_styled(&style(), 100.0);
        assert_eq!(
            panel.handle_input(InputEvent::Press {
                position: Point { x: -10.0, y: 10.0 },
                button: 1,
            }),
            None
        );
        let _ = panel.paint_styled(&style(), f32::INFINITY);
        assert!(panel.last_width.is_finite());

        panel.set_items(
            (0..2)
                .map(|i| WallpaperEntry {
                    path: format!("/{i}.jpg"),
                    name: format!("W{i}"),
                    active: false,
                })
                .collect(),
        );
        panel.selected = 50;
        let _ = panel.handle_input(InputEvent::KeyPress {
            key: "ArrowUp".into(),
            modifiers: Default::default(),
        });
        assert_eq!(panel.selected, 0);
        panel.selected = 50;
        let _ = panel.handle_input(InputEvent::KeyPress {
            key: "ArrowLeft".into(),
            modifiers: Default::default(),
        });
        assert_eq!(panel.selected, 0);
    }
}
