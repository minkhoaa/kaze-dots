use kaze_ui::{
    geometry::{Point, Rect},
    input::{InputEvent, TextEvent},
    kit_controls::{TextInput, TextKey, TextModifiers},
    paint::DrawCommand,
    style::ThemeStyle,
    UiRoot,
};

pub fn overview_workspace_matches<'a>(
    query: &str,
    name: &str,
    mut windows: impl Iterator<Item = (&'a str, &'a str)>,
) -> bool {
    query.is_empty()
        || name.to_lowercase().contains(query)
        || windows.any(|(title, app_id)| {
            title.to_lowercase().contains(query) || app_id.to_lowercase().contains(query)
        })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverviewWindow {
    pub id: String,
    pub title: String,
    pub workspace: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverviewWorkspace {
    pub id: i32,
    pub name: String,
    pub active: bool,
    pub urgent: bool,
    pub windows: Vec<OverviewWindow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverviewAction {
    SelectWorkspace(i32),
    FocusWindow(String),
    Close,
}

#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub windows: Vec<OverviewWindow>,
    pub selected: usize,
    pub columns: usize,
}

impl Overview {
    pub fn grid_position(&self, index: usize) -> (usize, usize) {
        let columns = self.columns.max(1);
        (index % columns, index / columns)
    }

    pub fn select_next(&mut self) {
        if self.windows.is_empty() {
            self.selected = 0;
        } else {
            let cur = self.selected.min(self.windows.len() - 1);
            self.selected = (cur + 1) % self.windows.len();
        }
    }

    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let mut draw = kaze_ui::DrawList::default();
        let columns = self.columns.max(1);
        let width = bounds.width / columns as f32;
        for (index, window) in self.windows.iter().enumerate() {
            let (column, row) = self.grid_position(index);
            let rect = Rect {
                x: bounds.x + column as f32 * width,
                y: bounds.y + row as f32 * 100.0,
                width: width - 8.0,
                height: 92.0,
            };
            draw.push(DrawCommand::FillRect {
                rect,
                color: if index == self.selected {
                    style.primary
                } else {
                    style.surface_variant
                },
                radius: style.radius,
            });
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + 8.0,
                    y: rect.y + 8.0,
                },
                text: window.title.clone(),
                color: style.text,
                size: 13.0,
            });
        }
        (UiRoot::new(), draw)
    }

    pub fn filtered_workspaces<'a>(
        &self,
        workspaces: &'a [OverviewWorkspace],
        search: &str,
    ) -> Vec<&'a OverviewWorkspace> {
        let query = search.trim().to_lowercase();
        workspaces
            .iter()
            .filter(|workspace| {
                query.is_empty()
                    || workspace.name.to_lowercase().contains(&query)
                    || workspace.windows.iter().any(|window| {
                        window.title.to_lowercase().contains(&query)
                            || window.id.to_lowercase().contains(&query)
                    })
            })
            .collect()
    }

    pub fn workspace_grid_position(&self, index: usize) -> (usize, usize) {
        let columns = self.columns.max(1);
        (index % columns, index / columns)
    }

    pub fn render_workspaces(
        &self,
        style: &ThemeStyle,
        bounds: Rect,
        workspaces: &[OverviewWorkspace],
        search: &str,
    ) -> (UiRoot, kaze_ui::DrawList) {
        let filtered = self.filtered_workspaces(workspaces, search);
        let columns = self.columns.max(1);
        let rows = filtered.len().div_ceil(columns).max(1);
        let cell_width = bounds.width / columns as f32;
        let cell_height = bounds.height / rows as f32;
        let mut draw = kaze_ui::DrawList::default();
        for (index, workspace) in filtered.iter().enumerate() {
            let (column, row) = self.workspace_grid_position(index);
            let cell = Rect {
                x: bounds.x + column as f32 * cell_width + 8.0,
                y: bounds.y + row as f32 * cell_height + 8.0,
                width: (cell_width - 16.0).max(0.0),
                height: (cell_height - 16.0).max(0.0),
            };
            draw.push(DrawCommand::FillRect {
                rect: cell,
                color: style.surface_variant,
                radius: style.radius,
            });
            if workspace.active {
                draw.push(DrawCommand::StrokeRect {
                    rect: cell,
                    color: style.primary,
                    width: 3.0,
                    radius: style.radius,
                });
            } else if index == self.selected {
                draw.push(DrawCommand::StrokeRect {
                    rect: cell,
                    color: style.outline,
                    width: 2.0,
                    radius: style.radius,
                });
            }
            if workspace.urgent {
                draw.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: cell.x + cell.width - 12.0,
                        y: cell.y + 6.0,
                        width: 6.0,
                        height: 6.0,
                    },
                    color: style.danger,
                    radius: 3.0,
                });
            }
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: cell.x + 8.0,
                    y: cell.y + 6.0,
                },
                text: workspace.name.clone(),
                color: style.text,
                size: 13.0,
            });
            let card_columns = (workspace.windows.len() as f32).sqrt().ceil().max(1.0) as usize;
            let card_rows = workspace.windows.len().div_ceil(card_columns).max(1);
            let card_width = (cell.width - 24.0) / card_columns as f32;
            let card_height = (cell.height - 38.0) / card_rows as f32;
            for (card_index, window) in workspace.windows.iter().enumerate() {
                let card_column = card_index % card_columns;
                let card_row = card_index / card_columns;
                let card = Rect {
                    x: cell.x + 12.0 + card_column as f32 * card_width,
                    y: cell.y + 28.0 + card_row as f32 * card_height,
                    width: (card_width - 6.0).max(0.0),
                    height: (card_height - 6.0).max(0.0),
                };
                draw.push(DrawCommand::FillRect {
                    rect: card,
                    color: if window.workspace == workspace.id {
                        style.surface
                    } else {
                        style.surface_variant
                    },
                    radius: style.radius,
                });
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: card.x + 4.0,
                        y: card.y + 4.0,
                    },
                    text: window.title.clone(),
                    color: style.text,
                    size: 11.0,
                });
            }
        }
        (UiRoot::new(), draw)
    }

    pub fn handle_key(
        &mut self,
        key: &str,
        workspaces: &[OverviewWorkspace],
        search: &str,
    ) -> Option<OverviewAction> {
        if key == "Escape" {
            return Some(OverviewAction::Close);
        }
        let filtered = self.filtered_workspaces(workspaces, search);
        if filtered.is_empty() {
            return None;
        }
        let columns = self.columns.max(1);
        self.selected = self.selected.min(filtered.len() - 1);
        match key {
            "Left" | "ArrowLeft" => self.selected = self.selected.saturating_sub(1),
            "Right" | "ArrowRight" => {
                self.selected = self.selected.saturating_add(1).min(filtered.len() - 1)
            }
            "Up" | "ArrowUp" => self.selected = self.selected.saturating_sub(columns),
            "Down" | "ArrowDown" => {
                self.selected = self
                    .selected
                    .saturating_add(columns)
                    .min(filtered.len() - 1)
            }
            "Enter" | "Return" | "KP_Enter" => {
                self.selected = self.selected.min(filtered.len() - 1);
                return filtered
                    .get(self.selected)
                    .map(|workspace| OverviewAction::SelectWorkspace(workspace.id));
            }
            _ => return None,
        }
        self.selected = self.selected.min(filtered.len() - 1);
        None
    }

    pub fn handle_key_with_window_focus(
        &mut self,
        key: &str,
        workspaces: &[OverviewWorkspace],
        search: &str,
        focused_window: &mut Option<usize>,
    ) -> Option<OverviewAction> {
        if key == "Escape" {
            return Some(OverviewAction::Close);
        }
        let filtered = self.filtered_workspaces(workspaces, search);
        if filtered.is_empty() {
            *focused_window = None;
            return None;
        }
        self.selected = self.selected.min(filtered.len() - 1);
        match key {
            "Tab" => {
                let win_count = filtered[self.selected].windows.len();
                if win_count > 0 {
                    *focused_window =
                        Some(focused_window.map_or(0, |i| (i.min(win_count - 1) + 1) % win_count));
                } else {
                    *focused_window = None;
                }
                None
            }
            "ISO_Left_Tab" => {
                let win_count = filtered[self.selected].windows.len();
                if win_count > 0 {
                    *focused_window = Some(focused_window.map_or(win_count - 1, |i| {
                        if i == 0 || i >= win_count {
                            win_count - 1
                        } else {
                            i - 1
                        }
                    }));
                } else {
                    *focused_window = None;
                }
                None
            }
            "Enter" | "Return" | "KP_Enter" => {
                if let Some(wi) = *focused_window {
                    if let Some(win) = filtered[self.selected].windows.get(wi) {
                        return Some(OverviewAction::FocusWindow(win.id.clone()));
                    }
                }
                Some(OverviewAction::SelectWorkspace(filtered[self.selected].id))
            }
            _ => {
                let prev = self.selected;
                let action = self.handle_key(key, workspaces, search);
                if self.selected != prev {
                    *focused_window = None;
                }
                action
            }
        }
    }

    pub fn pointer_hover(
        &mut self,
        point: Point,
        bounds: Rect,
        workspaces: &[OverviewWorkspace],
        search: &str,
    ) -> bool {
        let filtered = self.filtered_workspaces(workspaces, search);
        let Some(index) = workspace_at(point, bounds, self.columns, filtered.len()) else {
            return false;
        };
        let changed = self.selected != index;
        self.selected = index;
        changed
    }

    pub fn pointer_click(
        &self,
        point: Point,
        button: u32,
        bounds: Rect,
        workspaces: &[OverviewWorkspace],
        search: &str,
    ) -> Option<OverviewAction> {
        if button != 1 && button != 0x110 {
            return None;
        }
        let filtered = self.filtered_workspaces(workspaces, search);
        let index = workspace_at(point, bounds, self.columns, filtered.len())?;
        let workspace = filtered.get(index)?;
        let columns = self.columns.max(1);
        let rows = filtered.len().div_ceil(columns).max(1);
        let cell_width = bounds.width / columns as f32;
        let cell_height = bounds.height / rows as f32;
        let (column, row) = self.workspace_grid_position(index);
        let cell = Rect {
            x: bounds.x + column as f32 * cell_width + 8.0,
            y: bounds.y + row as f32 * cell_height + 8.0,
            width: (cell_width - 16.0).max(0.0),
            height: (cell_height - 16.0).max(0.0),
        };
        for (window_index, window) in workspace.windows.iter().enumerate() {
            let card_columns = (workspace.windows.len() as f32).sqrt().ceil().max(1.0) as usize;
            let card_rows = workspace.windows.len().div_ceil(card_columns).max(1);
            let card_width = (cell.width - 24.0) / card_columns as f32;
            let card_height = (cell.height - 38.0) / card_rows as f32;
            let card = Rect {
                x: cell.x + 12.0 + (window_index % card_columns) as f32 * card_width,
                y: cell.y + 28.0 + (window_index / card_columns) as f32 * card_height,
                width: (card_width - 6.0).max(0.0),
                height: (card_height - 6.0).max(0.0),
            };
            if contains(card, point) {
                return Some(OverviewAction::FocusWindow(window.id.clone()));
            }
        }
        Some(OverviewAction::SelectWorkspace(workspace.id))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OverviewCaptureOutcome {
    #[default]
    Ignored,
    Filtered,
    LaunchQuery(String),
    Action(OverviewAction),
}

#[derive(Clone, Debug)]
pub struct OverviewLauncherCapture {
    pub enabled: bool,
    pub search_input: TextInput,
    pub focused_window: Option<usize>,
    pub preedit: String,
}

impl Default for OverviewLauncherCapture {
    fn default() -> Self {
        Self {
            enabled: false,
            search_input: TextInput::new(""),
            focused_window: None,
            preedit: String::new(),
        }
    }
}

impl OverviewLauncherCapture {
    pub fn reset(&mut self) {
        self.search_input.set_value("");
        self.search_input.set_preedit("");
        self.preedit.clear();
        self.focused_window = None;
    }

    pub fn query(&self) -> &str {
        self.search_input.value()
    }

    pub fn handle_input(
        &mut self,
        overview: &mut Overview,
        event: &InputEvent,
        workspaces: &[OverviewWorkspace],
    ) -> OverviewCaptureOutcome {
        self.handle_input_inner(overview, event, workspaces, false)
    }

    pub fn handle_visible_input(
        &mut self,
        overview: &mut Overview,
        event: &InputEvent,
        workspaces: &[OverviewWorkspace],
    ) -> OverviewCaptureOutcome {
        self.handle_input_inner(overview, event, workspaces, true)
    }

    fn handle_input_inner(
        &mut self,
        overview: &mut Overview,
        event: &InputEvent,
        workspaces: &[OverviewWorkspace],
        already_filtered: bool,
    ) -> OverviewCaptureOutcome {
        match event {
            InputEvent::TextInput(TextEvent::Preedit(text)) => {
                self.preedit = text.clone();
                self.search_input.set_preedit(text);
                OverviewCaptureOutcome::Filtered
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                self.preedit.clear();
                self.search_input.set_preedit("");
                if self.enabled {
                    let mut combined = self.search_input.value().to_owned();
                    combined.push_str(text);
                    return OverviewCaptureOutcome::LaunchQuery(combined);
                }
                self.search_input.enabled = true;
                self.search_input.focus(true, 0);
                let text_key = if matches!(event, InputEvent::TextInput(TextEvent::Paste(_))) {
                    TextKey::Paste(text)
                } else {
                    TextKey::Text(text)
                };
                let res = self
                    .search_input
                    .handle_key(text_key, TextModifiers::default(), 0);
                if res.changed {
                    overview.selected = 0;
                    self.focused_window = None;
                }
                OverviewCaptureOutcome::Filtered
            }
            InputEvent::KeyPress { key, modifiers } => {
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                match key.as_str() {
                    "BackSpace" | "Backspace" => {
                        self.preedit.clear();
                        self.search_input.set_preedit("");
                        self.search_input.enabled = true;
                        self.search_input.focus(true, 0);
                        let res = self.search_input.handle_key(TextKey::Backspace, mods, 0);
                        if res.changed {
                            overview.selected = 0;
                            self.focused_window = None;
                        }
                        OverviewCaptureOutcome::Filtered
                    }
                    "Delete" => {
                        self.preedit.clear();
                        self.search_input.set_preedit("");
                        self.search_input.enabled = true;
                        self.search_input.focus(true, 0);
                        let res = self.search_input.handle_key(TextKey::Delete, mods, 0);
                        if res.changed {
                            overview.selected = 0;
                            self.focused_window = None;
                        }
                        OverviewCaptureOutcome::Filtered
                    }
                    "u" | "U" if modifiers.control => {
                        self.preedit.clear();
                        self.search_input.set_preedit("");
                        self.search_input.set_value("");
                        overview.selected = 0;
                        self.focused_window = None;
                        OverviewCaptureOutcome::Filtered
                    }
                    "Escape" => {
                        if !self.search_input.value().is_empty() || !self.preedit.is_empty() {
                            self.preedit.clear();
                            self.search_input.set_preedit("");
                            self.search_input.set_value("");
                            overview.selected = 0;
                            self.focused_window = None;
                            OverviewCaptureOutcome::Filtered
                        } else {
                            OverviewCaptureOutcome::Action(OverviewAction::Close)
                        }
                    }
                    _ => {
                        let effective_key = if key == "Tab" && modifiers.shift {
                            "ISO_Left_Tab"
                        } else {
                            key.as_str()
                        };
                        if let Some(action) = overview.handle_key_with_window_focus(
                            effective_key,
                            workspaces,
                            if already_filtered {
                                ""
                            } else {
                                self.search_input.value()
                            },
                            &mut self.focused_window,
                        ) {
                            OverviewCaptureOutcome::Action(action)
                        } else {
                            OverviewCaptureOutcome::Filtered
                        }
                    }
                }
            }
            _ => OverviewCaptureOutcome::Ignored,
        }
    }
}

fn workspace_at(point: Point, bounds: Rect, columns: usize, count: usize) -> Option<usize> {
    if count == 0
        || !(bounds.x.is_finite()
            && bounds.y.is_finite()
            && bounds.width.is_finite()
            && bounds.height.is_finite()
            && bounds.width > 0.0
            && bounds.height > 0.0
            && point.x >= bounds.x
            && point.y >= bounds.y
            && point.x < bounds.x + bounds.width
            && point.y < bounds.y + bounds.height)
    {
        return None;
    }
    let columns = columns.max(1);
    let rows = count.div_ceil(columns).max(1);
    let column =
        (((point.x - bounds.x) / (bounds.width / columns as f32)) as usize).min(columns - 1);
    let row = (((point.y - bounds.y) / (bounds.height / rows as f32)) as usize).min(rows - 1);
    let index = row.saturating_mul(columns).saturating_add(column);
    (index < count).then_some(index)
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.y >= rect.y
        && point.x < rect.x + rect.width
        && point.y < rect.y + rect.height
}

#[cfg(test)]
mod tests {
    use super::{
        Overview, OverviewAction, OverviewCaptureOutcome, OverviewLauncherCapture, OverviewWindow,
        OverviewWorkspace,
    };
    use kaze_theme::color::RgbaColor;
    use kaze_ui::{
        geometry::{Point, Rect},
        input::InputEvent,
        style::ThemeStyle,
    };

    fn style() -> ThemeStyle {
        ThemeStyle {
            surface: RgbaColor::rgb_hex(0x202020),
            surface_variant: RgbaColor::rgb_hex(0x303030),
            primary: RgbaColor::rgb_hex(0x6080ff),
            on_primary: RgbaColor::rgb_hex(0xffffff),
            text: RgbaColor::rgb_hex(0xffffff),
            muted: RgbaColor::rgb_hex(0xaaaaaa),
            outline: RgbaColor::rgb_hex(0x666666),
            danger: RgbaColor::rgb_hex(0xff0000),
            radius: 6.0,
            spacing: 6.0,
            elevation: 2.0,
            typography_scale: 1.0,
            resolved_palette: None,
        }
    }

    #[test]
    fn workspace_grid_keyboard_and_pointer() {
        let workspaces = vec![
            OverviewWorkspace {
                id: 1,
                name: "One".into(),
                active: true,
                urgent: false,
                windows: vec![OverviewWindow {
                    id: "window-1".into(),
                    title: "Editor".into(),
                    workspace: 1,
                }],
            },
            OverviewWorkspace {
                id: 2,
                name: "Two".into(),
                active: false,
                urgent: true,
                windows: Vec::new(),
            },
        ];
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 200.0,
        };
        let mut overview = Overview {
            windows: Vec::new(),
            selected: 0,
            columns: 2,
        };
        let rendered = overview.render_workspaces(&style(), bounds, &workspaces, "");
        assert!(rendered.1.commands.len() >= 8);
        assert_eq!(overview.handle_key("Right", &workspaces, ""), None);
        assert_eq!(overview.selected, 1);
        assert_eq!(
            overview.handle_key("Enter", &workspaces, ""),
            Some(OverviewAction::SelectWorkspace(2))
        );
        assert_eq!(
            overview.pointer_click(Point { x: 300.0, y: 50.0 }, 0x110, bounds, &workspaces, ""),
            Some(OverviewAction::SelectWorkspace(2))
        );
        assert_eq!(
            overview.pointer_click(Point { x: 1.0, y: 1.0 }, 2, bounds, &workspaces, ""),
            None
        );
        assert_eq!(
            overview.handle_key("Escape", &workspaces, ""),
            Some(OverviewAction::Close)
        );
    }

    #[test]
    fn arrow_aliases_and_launcher_capture_work() {
        let workspaces = vec![
            OverviewWorkspace {
                id: 1,
                name: "One".into(),
                active: true,
                urgent: false,
                windows: vec![OverviewWindow {
                    id: "win-a".into(),
                    title: "Terminal".into(),
                    workspace: 1,
                }],
            },
            OverviewWorkspace {
                id: 2,
                name: "Two".into(),
                active: false,
                urgent: false,
                windows: Vec::new(),
            },
        ];
        let mut overview = Overview {
            windows: Vec::new(),
            selected: 0,
            columns: 2,
        };
        assert_eq!(overview.handle_key("ArrowRight", &workspaces, ""), None);
        assert_eq!(overview.selected, 1);

        let mut capture = OverviewLauncherCapture::default();
        let out = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("term".into())),
            &workspaces,
        );
        assert_eq!(out, OverviewCaptureOutcome::Filtered);
        assert_eq!(capture.query(), "term");
        capture.enabled = true;
        let out2 = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("s".into())),
            &workspaces,
        );
        assert_eq!(out2, OverviewCaptureOutcome::LaunchQuery("terms".into()));
    }

    #[test]
    fn workspace_at_clamps_right_edge_and_rejects_nan_and_capture_clears_preedit() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        assert_eq!(
            super::workspace_at(
                Point {
                    x: 99.99999,
                    y: 10.0
                },
                bounds,
                3,
                6
            ),
            Some(2)
        );
        assert_eq!(
            super::workspace_at(
                Point {
                    x: f32::NAN,
                    y: 10.0
                },
                bounds,
                3,
                6
            ),
            None
        );

        let workspaces = vec![OverviewWorkspace {
            id: 1,
            name: "One".into(),
            active: true,
            urgent: false,
            windows: vec![
                OverviewWindow {
                    id: "w1".into(),
                    title: "A".into(),
                    workspace: 1,
                },
                OverviewWindow {
                    id: "w2".into(),
                    title: "B".into(),
                    workspace: 1,
                },
            ],
        }];
        let mut overview = Overview {
            columns: 2,
            ..Overview::default()
        };
        let mut focused = Some(4);
        let _ =
            overview.handle_key_with_window_focus("ISO_Left_Tab", &workspaces, "", &mut focused);
        assert_eq!(focused, Some(1));

        let mut capture = OverviewLauncherCapture::default();
        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit("ja".into())),
            &workspaces,
        );
        assert_eq!(capture.preedit, "ja");
        assert_eq!(
            capture.handle_input(
                &mut overview,
                &InputEvent::KeyPress {
                    key: "Escape".into(),
                    modifiers: kaze_ui::input::Modifiers::default(),
                },
                &workspaces,
            ),
            OverviewCaptureOutcome::Filtered
        );
        assert!(capture.preedit.is_empty());

        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit("ka".into())),
            &workspaces,
        );
        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::KeyPress {
                key: "u".into(),
                modifiers: kaze_ui::input::Modifiers {
                    control: true,
                    ..kaze_ui::input::Modifiers::default()
                },
            },
            &workspaces,
        );
        assert!(capture.preedit.is_empty());

        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit("za".into())),
            &workspaces,
        );
        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("z".into())),
            &workspaces,
        );
        assert!(capture.preedit.is_empty());
        assert_eq!(capture.query(), "z");

        assert_eq!(
            super::workspace_at(
                Point { x: 10.0, y: 10.0 },
                Rect {
                    width: f32::INFINITY,
                    ..bounds
                },
                3,
                6,
            ),
            None
        );

        let mut win_overview = Overview {
            windows: vec![
                OverviewWindow {
                    id: "w1".into(),
                    title: "A".into(),
                    workspace: 1,
                },
                OverviewWindow {
                    id: "w2".into(),
                    title: "B".into(),
                    workspace: 1,
                },
            ],
            selected: usize::MAX,
            columns: 2,
        };
        win_overview.select_next();
        assert_eq!(win_overview.selected, 0);

        let two_ws = vec![
            workspaces[0].clone(),
            OverviewWorkspace {
                id: 2,
                name: "Two".into(),
                active: false,
                urgent: false,
                windows: Vec::new(),
            },
        ];
        overview.selected = 10;
        let _ = overview.handle_key("ArrowLeft", &two_ws, "");
        assert_eq!(overview.selected, 0);

        capture.reset();
        capture.focused_window = Some(0);
        let _ = capture.handle_input(
            &mut overview,
            &InputEvent::KeyPress {
                key: "Tab".into(),
                modifiers: kaze_ui::input::Modifiers {
                    shift: true,
                    ..kaze_ui::input::Modifiers::default()
                },
            },
            &two_ws,
        );
        assert_eq!(capture.focused_window, Some(1));
    }
}
