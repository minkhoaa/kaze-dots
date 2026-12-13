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
    cached_paint: HashMap<WidgetId, DrawList>,
    last_style: Option<ThemeStyle>,
    pending_damage: Vec<Rect>,
    last_dirty_rects: Vec<Rect>,
    last_repainted_widgets: usize,
}
fn is_valid_damage_rect(rect: Rect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.0
        && rect.height > 0.0
}
impl UiRoot {
    pub fn new() -> Self {
        Self {
            dirty: true,
            ..Self::default()
        }
    }
    pub fn insert(&mut self, mut widget: Widget) -> WidgetId {
        self.next_id = self.next_id.saturating_add(1);
        let id = WidgetId(self.next_id);
        widget.dirty = true;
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
            if w.rect != rect {
                if is_valid_damage_rect(w.rect) {
                    self.pending_damage.push(w.rect);
                }
                w.rect = rect;
                w.dirty = true;
                self.dirty = true;
            }
        }
    }
    pub fn set_content_extent(&mut self, id: WidgetId, extent: f32) {
        if let Some(w) = self.widgets.get_mut(&id) {
            w.content_extent = if extent.is_finite() {
                extent.max(0.0)
            } else {
                0.0
            };
        }
    }
    pub fn set_password(&mut self, id: WidgetId, password: bool) {
        if let Some(w) = self.widgets.get_mut(&id) {
            if password {
                w.mark_secret();
                self.cached_paint.remove(&id);
            }
            w.password = password;
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn mark_dirty(&mut self, id: WidgetId) {
        if let Some(w) = self.widgets.get_mut(&id) {
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn mark_all_dirty(&mut self) {
        for w in self.widgets.values_mut() {
            w.dirty = true;
        }
        self.dirty = true;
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
        if !x.is_finite() {
            return;
        }
        if let Some(w) = self.widgets.get_mut(&id) {
            if !w.rect.x.is_finite() || !w.rect.width.is_finite() {
                return;
            }
            if let WidgetKind::Slider {
                value,
                min,
                max,
                step,
            } = &mut w.kind
            {
                if !min.is_finite() || !max.is_finite() || *min >= *max {
                    return;
                }
                let ratio = ((x - w.rect.x) / w.rect.width.max(f32::EPSILON)).clamp(0.0, 1.0);
                let min64 = f64::from(*min);
                let max64 = f64::from(*max);
                let raw = min64 + f64::from(ratio) * (max64 - min64);
                let next = if step.is_finite() && *step > 0.0 {
                    let step64 = f64::from(*step);
                    let snapped = min64 + ((raw - min64) / step64).round() * step64;
                    snapped.clamp(min64, max64) as f32
                } else {
                    raw.clamp(min64, max64) as f32
                };
                if next.is_finite() && next != *value {
                    *value = next;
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
                if let Some(prev) = self.pressed.take() {
                    if let Some(w) = self.widgets.get_mut(&prev) {
                        w.pressed = false;
                        w.dragging = false;
                        w.dirty = true;
                        self.dirty = true;
                    }
                }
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
                let mut changed = self.pressed.take().is_some();
                for widget in self.widgets.values_mut() {
                    if widget.hovered || widget.pressed || widget.dragging {
                        widget.hovered = false;
                        widget.pressed = false;
                        widget.dragging = false;
                        widget.dirty = true;
                        changed = true;
                    }
                }
                if changed {
                    self.dirty = true;
                }
            }
            InputEvent::Scroll { position, dy, .. } => {
                if !dy.is_finite() {
                    return;
                }
                if let Some(id) = self.hit_test(position) {
                    if let Some(w) = self.widgets.get_mut(&id) {
                        let max = if w.content_extent.is_finite() && w.rect.height.is_finite() {
                            (w.content_extent.max(0.0) - w.rect.height.max(0.0)).max(0.0)
                        } else {
                            0.0
                        };
                        match &mut w.kind {
                            WidgetKind::ScrollView { offset }
                            | WidgetKind::ListView { offset, .. } => {
                                let base = if offset.is_finite() { *offset } else { 0.0 };
                                let next = base + dy;
                                *offset = if next.is_finite() {
                                    next.clamp(0.0, max)
                                } else if next.is_sign_positive() {
                                    max
                                } else {
                                    0.0
                                };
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
        let secret = w.is_secret();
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
                if min.is_finite() && max.is_finite() && *min < *max {
                    let min64 = f64::from(*min);
                    let max64 = f64::from(*max);
                    let direction = if key.ends_with("Left") { -1.0 } else { 1.0 };
                    let delta = if step.is_finite() && *step > 0.0 {
                        f64::from(*step)
                    } else {
                        (max64 - min64) / 100.0
                    };
                    let base = if value.is_finite() {
                        f64::from(*value)
                    } else {
                        min64
                    };
                    let clamped = (base + direction * delta).clamp(min64, max64) as f32;
                    if clamped.is_finite() && clamped != *value {
                        *value = clamped;
                        action = Some("change");
                    }
                }
            }
            WidgetKind::TextInput(value) => {
                let mut graphemes: Vec<String> = value.graphemes(true).map(str::to_owned).collect();
                let caret = w.caret.min(graphemes.len());
                let mut selection_deleted = false;
                if let Some((start, end)) = w.selection.take() {
                    if key == "Backspace" || key == "Delete" {
                        let lo = start.min(end).min(graphemes.len());
                        let hi = start.max(end).min(graphemes.len());
                        for mut removed in graphemes.drain(lo..hi) {
                            if secret {
                                crate::zeroize_string(&mut removed);
                            }
                        }
                        let mut next = graphemes.concat();
                        if secret {
                            crate::zeroize_string(value);
                            value.push_str(&next);
                            crate::zeroize_string(&mut next);
                        } else {
                            *value = next;
                        }
                        w.caret = lo;
                        action = Some("change");
                        selection_deleted = true;
                    } else {
                        w.selection = Some((start, end));
                    }
                }
                match (key, control, alt) {
                    ("a", true, false) => w.selection = Some((0, graphemes.len())),
                    ("e", true, false) => {
                        w.selection = None;
                        w.caret = graphemes.len();
                    }
                    ("b", true, false) => {
                        w.selection = None;
                        w.caret = caret.saturating_sub(1);
                    }
                    ("f", true, false) => {
                        w.selection = None;
                        w.caret = (caret + 1).min(graphemes.len());
                    }
                    ("u", true, false) => {
                        w.selection = None;
                        if secret {
                            crate::zeroize_string(value);
                        } else {
                            value.clear();
                        }
                        w.caret = 0;
                        action = Some("change");
                    }
                    ("k", true, false) => {
                        w.selection = None;
                        let byte = value
                            .grapheme_indices(true)
                            .nth(caret)
                            .map(|(i, _)| i)
                            .unwrap_or(value.len());
                        if secret {
                            let mut kept = value[..byte].to_owned();
                            crate::zeroize_string(value);
                            value.push_str(&kept);
                            crate::zeroize_string(&mut kept);
                        } else {
                            value.truncate(byte);
                        }
                        w.caret = caret;
                        action = Some("change");
                    }
                    ("w", true, false) => {
                        w.selection = None;
                        if caret > 0 {
                            let start_byte = value
                                .grapheme_indices(true)
                                .nth(caret - 1)
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            let end_byte = value
                                .grapheme_indices(true)
                                .nth(caret)
                                .map(|(i, _)| i)
                                .unwrap_or(value.len());
                            if secret {
                                let mut kept =
                                    String::with_capacity(start_byte + (value.len() - end_byte));
                                kept.push_str(&value[..start_byte]);
                                kept.push_str(&value[end_byte..]);
                                crate::zeroize_string(value);
                                value.push_str(&kept);
                                crate::zeroize_string(&mut kept);
                            } else {
                                value.drain(start_byte..end_byte);
                            }
                            w.caret = caret - 1;
                            action = Some("change");
                        } else {
                            w.caret = 0;
                        }
                    }
                    ("ArrowLeft" | "Left", _, _) => {
                        w.selection = None;
                        w.caret = caret.saturating_sub(1);
                    }
                    ("ArrowRight" | "Right", _, _) => {
                        w.selection = None;
                        w.caret = (caret + 1).min(graphemes.len());
                    }
                    ("Home", _, _) => {
                        w.selection = None;
                        w.caret = 0;
                    }
                    ("End", _, _) => {
                        w.selection = None;
                        w.caret = graphemes.len();
                    }
                    ("Backspace", _, _) if !selection_deleted => {
                        w.selection = None;
                        if caret > 0 {
                            let mut removed = graphemes.remove(caret - 1);
                            if secret {
                                crate::zeroize_string(&mut removed);
                            }
                            let mut next = graphemes.concat();
                            if secret {
                                crate::zeroize_string(value);
                                value.push_str(&next);
                                crate::zeroize_string(&mut next);
                            } else {
                                *value = next;
                            }
                            w.caret = caret - 1;
                            action = Some("change");
                        } else {
                            w.caret = 0;
                        }
                    }
                    ("Delete", _, _) if !selection_deleted => {
                        w.selection = None;
                        if caret < graphemes.len() {
                            let mut removed = graphemes.remove(caret);
                            if secret {
                                crate::zeroize_string(&mut removed);
                            }
                            let mut next = graphemes.concat();
                            if secret {
                                crate::zeroize_string(value);
                                value.push_str(&next);
                                crate::zeroize_string(&mut next);
                            } else {
                                *value = next;
                            }
                            w.caret = caret;
                            action = Some("change");
                        } else {
                            w.caret = caret;
                        }
                    }
                    ("Enter", _, _) => {
                        w.selection = None;
                        if secret {
                            crate::zeroize_string(&mut w.committed);
                            w.committed.push_str(value);
                        } else {
                            w.committed = value.clone();
                        }
                        action = Some("commit");
                    }
                    _ => {}
                }
                if secret {
                    for g in &mut graphemes {
                        crate::zeroize_string(g);
                    }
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
                let cur = (*active).min(items.len() - 1);
                *active = if key.ends_with("Right") {
                    (cur + 1) % items.len()
                } else {
                    cur.saturating_sub(1)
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
                    "ArrowDown" | "Down" | "ArrowUp" | "Up" if *open && !items.is_empty() => {
                        let down = key.ends_with("Down");
                        let len = items.len();
                        let mut index = (*selected).min(len - 1);
                        for _ in 0..len {
                            index = if down {
                                (index + 1) % len
                            } else {
                                index.checked_sub(1).unwrap_or(len - 1)
                            };
                            if eligible(index) {
                                *selected = index;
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
                    *selected = selected.saturating_add(1).min(items.len() - 1)
                }
                "ArrowUp" | "Up" if *open && !items.is_empty() => {
                    *selected = (*selected).min(items.len() - 1).saturating_sub(1)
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
        let secret = w.is_secret();
        if let WidgetKind::TextInput(value) = &mut w.kind {
            match event {
                TextEvent::Commit(mut text) | TextEvent::Paste(mut text) => {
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
                    let inserted_len = text.len();
                    if secret {
                        let mut next = String::with_capacity(
                            start_byte + inserted_len + (value.len() - end_byte),
                        );
                        next.push_str(&value[..start_byte]);
                        next.push_str(&text);
                        next.push_str(&value[end_byte..]);
                        crate::zeroize_string(&mut text);
                        crate::zeroize_string(value);
                        value.push_str(&next);
                        crate::zeroize_string(&mut next);
                    } else {
                        value.replace_range(start_byte..end_byte, &text);
                    }
                    w.caret = value[..start_byte + inserted_len].graphemes(true).count();
                    self.actions.push(Action {
                        target: id.0,
                        name: "change".to_owned(),
                    });
                }
                TextEvent::Selection { start, end } => w.selection = Some((start, end)),
                TextEvent::Caret(caret) => {
                    w.selection = None;
                    w.caret = caret.min(value.graphemes(true).count());
                }
                _ => {}
            }
            w.dirty = true;
            self.dirty = true;
        }
    }
    pub fn paint(&mut self, style: &ThemeStyle) -> DrawList {
        let mut list = DrawList::default();
        self.last_dirty_rects.clear();
        self.last_repainted_widgets = 0;
        let style_changed = self.last_style.as_ref() != Some(style);
        if !self.dirty && !style_changed && self.pending_damage.is_empty() {
            return list;
        }
        if style_changed {
            self.cached_paint.clear();
        }
        self.last_dirty_rects.append(&mut self.pending_damage);
        for id in &self.order {
            if let Some(w) = self.widgets.get_mut(id) {
                let was_dirty = w.dirty;
                let secret = w.is_secret();
                if secret {
                    self.cached_paint.remove(id);
                    w.paint(style, &mut list);
                    w.dirty = false;
                    self.last_repainted_widgets += 1;
                    if (style_changed || was_dirty) && is_valid_damage_rect(w.rect) {
                        self.last_dirty_rects.push(w.rect);
                    }
                } else if style_changed || was_dirty || !self.cached_paint.contains_key(id) {
                    let mut widget_list = DrawList::default();
                    w.paint(style, &mut widget_list);
                    w.dirty = false;
                    self.last_repainted_widgets += 1;
                    if is_valid_damage_rect(w.rect) {
                        self.last_dirty_rects.push(w.rect);
                    }
                    list.commands.extend(widget_list.commands.iter().cloned());
                    list.hit_regions
                        .extend(widget_list.hit_regions.iter().cloned());
                    self.cached_paint.insert(*id, widget_list);
                } else if let Some(cached) = self.cached_paint.get(id) {
                    list.commands.extend(cached.commands.iter().cloned());
                    list.hit_regions.extend(cached.hit_regions.iter().cloned());
                }
            }
        }
        self.last_style = Some(style.clone());
        self.dirty = false;
        list
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
    pub fn last_dirty_rects(&self) -> &[Rect] {
        &self.last_dirty_rects
    }
    pub fn last_repainted_widgets(&self) -> usize {
        self.last_repainted_widgets
    }
}

#[cfg(test)]
mod password_widget_tests {
    use super::UiRoot;
    use crate::{
        controls,
        geometry::{Point, Rect},
        input::{InputEvent, Modifiers, TextEvent},
        widget::WidgetKind,
    };

    #[test]
    fn password_widget_zeroizes_on_edit_and_clear_and_redacts_debug() {
        let mut root = UiRoot::new();
        let id = root.insert(controls::text_input(""));
        root.set_rect(
            id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 30.0,
            },
        );
        root.set_password(id, true);
        root.dispatch_input(InputEvent::Press {
            position: Point { x: 4.0, y: 4.0 },
            button: 1,
        });
        root.dispatch_input(InputEvent::TextInput(TextEvent::Commit(
            "secret-pass-42".to_owned(),
        )));

        let dbg = format!("{:?}", root.widget(id).expect("password widget"));
        assert!(!dbg.contains("secret-pass-42"));
        assert!(dbg.contains("[REDACTED]"));

        root.dispatch_input(InputEvent::KeyPress {
            key: "Backspace".to_owned(),
            modifiers: Modifiers::default(),
        });
        {
            let w = root.widgets.get_mut(&id).expect("widget");
            if let WidgetKind::TextInput(ref mut value) = w.kind {
                assert_eq!(value, "secret-pass-4");
                let vec = unsafe { value.as_mut_vec() };
                for slot in vec.spare_capacity_mut() {
                    assert_eq!(unsafe { slot.assume_init_read() }, 0);
                }
            } else {
                panic!("expected text input");
            }
        }

        root.set_password(id, false);
        let unmasked_dbg = format!("{:?}", root.widget(id).expect("password widget"));
        assert!(!unmasked_dbg.contains("secret-pass-4"));
        assert!(unmasked_dbg.contains("[REDACTED]"));

        root.dispatch_input(InputEvent::KeyPress {
            key: "a".to_owned(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        root.dispatch_input(InputEvent::KeyPress {
            key: "Backspace".to_owned(),
            modifiers: Modifiers::default(),
        });
        {
            let w = root.widgets.get_mut(&id).expect("widget");
            assert_eq!(w.caret, 0);
            if let WidgetKind::TextInput(ref mut value) = w.kind {
                assert!(value.is_empty());
                assert!(value.capacity() >= 14);
                let vec = unsafe { value.as_mut_vec() };
                for slot in vec.spare_capacity_mut() {
                    assert_eq!(unsafe { slot.assume_init_read() }, 0);
                }
            } else {
                panic!("expected text input");
            }
        }

        root.dispatch_input(InputEvent::TextInput(TextEvent::Commit(
            "secret-pass-99".to_owned(),
        )));
        root.dispatch_input(InputEvent::TextInput(TextEvent::Selection {
            start: 11,
            end: 6,
        }));
        root.dispatch_input(InputEvent::KeyPress {
            key: "Delete".to_owned(),
            modifiers: Modifiers::default(),
        });
        {
            let w = root.widgets.get_mut(&id).expect("widget");
            if let WidgetKind::TextInput(ref mut value) = w.kind {
                assert_eq!(value, "secret-99");
                let vec = unsafe { value.as_mut_vec() };
                for slot in vec.spare_capacity_mut() {
                    assert_eq!(unsafe { slot.assume_init_read() }, 0);
                }
            } else {
                panic!("expected text input");
            }
        }

        root.dispatch_input(InputEvent::KeyPress {
            key: "u".to_owned(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        {
            let w = root.widgets.get_mut(&id).expect("widget");
            if let WidgetKind::TextInput(ref mut value) = w.kind {
                assert!(value.is_empty());
                assert!(value.capacity() >= 14);
                let vec = unsafe { value.as_mut_vec() };
                for slot in vec.spare_capacity_mut() {
                    assert_eq!(unsafe { slot.assume_init_read() }, 0);
                }
            } else {
                panic!("expected text input");
            }
        }
    }

    #[test]
    fn password_ctrl_w_deletes_single_grapheme_before_caret_and_zeroizes() {
        let mut root = UiRoot::new();
        let id = root.insert(controls::text_input(""));
        root.set_rect(
            id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 30.0,
            },
        );
        root.set_password(id, true);
        root.dispatch_input(InputEvent::Press {
            position: Point { x: 4.0, y: 4.0 },
            button: 1,
        });
        root.dispatch_input(InputEvent::TextInput(TextEvent::Commit("abcd".to_owned())));
        root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(2)));
        root.dispatch_input(InputEvent::KeyPress {
            key: "w".to_owned(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        {
            let w = root.widgets.get_mut(&id).expect("widget");
            assert_eq!(w.caret, 1);
            assert_eq!(w.selection, None);
            if let WidgetKind::TextInput(ref mut value) = w.kind {
                assert_eq!(value, "acd");
                let vec = unsafe { value.as_mut_vec() };
                for slot in vec.spare_capacity_mut() {
                    assert_eq!(unsafe { slot.assume_init_read() }, 0);
                }
            } else {
                panic!("expected text input");
            }
        }

        root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(0)));
        root.actions.clear();
        root.dispatch_input(InputEvent::KeyPress {
            key: "w".to_owned(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        {
            let w = root.widgets.get(&id).expect("widget");
            assert_eq!(w.caret, 0);
            assert!(matches!(&w.kind, WidgetKind::TextInput(v) if v == "acd"));
        }
        assert!(root.actions.is_empty());

        root.widgets.get_mut(&id).expect("widget").caret = 99;
        root.dispatch_input(InputEvent::KeyPress {
            key: "Backspace".to_owned(),
            modifiers: Modifiers::default(),
        });
        {
            let w = root.widgets.get(&id).expect("widget");
            assert_eq!(w.caret, 2);
            assert!(matches!(&w.kind, WidgetKind::TextInput(v) if v == "ac"));
        }

        root.widgets.get_mut(&id).expect("widget").caret = 99;
        root.dispatch_input(InputEvent::KeyPress {
            key: "Delete".to_owned(),
            modifiers: Modifiers::default(),
        });
        {
            let w = root.widgets.get(&id).expect("widget");
            assert_eq!(w.caret, 2);
            assert!(matches!(&w.kind, WidgetKind::TextInput(v) if v == "ac"));
        }
    }

    #[test]
    fn tabs_and_context_menu_clamp_oob_indices_without_overflow() {
        use crate::widget::{MenuItem, MenuItemKind, Widget};

        let mut root = UiRoot::new();
        let tabs_id = root.insert(Widget::new(WidgetKind::Tabs {
            items: vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()],
            active: usize::MAX,
        }));
        root.set_rect(
            tabs_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 30.0,
            },
        );
        root.focus.set_order(vec![tabs_id.0]);
        root.focus.focus(tabs_id.0);
        root.dispatch_input(InputEvent::KeyPress {
            key: "ArrowRight".to_owned(),
            modifiers: Modifiers::default(),
        });
        assert!(matches!(
            root.widget(tabs_id).map(|w| &w.kind),
            Some(WidgetKind::Tabs { active: 0, .. })
        ));
        if let Some(WidgetKind::Tabs { active, .. }) =
            root.widgets.get_mut(&tabs_id).map(|w| &mut w.kind)
        {
            *active = usize::MAX;
        }
        root.dispatch_input(InputEvent::KeyPress {
            key: "ArrowLeft".to_owned(),
            modifiers: Modifiers::default(),
        });
        assert!(matches!(
            root.widget(tabs_id).map(|w| &w.kind),
            Some(WidgetKind::Tabs { active: 1, .. })
        ));

        let menu_id = root.insert(Widget::new(WidgetKind::ContextMenu {
            items: vec![
                MenuItem {
                    label: "A".to_owned(),
                    kind: MenuItemKind::Action,
                },
                MenuItem {
                    label: "B".to_owned(),
                    kind: MenuItemKind::Action,
                },
                MenuItem {
                    label: "C".to_owned(),
                    kind: MenuItemKind::Action,
                },
            ],
            selected: isize::MAX as usize,
            open: true,
        }));
        root.focus.set_order(vec![menu_id.0]);
        root.focus.focus(menu_id.0);
        root.dispatch_input(InputEvent::KeyPress {
            key: "ArrowDown".to_owned(),
            modifiers: Modifiers::default(),
        });
        assert!(matches!(
            root.widget(menu_id).map(|w| &w.kind),
            Some(WidgetKind::ContextMenu { selected: 0, .. })
        ));
        if let Some(WidgetKind::ContextMenu { selected, .. }) =
            root.widgets.get_mut(&menu_id).map(|w| &mut w.kind)
        {
            *selected = usize::MAX;
        }
        root.dispatch_input(InputEvent::KeyPress {
            key: "ArrowUp".to_owned(),
            modifiers: Modifiers::default(),
        });
        assert!(matches!(
            root.widget(menu_id).map(|w| &w.kind),
            Some(WidgetKind::ContextMenu { selected: 1, .. })
        ));
    }
}
