use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    UiRoot,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitcherStyle {
    Carousel,
    #[default]
    Compact,
    Grid,
    Icons,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitcherAction {
    Focus(String),
    Close,
}
#[derive(Clone, Debug, Default)]
pub struct Switcher {
    pub windows: Vec<(String, String)>,
    pub selected: usize,
}
impl Switcher {
    pub fn cycle(&mut self, forward: bool) {
        if self.windows.is_empty() {
            self.selected = 0;
            return;
        }
        self.selected = self.selected.min(self.windows.len() - 1);
        self.selected = if forward {
            (self.selected + 1) % self.windows.len()
        } else {
            self.selected
                .checked_sub(1)
                .unwrap_or(self.windows.len() - 1)
        };
    }
    pub fn filter_membership(&mut self, visible_ids: &[String]) {
        let old_windows = std::mem::take(&mut self.windows);
        let mut windows = Vec::new();
        for window in old_windows {
            if visible_ids.iter().any(|visible| visible == &window.0) {
                windows.push(window);
            }
        }
        self.windows = windows;
        self.selected = self.selected.min(self.windows.len().saturating_sub(1));
    }
    pub fn set_windows(&mut self, windows: Vec<(String, String)>) {
        self.windows = windows;
        self.selected = self.selected.min(self.windows.len().saturating_sub(1));
    }
    pub fn handle_key(&mut self, key: &str) -> Option<SwitcherAction> {
        self.selected = self.selected.min(self.windows.len().saturating_sub(1));
        match key {
            "Tab" | "ArrowDown" | "Down" | "ArrowRight" | "Right" => {
                self.cycle(true);
                None
            }
            "ISO_Left_Tab" | "ArrowUp" | "Up" | "ArrowLeft" | "Left" => {
                self.cycle(false);
                None
            }
            "Enter" | "Return" | "KP_Enter" => self
                .windows
                .get(self.selected)
                .map(|(id, _)| SwitcherAction::Focus(id.clone())),
            "Escape" => Some(SwitcherAction::Close),
            _ => None,
        }
    }
    pub fn grid_columns(&self) -> usize {
        self.windows.len().clamp(1, 5)
    }
    pub fn handle_grid_input(
        &mut self,
        event: &InputEvent,
        bounds: Rect,
        grid_first_row: &mut usize,
        visible_rows: usize,
    ) -> Option<SwitcherAction> {
        let count = self.windows.len();
        if count == 0 {
            return matches!(event, InputEvent::KeyPress { key, .. } if key == "Escape")
                .then_some(SwitcherAction::Close);
        }
        self.selected = self.selected.min(count - 1);
        let cols = self.grid_columns();
        let vis = visible_rows.max(1);
        let max_rows = count.div_ceil(cols);
        *grid_first_row = (*grid_first_row).min(max_rows.saturating_sub(vis));
        let sync_row = |selected: usize, first_row: &mut usize| {
            let sel_row = selected / cols;
            if sel_row < *first_row {
                *first_row = sel_row;
            } else if sel_row >= first_row.saturating_add(vis) {
                *first_row = sel_row.saturating_add(1).saturating_sub(vis);
            }
            *first_row = (*first_row).min(max_rows.saturating_sub(vis));
        };
        let grid_hit = |point: Point, first_row: usize| -> Option<usize> {
            if !(bounds.x.is_finite()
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
            let clamped_first = first_row.min(max_rows.saturating_sub(vis));
            let displayed_rows = max_rows.saturating_sub(clamped_first).min(vis).max(1);
            let col =
                (((point.x - bounds.x) / (bounds.width / cols as f32)) as usize).min(cols - 1);
            let row = (((point.y - bounds.y) / (bounds.height / displayed_rows as f32)) as usize)
                .min(displayed_rows - 1);
            let index = clamped_first
                .saturating_add(row)
                .saturating_mul(cols)
                .saturating_add(col);
            (index < count).then_some(index)
        };
        match event {
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "ArrowUp" | "Up" => {
                    if self.selected >= cols {
                        self.selected -= cols;
                    }
                    sync_row(self.selected, grid_first_row);
                    None
                }
                "ArrowDown" | "Down" => {
                    if self.selected.saturating_add(cols) < count {
                        self.selected += cols;
                    } else {
                        self.selected = count - 1;
                    }
                    sync_row(self.selected, grid_first_row);
                    None
                }
                "ArrowLeft" | "Left" | "ISO_Left_Tab" => {
                    self.cycle(false);
                    sync_row(self.selected, grid_first_row);
                    None
                }
                "Tab" if modifiers.shift => {
                    self.cycle(false);
                    sync_row(self.selected, grid_first_row);
                    None
                }
                "ArrowRight" | "Right" | "Tab" => {
                    self.cycle(true);
                    sync_row(self.selected, grid_first_row);
                    None
                }
                "Enter" | "Return" | "KP_Enter" => self
                    .windows
                    .get(self.selected)
                    .map(|(id, _)| SwitcherAction::Focus(id.clone())),
                "Escape" => Some(SwitcherAction::Close),
                _ => None,
            },
            InputEvent::Scroll { dy, .. } => {
                if *dy > 0.0 {
                    self.cycle(true);
                } else if *dy < 0.0 {
                    self.cycle(false);
                }
                sync_row(self.selected, grid_first_row);
                None
            }
            InputEvent::Move(position) => {
                if let Some(index) = grid_hit(*position, *grid_first_row) {
                    self.selected = index;
                }
                None
            }
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let index = grid_hit(*position, *grid_first_row)?;
                self.selected = index;
                self.windows
                    .get(index)
                    .map(|(id, _)| SwitcherAction::Focus(id.clone()))
            }
            _ => None,
        }
    }
    pub fn handle_input(&mut self, event: &InputEvent, bounds: Rect) -> Option<SwitcherAction> {
        match event {
            InputEvent::KeyPress { key, modifiers } => {
                if key == "Tab" && modifiers.shift {
                    self.cycle(false);
                    None
                } else {
                    self.handle_key(key)
                }
            }
            InputEvent::Scroll { dy, .. } => {
                if *dy > 0.0 {
                    self.cycle(true);
                } else if *dy < 0.0 {
                    self.cycle(false);
                }
                None
            }
            InputEvent::Move(position) => {
                if let Some(index) = self.hit_index(*position, bounds) {
                    self.selected = index;
                }
                None
            }
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let index = self.hit_index(*position, bounds)?;
                self.selected = index;
                self.windows
                    .get(index)
                    .map(|(id, _)| SwitcherAction::Focus(id.clone()))
            }
            _ => None,
        }
    }
    fn cell_rect(&self, index: usize, bounds: Rect) -> Rect {
        let count = self.windows.len().max(1);
        let cell_w = (bounds.width / count as f32).min(152.0);
        Rect {
            x: bounds.x + index as f32 * cell_w,
            y: bounds.y,
            width: cell_w,
            height: bounds.height,
        }
    }
    fn hit_index(&self, point: Point, bounds: Rect) -> Option<usize> {
        self.windows.iter().enumerate().find_map(|(index, _)| {
            self.cell_rect(index, bounds)
                .contains(point)
                .then_some(index)
        })
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        self.render_with_style(style, bounds, SwitcherStyle::Compact)
    }
    pub fn render_with_style(
        &self,
        style: &ThemeStyle,
        bounds: Rect,
        mode: SwitcherStyle,
    ) -> (UiRoot, kaze_ui::DrawList) {
        self.render_with_metadata(style, bounds, mode, &[])
    }
    pub fn render_with_metadata(
        &self,
        style: &ThemeStyle,
        bounds: Rect,
        mode: SwitcherStyle,
        window_meta: &[(String, String)],
    ) -> (UiRoot, kaze_ui::DrawList) {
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
        let count = self.windows.len().max(1);
        let columns = if mode == SwitcherStyle::Grid {
            self.grid_columns()
        } else {
            count
        };
        let rows = count.div_ceil(columns);
        let cell_w = if mode == SwitcherStyle::Compact || mode == SwitcherStyle::Carousel {
            (bounds.width / columns as f32).min(152.0)
        } else {
            bounds.width / columns as f32
        };
        let cell_h = if mode == SwitcherStyle::Grid {
            bounds.height / rows as f32
        } else {
            bounds.height
        };
        let selected = self.selected.min(self.windows.len().saturating_sub(1));
        for (index, (id, title)) in self.windows.iter().enumerate() {
            let rect = Rect {
                x: bounds.x + (index % columns) as f32 * cell_w,
                y: bounds.y + (index / columns) as f32 * cell_h,
                width: cell_w.min(bounds.width),
                height: cell_h,
            };
            draw.push_hit(format!("window:{index}"), rect);
            if index == selected {
                draw.push_pill(
                    rect,
                    12.0,
                    Palette::with_alpha(palette.primary, 0.16),
                    Some(palette.primary),
                );
                draw.push(DrawCommand::StrokeRect {
                    rect,
                    color: style.text,
                    width: 1.0,
                    radius: 12.0,
                });
            }
            if let Some((app_id, workspace)) = window_meta.get(index) {
                if !app_id.is_empty() {
                    draw.push(DrawCommand::Text {
                        origin: Point {
                            x: rect.x + 8.0,
                            y: rect.y + 7.0,
                        },
                        text: app_id.clone(),
                        color: style.muted,
                        size: 10.0,
                    });
                }
                if !workspace.is_empty() {
                    draw.push(DrawCommand::Text {
                        origin: Point {
                            x: rect.x + rect.width - workspace.chars().count() as f32 * 6.0 - 8.0,
                            y: rect.y + 7.0,
                        },
                        text: workspace.clone(),
                        color: style.muted,
                        size: 10.0,
                    });
                }
            }
            if mode != SwitcherStyle::Icons {
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: rect.x + 8.0,
                        y: rect.y + (rect.height - 13.0 * 1.25).max(0.0) * 0.5,
                    },
                    text: if title.is_empty() {
                        id.clone()
                    } else {
                        title.clone()
                    },
                    color: style.text,
                    size: 13.0,
                });
            }
        }
        (UiRoot::new(), draw)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MembershipAssignment {
    pub window_id: String,
    pub workspace_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MembershipWorkspace {
    pub id: String,
    pub name: String,
    pub index: u32,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputMembership {
    pub workspaces: Vec<MembershipWorkspace>,
    pub overlay_keys: Vec<String>,
    pub focused_key: String,
    pub assignments: Vec<MembershipAssignment>,
}

pub fn has_workspace_membership_data(outputs: &[OutputMembership]) -> bool {
    outputs.iter().any(|output| !output.assignments.is_empty())
}

fn workspace_key_matches_assignment(assignment_key: &str, workspace: &MembershipWorkspace) -> bool {
    if assignment_key.is_empty() {
        return false;
    }
    if (!workspace.id.is_empty() && assignment_key == workspace.id)
        || (!workspace.name.is_empty() && assignment_key == workspace.name)
        || (workspace.index > 0 && assignment_key == workspace.index.to_string())
    {
        return true;
    }
    if workspace.id.is_empty() || workspace.id != workspace.name {
        return false;
    }
    let bytes = workspace.name.as_bytes();
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    digits > 0
        && (digits == bytes.len()
            || bytes
                .get(digits)
                .is_some_and(|byte| *byte == b':' || *byte == b' '))
        && assignment_key == &workspace.name[..digits]
}

fn assignment_on_visible_workspace(output: &OutputMembership, key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    if !output.overlay_keys.is_empty() {
        return output.overlay_keys.iter().any(|overlay| overlay == key);
    }
    if output.workspaces.is_empty() {
        return true;
    }
    if output
        .workspaces
        .iter()
        .any(|workspace| workspace.active && workspace_key_matches_assignment(key, workspace))
    {
        return true;
    }
    !output.workspaces.iter().any(|workspace| workspace.active)
        && !output.focused_key.is_empty()
        && output.focused_key == key
}

pub fn assignments_on_visible_workspaces(
    outputs: &[OutputMembership],
) -> Vec<MembershipAssignment> {
    outputs
        .iter()
        .flat_map(|output| {
            output
                .assignments
                .iter()
                .filter(move |assignment| {
                    !assignment.window_id.is_empty()
                        && assignment_on_visible_workspace(output, &assignment.workspace_key)
                })
                .cloned()
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowSwitcherShortcutState {
    shortcut_modifiers: u32,
    pending_release_modifiers: u32,
    current_modifiers: u32,
    release_check_pending: bool,
    focus_check_pending: bool,
}

impl WindowSwitcherShortcutState {
    pub const MODIFIER_MASK: u32 = 14;

    pub fn reset(&mut self) {
        self.shortcut_modifiers = 0;
        self.pending_release_modifiers = 0;
        self.current_modifiers = 0;
        self.release_check_pending = false;
        self.focus_check_pending = false;
    }

    pub fn capture(&mut self, modifiers: u32) {
        if self.shortcut_modifiers == 0 {
            self.shortcut_modifiers = modifiers & Self::MODIFIER_MASK;
        }
    }

    pub fn modifiers(&self) -> u32 {
        self.shortcut_modifiers
    }

    pub fn expect_held_modifier(&mut self) {
        self.focus_check_pending = true;
    }

    pub fn has_pending_focus_check(&self) -> bool {
        self.focus_check_pending
    }

    pub fn note_release(&mut self, released: u32, current: u32) -> bool {
        self.capture(current);
        self.capture(released);
        let matching = released & self.shortcut_modifiers;
        if matching == 0 {
            return false;
        }
        self.pending_release_modifiers |= matching;
        self.update_modifiers(current);
        true
    }

    pub fn update_modifiers(&mut self, modifiers: u32) {
        self.current_modifiers = modifiers & Self::MODIFIER_MASK;
    }

    pub fn has_pending_release(&self) -> bool {
        self.pending_release_modifiers != 0
    }

    pub fn begin_release_check(&mut self) -> bool {
        if self.release_check_pending || (!self.has_pending_release() && !self.focus_check_pending)
        {
            return false;
        }
        self.release_check_pending = true;
        true
    }

    pub fn complete_release_check(&mut self, modifiers: u32) -> bool {
        if !self.release_check_pending {
            return false;
        }
        self.release_check_pending = false;
        self.update_modifiers(modifiers);
        if self.focus_check_pending {
            self.focus_check_pending = false;
            if self.current_modifiers == 0 {
                return true;
            }
            self.capture(self.current_modifiers);
        }
        self.pending_release_modifiers & !self.current_modifiers != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_theme::color::RgbaColor;
    use kaze_ui::input::Modifiers;

    fn style() -> ThemeStyle {
        let neutral = RgbaColor::rgba(0.2, 0.2, 0.2, 1.0);
        ThemeStyle {
            surface: neutral,
            surface_variant: neutral,
            primary: neutral,
            on_primary: neutral,
            text: neutral,
            muted: neutral,
            outline: neutral,
            danger: neutral,
            radius: 8.0,
            spacing: 8.0,
            elevation: 4.0,
            typography_scale: 1.0,
            resolved_palette: None,
        }
    }

    #[test]
    fn keyboard_pointer_and_metadata_work() {
        let mut switcher = Switcher {
            windows: vec![
                ("one".into(), "First".into()),
                ("two".into(), "Second".into()),
            ],
            ..Switcher::default()
        };
        switcher.handle_key("ArrowRight");
        assert_eq!(switcher.selected, 1);
        switcher.handle_input(
            &InputEvent::KeyPress {
                key: "Tab".into(),
                modifiers: Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
            },
            Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 180.0,
            },
        );
        assert_eq!(switcher.selected, 0);
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 180.0,
        };
        assert_eq!(
            switcher.handle_input(&InputEvent::Move(Point { x: 170.0, y: 20.0 }), bounds),
            None
        );
        assert_eq!(
            switcher.handle_input(
                &InputEvent::Press {
                    position: Point { x: 170.0, y: 20.0 },
                    button: 1
                },
                bounds,
            ),
            Some(SwitcherAction::Focus("two".into()))
        );
        let metadata = vec![
            ("org.first".into(), "1".into()),
            ("org.second".into(), "2".into()),
        ];
        let (_, draw) =
            switcher.render_with_metadata(&style(), bounds, SwitcherStyle::Compact, &metadata);
        assert!(draw.commands.iter().any(
            |command| matches!(command, DrawCommand::Text { text, .. } if text == "org.second")
        ));
        assert!(draw
            .commands
            .iter()
            .any(|command| matches!(command, DrawCommand::Text { text, .. } if text == "2")));
        assert!(draw
            .commands
            .iter()
            .any(|command| matches!(command, DrawCommand::StrokeRect { .. })));
    }

    #[test]
    fn grid_navigation_updates_first_row_and_scroll_cycles() {
        let mut switcher = Switcher {
            windows: (0..12)
                .map(|i| (format!("w-{i}"), format!("App {i}")))
                .collect(),
            ..Switcher::default()
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 500.0,
            height: 300.0,
        };
        let mut first_row = 0;
        let _ = switcher.handle_grid_input(
            &InputEvent::KeyPress {
                key: "ArrowDown".into(),
                modifiers: Modifiers::default(),
            },
            bounds,
            &mut first_row,
            1,
        );
        assert_eq!(switcher.selected, 5);
        assert_eq!(first_row, 1);

        let _ = switcher.handle_input(
            &InputEvent::Scroll {
                position: Point::default(),
                dx: 0.0,
                dy: 1.0,
            },
            bounds,
        );
        assert_eq!(switcher.selected, 6);
    }

    #[test]
    fn cycle_clamps_oob_and_grid_pointer_aligns_with_render() {
        let mut small = Switcher {
            windows: vec![("a".into(), "A".into()), ("b".into(), "B".into())],
            selected: 5,
        };
        small.cycle(false);
        assert_eq!(small.selected, 0);

        let mut grid = Switcher {
            windows: (0..10)
                .map(|i| (format!("w-{i}"), format!("App {i}")))
                .collect(),
            selected: 0,
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 500.0,
            height: 200.0,
        };
        let (_, draw) = grid.render_with_metadata(&style(), bounds, SwitcherStyle::Grid, &[]);
        let w5_hit = draw
            .hit_regions
            .iter()
            .find(|h| h.id == "window:5")
            .expect("window:5 grid hit");
        let pt = Point {
            x: w5_hit.rect.x + w5_hit.rect.width * 0.5,
            y: w5_hit.rect.y + w5_hit.rect.height * 0.5,
        };
        let mut first_row = 0;
        assert_eq!(
            grid.handle_grid_input(
                &InputEvent::Press {
                    position: pt,
                    button: 1,
                },
                bounds,
                &mut first_row,
                3,
            ),
            Some(SwitcherAction::Focus("w-5".into()))
        );
        assert_eq!(grid.selected, 5);

        let mut stale_row = 99;
        assert_eq!(
            grid.handle_grid_input(
                &InputEvent::Press {
                    position: Point { x: 10.0, y: 10.0 },
                    button: 1,
                },
                Rect {
                    width: f32::INFINITY,
                    ..bounds
                },
                &mut stale_row,
                3,
            ),
            None
        );
        assert_eq!(stale_row, 0);

        small.windows.clear();
        small.selected = 5;
        small.cycle(false);
        assert_eq!(small.selected, 0);
    }
}
