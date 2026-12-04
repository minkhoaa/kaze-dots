use crate::focus::FocusManager;
use crate::geometry::{Point, Rect};
use crate::input::{hit_test, Action, InputEvent, TextEvent};
use crate::paint::DrawList;
use crate::style::ThemeStyle;
use crate::widget::{Widget, WidgetKind};
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetId(pub u64);

#[derive(Clone, Debug, Default)]
pub struct UiRoot {
    widgets: HashMap<WidgetId, Widget>,
    order: Vec<WidgetId>,
    next_id: u64,
    pub focus: FocusManager,
    pub actions: Vec<Action>,
    dirty: bool,
    pressed: Option<WidgetId>,
}
impl UiRoot {
    pub fn new() -> Self {
        Self {
            dirty: true,
            ..Self::default()
        }
    }
    pub fn insert(&mut self, widget: Widget) -> WidgetId {
        self.next_id = self.next_id.saturating_add(1);
        let id = WidgetId(self.next_id);
        if widget.focusable {
            let mut order = self.focus_order();
            order.push(id.0);
            self.focus.set_order(order);
        }
        self.widgets.insert(id, widget);
        self.order.push(id);
        self.dirty = true;
        id
    }
    fn focus_order(&self) -> Vec<u64> {
        self.order
            .iter()
            .filter_map(|id| self.widgets.get(id).filter(|w| w.focusable).map(|_| id.0))
            .collect()
    }
    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.get(&id)
    }
    pub fn set_rect(&mut self, id: WidgetId, rect: Rect) {
        if let Some(w) = self.widgets.get_mut(&id) {
            w.rect = rect;
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn set_content_extent(&mut self, id: WidgetId, extent: f32) {
        if let Some(w) = self.widgets.get_mut(&id) {
            w.content_extent = extent.max(0.0);
        }
    }
    pub fn set_password(&mut self, id: WidgetId, password: bool) {
        if let Some(w) = self.widgets.get_mut(&id) {
            w.password = password;
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn hit_test(&self, point: Point) -> Option<WidgetId> {
        let rects: Vec<_> = self
            .order
            .iter()
            .filter_map(|id| self.widgets.get(id).map(|w| (id.0, w.rect)))
            .collect();
        hit_test(&rects, point).map(WidgetId)
    }
    fn action(&mut self, id: WidgetId, name: &str) {
        self.actions.push(Action {
            target: id.0,
            name: name.to_owned(),
        });
    }
    fn change_slider(&mut self, id: WidgetId, x: f32) {
        if let Some(w) = self.widgets.get_mut(&id) {
            if let WidgetKind::Slider {
                value,
                min,
                max,
                step,
            } = &mut w.kind
            {
                let raw = *min
                    + ((x - w.rect.x) / w.rect.width.max(f32::EPSILON)).clamp(0.0, 1.0)
                        * (*max - *min);
                let next = if *step > 0.0 {
                    (*min + ((raw - *min) / *step).round() * *step).clamp(*min, *max)
                } else {
                    raw.clamp(*min, *max)
                };
                if next != *value {
                    *value = if next.is_finite() { next } else { *min };
                    w.dirty = true;
                    self.dirty = true;
                    self.action(id, "change");
                }
            }
        }
    }
    pub fn dispatch_input(&mut self, event: InputEvent) {
        match event {
            InputEvent::Press {
                position,
                button: 1,
            } => {
                if let Some(id) = self.hit_test(position) {
                    self.pressed = Some(id);
                    if let Some(w) = self.widgets.get_mut(&id) {
                        w.pressed = true;
                        match &mut w.kind {
                            WidgetKind::Button(_) => {}
                            WidgetKind::Toggle(_) | WidgetKind::Checkbox(_) => {}
                            WidgetKind::Slider { .. } => {
                                w.dragging = true;
                            }
                            WidgetKind::Dropdown { open, .. } | WidgetKind::Menu { open, .. } => {
                                *open = !*open
                            }
                            WidgetKind::ContextMenu { open, .. } => *open = !*open,
                            WidgetKind::Tabs { items, active } if !items.is_empty() => {
                                *active = (((position.x - w.rect.x) / w.rect.width.max(1.0)
                                    * items.len() as f32)
                                    as usize)
                                    .min(items.len() - 1);
                                self.actions.push(Action {
                                    target: id.0,
                                    name: "change".to_owned(),
                                });
                            }
                            _ => {}
                        }
                        w.dirty = true;
                        self.dirty = true;
                    }
                    self.focus.set_order(self.focus_order());
                    self.focus.focus(id.0);
                }
            }
            InputEvent::Move(position) => {
                let hovered = self.hit_test(position);
                for (id, widget) in &mut self.widgets {
                    let next = Some(*id) == hovered;
                    if widget.hovered != next {
                        widget.hovered = next;
                        widget.dirty = true;
                        self.dirty = true;
                    }
                }
                if let Some(id) = self.pressed {
                    if self.widgets.get(&id).is_some_and(|w| w.dragging) {
                        self.change_slider(id, position.x);
                    }
                }
            }
            InputEvent::Release {
                position,
                button: 1,
            } => {
                if let Some(id) = self.pressed.take() {
                    let inside = self.hit_test(position) == Some(id);
                    if let Some(w) = self.widgets.get_mut(&id) {
                        w.dragging = false;
                        w.pressed = false;
                        if inside {
                            match &mut w.kind {
                                WidgetKind::Button(_) => self.actions.push(Action {
                                    target: id.0,
                                    name: "activate".to_owned(),
                                }),
                                WidgetKind::Toggle(value) | WidgetKind::Checkbox(value) => {
                                    *value = !*value;
                                    self.actions.push(Action {
                                        target: id.0,
                                        name: "change".to_owned(),
                                    });
                                }
                                _ => {}
                            }
                        }
                        w.dirty = true;
                    }
                    self.dirty = true;
                }
            }
            InputEvent::Release { .. } => {}
            InputEvent::Leave => {
                for widget in self.widgets.values_mut() {
                    widget.hovered = false;
                    widget.pressed = false;
                }
                self.pressed = None;
                self.dirty = true;
            }
            InputEvent::Scroll { position, dy, .. } => {
                if let Some(id) = self.hit_test(position) {
                    if let Some(w) = self.widgets.get_mut(&id) {
                        let max = (w.content_extent - w.rect.height).max(0.0);
                        match &mut w.kind {
                            WidgetKind::ScrollView { offset }
                            | WidgetKind::ListView { offset, .. } => {
                                *offset = (*offset + dy).clamp(0.0, max);
                                w.dirty = true;
                                self.dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
            InputEvent::KeyPress { key, modifiers } if key == "Tab" => {
                self.focus.traverse(modifiers.shift);
            }
            InputEvent::KeyPress { key, modifiers } => {
                if let Some(id) = self.focus.focused().map(WidgetId) {
                    self.key(id, &key, modifiers.control, modifiers.alt);
                }
            }
            InputEvent::TextInput(event) => {
                if let Some(id) = self.focus.focused().map(WidgetId) {
                    self.text_event(id, event);
                }
            }
            _ => {}
        }
    }
    fn key(&mut self, id: WidgetId, key: &str, control: bool, alt: bool) {
        let Some(w) = self.widgets.get_mut(&id) else {
            return;
        };
        let mut action = None;
        match &mut w.kind {
            WidgetKind::Toggle(v) | WidgetKind::Checkbox(v) if key == "Space" || key == "Enter" => {
                *v = !*v;
                action = Some("change");
            }
            WidgetKind::Slider {
                value,
                min,
                max,
                step,
            } if key == "ArrowLeft" || key == "Left" || key == "ArrowRight" || key == "Right" => {
                let direction = if key.ends_with("Left") { -1.0 } else { 1.0 };
                *value = (*value
                    + direction
                        * if *step > 0.0 {
                            *step
                        } else {
                            (*max - *min) / 100.0
                        })
                .clamp(*min, *max);
                action = Some("change");
            }
            WidgetKind::TextInput(value) => {
                let mut graphemes: Vec<String> = value.graphemes(true).map(str::to_owned).collect();
                let caret = w.caret.min(graphemes.len());
                if let Some((start, end)) = w.selection.take() {
                    if key == "Backspace" || key == "Delete" {
                        let start = start.min(end).min(graphemes.len());
                        let end = start.max(end).min(graphemes.len());
                        graphemes.drain(start..end);
                        *value = graphemes.concat();
                        w.caret = start;
                        action = Some("change");
                    } else {
                        w.selection = Some((start, end));
                    }
                }
                match (key, control, alt) {
                    ("a", true, false) => w.selection = Some((0, graphemes.len())),
                    ("e", true, false) => w.caret = graphemes.len(),
                    ("b", true, false) => w.caret = caret.saturating_sub(1),
                    ("f", true, false) => w.caret = (caret + 1).min(graphemes.len()),
                    ("u", true, false) => {
                        value.clear();
                        w.caret = 0;
                        action = Some("change");
                    }
                    ("k", true, false) => {
                        let byte = value
                            .grapheme_indices(true)
                            .nth(caret)
                            .map(|(i, _)| i)
                            .unwrap_or(value.len());
                        value.truncate(byte);
                        action = Some("change");
                    }
                    ("w", true, false) => {
                        let keep = caret.saturating_sub(1);
                        let byte = value
                            .grapheme_indices(true)
                            .nth(keep)
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                        value.drain(byte..);
                        w.caret = keep;
                        action = Some("change");
                    }
                    ("ArrowLeft" | "Left", _, _) => w.caret = caret.saturating_sub(1),
                    ("ArrowRight" | "Right", _, _) => w.caret = (caret + 1).min(graphemes.len()),
                    ("Home", _, _) => w.caret = 0,
                    ("End", _, _) => w.caret = graphemes.len(),
                    ("Backspace", _, _) if caret > 0 => {
                        graphemes.remove(caret - 1);
                        *value = graphemes.concat();
                        w.caret -= 1;
                        action = Some("change");
                    }
                    ("Delete", _, _) if caret < graphemes.len() => {
                        graphemes.remove(caret);
                        *value = graphemes.concat();
                        action = Some("change");
                    }
                    ("Enter", _, _) => {
                        w.committed = value.clone();
                        action = Some("commit");
                    }
                    _ => {}
                }
            }
            WidgetKind::ListView { selected, .. } if key == "ArrowDown" || key == "Down" => {
                *selected = selected.saturating_add(1)
            }
            WidgetKind::ListView { selected, .. } if key == "ArrowUp" || key == "Up" => {
                *selected = selected.saturating_sub(1)
            }
            WidgetKind::Tabs { active, items }
                if !items.is_empty()
                    && (key == "ArrowRight"
                        || key == "Right"
                        || key == "ArrowLeft"
                        || key == "Left") =>
            {
                *active = if key.ends_with("Right") {
                    (*active + 1) % items.len()
                } else {
                    active.saturating_sub(1)
                };
                action = Some("change");
            }
            WidgetKind::ContextMenu {
                items,
                selected,
                open,
            } => {
                let eligible = |index: usize| {
                    items.get(index).is_some_and(|item| {
                        !matches!(
                            item.kind,
                            crate::widget::MenuItemKind::Disabled
                                | crate::widget::MenuItemKind::Header
                                | crate::widget::MenuItemKind::Separator
                        )
                    })
                };
                match key {
                    "Escape" => *open = false,
                    "ArrowDown" | "Down" | "ArrowUp" | "Up" if *open => {
                        let direction = if key.ends_with("Down") {
                            1isize
                        } else {
                            -1isize
                        };
                        let mut index = *selected as isize;
                        for _ in 0..items.len() {
                            index = (index + direction).rem_euclid(items.len().max(1) as isize);
                            if eligible(index as usize) {
                                *selected = index as usize;
                                break;
                            }
                        }
                    }
                    "Enter" if *open && eligible(*selected) => {
                        if let Some(item) = items.get_mut(*selected) {
                            match &mut item.kind {
                                crate::widget::MenuItemKind::Check { checked } => {
                                    *checked = !*checked
                                }
                                crate::widget::MenuItemKind::Radio { selected } => *selected = true,
                                crate::widget::MenuItemKind::Submenu => {}
                                _ => *open = false,
                            }
                        }
                        self.actions.push(Action {
                            target: id.0,
                            name: "activate".to_owned(),
                        });
                    }
                    _ => {}
                }
            }
            WidgetKind::Dropdown {
                open,
                selected,
                items,
            }
            | WidgetKind::Menu {
                open,
                selected,
                items,
            } => match key {
                "Escape" => *open = false,
                "Enter" if *open => {
                    *open = false;
                    action = Some("activate");
                }
                "ArrowDown" | "Down" if *open && !items.is_empty() => {
                    *selected = (*selected + 1).min(items.len() - 1)
                }
                _ => {}
            },
            _ => {}
        }
        w.dirty = true;
        self.dirty = true;
        if let Some(name) = action {
            self.action(id, name);
        }
    }
    fn text_event(&mut self, id: WidgetId, event: TextEvent) {
        let Some(w) = self.widgets.get_mut(&id) else {
            return;
        };
        if let WidgetKind::TextInput(value) = &mut w.kind {
            match event {
                TextEvent::Commit(text) | TextEvent::Paste(text) => {
                    let indices: Vec<usize> = value
                        .grapheme_indices(true)
                        .map(|(index, _)| index)
                        .collect();
                    let at = w.caret.min(indices.len());
                    let (start, end) = w.selection.take().map_or((at, at), |(a, b)| {
                        (a.min(b).min(indices.len()), a.max(b).min(indices.len()))
                    });
                    let start_byte = indices.get(start).copied().unwrap_or(value.len());
                    let end_byte = indices.get(end).copied().unwrap_or(value.len());
                    value.replace_range(start_byte..end_byte, &text);
                    w.caret = value[..start_byte + text.len()].graphemes(true).count();
                    self.actions.push(Action {
                        target: id.0,
                        name: "change".to_owned(),
                    });
                }
                TextEvent::Selection { start, end } => w.selection = Some((start, end)),
                TextEvent::Caret(caret) => w.caret = caret.min(value.graphemes(true).count()),
                _ => {}
            }
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn paint(&mut self, style: &ThemeStyle) -> DrawList {
        let mut list = DrawList::default();
        if self.dirty {
            for id in &self.order {
                if let Some(w) = self.widgets.get_mut(id) {
                    w.paint(style, &mut list);
                    w.dirty = false;
                }
            }
            self.dirty = false;
        }
        list
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
}
