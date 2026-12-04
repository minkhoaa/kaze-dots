use std::collections::HashSet;

use super::layout::{Axis, Point, Rect};
use super::tokens::{ColorSpec, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitShape {
    Rect(Rect),
    Circle { center: Point, radius: f32 },
}

impl HitShape {
    pub fn bounds(self) -> Rect {
        match self {
            Self::Rect(rect) => rect,
            Self::Circle { center, radius } => {
                let radius = radius.max(0.0);
                Rect {
                    x: center.x - radius,
                    y: center.y - radius,
                    width: 2.0 * radius,
                    height: 2.0 * radius,
                }
            }
        }
    }

    pub fn contains(self, point: Point) -> bool {
        match self {
            Self::Rect(rect) => rect.contains(point),
            Self::Circle { center, radius } => {
                let x = point.x - center.x;
                let y = point.y - center.y;
                radius > 0.0 && x * x + y * y <= radius * radius
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitEntry {
    pub id: String,
    pub parent: Option<String>,
    pub shape: HitShape,
    pub clip: Option<HitShape>,
    pub enabled: bool,
    pub pointer_events: bool,
    pub tab_stop: bool,
    pub touch_scroll_axis: Option<Axis>,
}

impl HitEntry {
    pub fn new(id: impl Into<String>, shape: HitShape) -> Self {
        Self {
            id: id.into(),
            parent: None,
            shape,
            clip: None,
            enabled: true,
            pointer_events: true,
            tab_stop: false,
            touch_scroll_axis: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
    Other(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerSource {
    Mouse,
    Touch(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitEvent {
    Enter {
        position: Point,
    },
    Leave,
    Press {
        position: Point,
        button: PointerButton,
        source: PointerSource,
    },
    Motion {
        position: Point,
        source: PointerSource,
    },
    Release {
        position: Point,
        button: PointerButton,
        source: PointerSource,
        activated: bool,
    },
    Cancel {
        source: PointerSource,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DispatchEvent {
    pub target: String,
    pub event: HitEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollInput {
    pub axis: Axis,
    pub pixels: f32,
    pub detents: f32,
    pub finger: bool,
}

#[derive(Clone, Debug)]
struct Capture {
    target: String,
    button: PointerButton,
}

#[derive(Clone, Debug)]
struct TouchCapture {
    contact: u32,
    origin: Point,
    target: String,
    scroll_candidates: Vec<(String, Axis)>,
    scrolling: bool,
}

#[derive(Default)]
pub struct InputDispatcher {
    entries: Vec<HitEntry>,
    pointer: Option<Point>,
    hover: Option<String>,
    capture: Option<Capture>,
    touch: Option<TouchCapture>,
    pub focus: FocusRingState,
}

fn emit(events: &mut Vec<DispatchEvent>, target: impl Into<String>, event: HitEvent) {
    events.push(DispatchEvent {
        target: target.into(),
        event,
    });
}

impl InputDispatcher {
    pub fn entries(&self) -> &[HitEntry] {
        &self.entries
    }
    pub fn hovered(&self) -> Option<&str> {
        self.hover.as_deref()
    }
    pub fn captured(&self) -> Option<&str> {
        self.capture.as_ref().map(|capture| capture.target.as_str())
    }

    pub fn set_entries(&mut self, entries: Vec<HitEntry>) -> Vec<DispatchEvent> {
        self.entries = entries;
        let mut events = Vec::new();
        let cancel_capture = self
            .capture
            .as_ref()
            .is_some_and(|capture| !self.pointer_enabled(&capture.target));
        if let Some(capture) = self.capture.take_if(|_| cancel_capture) {
            emit(
                &mut events,
                capture.target,
                HitEvent::Cancel {
                    source: PointerSource::Mouse,
                },
            );
        }
        let cancel_touch = self
            .touch
            .as_ref()
            .is_some_and(|touch| !self.pointer_enabled(&touch.target));
        if let Some(touch) = self.touch.take_if(|_| cancel_touch) {
            emit(
                &mut events,
                touch.target,
                HitEvent::Cancel {
                    source: PointerSource::Touch(touch.contact),
                },
            );
        }
        if self
            .focus
            .focused()
            .is_some_and(|id| !self.entry(id).is_some_and(|entry| entry.enabled))
        {
            self.focus.clear();
        }
        if let Some(position) = self.pointer {
            self.update_hover(position, &mut events);
        }
        events
    }

    fn entry(&self, id: &str) -> Option<&HitEntry> {
        self.entries.iter().rev().find(|entry| entry.id == id)
    }

    fn pointer_enabled(&self, id: &str) -> bool {
        self.entry(id)
            .is_some_and(|entry| entry.enabled && entry.pointer_events)
    }

    fn ancestry<'a>(&'a self, entry: &'a HitEntry) -> impl Iterator<Item = &'a HitEntry> + 'a {
        std::iter::successors(Some(entry), |entry| {
            entry
                .parent
                .as_deref()
                .and_then(|parent| self.entry(parent))
        })
        .take(self.entries.len())
    }

    fn hits(&self, point: Point) -> impl Iterator<Item = &HitEntry> {
        self.entries.iter().rev().filter(move |entry| {
            entry.enabled
                && entry.pointer_events
                && entry.shape.contains(point)
                && self
                    .ancestry(entry)
                    .all(|ancestor| ancestor.clip.is_none_or(|clip| clip.contains(point)))
        })
    }

    pub fn hit_test(&self, point: Point) -> Option<&str> {
        self.hits(point).next().map(|entry| entry.id.as_str())
    }

    fn update_hover(&mut self, position: Point, events: &mut Vec<DispatchEvent>) {
        self.pointer = Some(position);
        let current = self.hit_test(position);
        if self.hover.as_deref() != current {
            let current = current.map(str::to_owned);
            if let Some(old) = self.hover.take() {
                emit(events, old, HitEvent::Leave);
            }
            if let Some(new) = current.as_deref() {
                emit(events, new, HitEvent::Enter { position });
            }
            self.hover = current;
        }
    }

    pub fn pointer_move(&mut self, position: Point) -> Vec<DispatchEvent> {
        let mut events = Vec::new();
        self.update_hover(position, &mut events);
        if let Some(target) = self.captured().or(self.hovered()) {
            emit(
                &mut events,
                target,
                HitEvent::Motion {
                    position,
                    source: PointerSource::Mouse,
                },
            );
        }
        events
    }

    pub fn pointer_press(&mut self, position: Point, button: PointerButton) -> Vec<DispatchEvent> {
        let mut events = Vec::new();
        self.update_hover(position, &mut events);
        if let Some(target) = self
            .hover
            .as_ref()
            .filter(|_| self.capture.is_none())
            .cloned()
        {
            emit(
                &mut events,
                target.as_str(),
                HitEvent::Press {
                    position,
                    button,
                    source: PointerSource::Mouse,
                },
            );
            if button == PointerButton::Primary {
                self.pointer_focus(&target);
            }
            self.capture = Some(Capture { target, button });
        } else {
            self.focus.pointer_used();
        }
        events
    }

    fn pointer_focus(&mut self, target: &str) {
        self.focus.pointer_used();
        if self.entry(target).is_some_and(|entry| entry.tab_stop) {
            self.focus.set(target, FocusOrigin::Pointer);
        }
    }

    pub fn pointer_release(
        &mut self,
        position: Point,
        button: PointerButton,
    ) -> Vec<DispatchEvent> {
        let mut events = Vec::new();
        self.update_hover(position, &mut events);
        if let Some(capture) = self.capture.take_if(|capture| capture.button == button) {
            let activated = self.hovered() == Some(capture.target.as_str());
            emit(
                &mut events,
                capture.target,
                HitEvent::Release {
                    position,
                    button,
                    source: PointerSource::Mouse,
                    activated,
                },
            );
        }
        events
    }

    pub fn pointer_leave(&mut self) -> Vec<DispatchEvent> {
        self.pointer = None;
        let mut events = Vec::new();
        if let Some(target) = self.hover.take() {
            emit(&mut events, target, HitEvent::Leave);
        }
        events
    }

    pub fn cancel_pointer(&mut self) -> Vec<DispatchEvent> {
        let mut events = self.pointer_leave();
        if let Some(capture) = self.capture.take() {
            emit(
                &mut events,
                capture.target,
                HitEvent::Cancel {
                    source: PointerSource::Mouse,
                },
            );
        }
        events
    }

    pub fn dispatch_scroll(
        &self,
        position: Point,
        input: ScrollInput,
        mut handle: impl FnMut(&str, ScrollInput) -> bool,
    ) -> bool {
        let mut seen = HashSet::new();
        for hit in self.hits(position) {
            for entry in self.ancestry(hit) {
                if entry.enabled && seen.insert(entry.id.as_str()) && handle(&entry.id, input) {
                    return true;
                }
            }
        }
        false
    }

    pub fn touch_down(&mut self, contact: u32, position: Point) -> Vec<DispatchEvent> {
        if self.touch.is_some() {
            return Vec::new();
        }
        let Some(hit) = self.hits(position).next() else {
            return Vec::new();
        };
        let target = hit.id.clone();
        let mut scroll_candidates = Vec::new();
        let mut seen = HashSet::new();
        for hit in self.hits(position) {
            for entry in self.ancestry(hit) {
                let Some(axis) = entry.touch_scroll_axis else {
                    continue;
                };
                if self.pointer_enabled(&entry.id)
                    && seen.insert(entry.id.as_str())
                    && entry.shape.contains(position)
                {
                    scroll_candidates.push((entry.id.clone(), axis));
                }
            }
        }
        self.pointer_focus(&target);
        self.touch = Some(TouchCapture {
            contact,
            origin: position,
            target: target.clone(),
            scroll_candidates,
            scrolling: false,
        });
        vec![DispatchEvent {
            target,
            event: HitEvent::Press {
                position,
                button: PointerButton::Primary,
                source: PointerSource::Touch(contact),
            },
        }]
    }

    pub fn touch_move(&mut self, contact: u32, position: Point) -> Vec<DispatchEvent> {
        if !self
            .touch
            .as_ref()
            .is_some_and(|touch| touch.contact == contact)
        {
            return Vec::new();
        }
        let Some(mut touch) = self.touch.take() else {
            return Vec::new();
        };
        let source = PointerSource::Touch(contact);
        let mut events = Vec::new();
        if !touch.scrolling {
            let dx = (position.x - touch.origin.x).abs();
            let dy = (position.y - touch.origin.y).abs();
            let axis = if dx > dy {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            let candidate = if dx.max(dy) >= Style::TOUCH_TAKEOVER_THRESHOLD {
                touch.scroll_candidates.iter().find(|(id, candidate_axis)| {
                    *candidate_axis == axis
                        && self.pointer_enabled(id)
                        && self
                            .entry(id)
                            .is_some_and(|entry| entry.touch_scroll_axis == Some(axis))
                })
            } else {
                None
            };
            if let Some((target, _)) = candidate {
                touch.scrolling = true;
                if touch.target != *target {
                    emit(&mut events, touch.target, HitEvent::Cancel { source });
                    touch.target = target.clone();
                    emit(
                        &mut events,
                        touch.target.as_str(),
                        HitEvent::Press {
                            position: touch.origin,
                            button: PointerButton::Primary,
                            source,
                        },
                    );
                }
            }
        }
        emit(
            &mut events,
            touch.target.as_str(),
            HitEvent::Motion { position, source },
        );
        self.touch = Some(touch);
        events
    }

    pub fn touch_up(&mut self, contact: u32, position: Point) -> Vec<DispatchEvent> {
        if !self
            .touch
            .as_ref()
            .is_some_and(|touch| touch.contact == contact)
        {
            return Vec::new();
        }
        let Some(touch) = self.touch.take() else {
            return Vec::new();
        };
        let activated = !touch.scrolling && self.hit_test(position) == Some(touch.target.as_str());
        vec![DispatchEvent {
            target: touch.target,
            event: HitEvent::Release {
                position,
                button: PointerButton::Primary,
                source: PointerSource::Touch(contact),
                activated,
            },
        }]
    }

    pub fn cancel_touch(&mut self) -> Vec<DispatchEvent> {
        self.touch.take().map_or_else(Vec::new, |touch| {
            vec![DispatchEvent {
                target: touch.target,
                event: HitEvent::Cancel {
                    source: PointerSource::Touch(touch.contact),
                },
            }]
        })
    }

    pub fn tab(&mut self, reverse: bool, wrap: bool) -> Option<&str> {
        let stops: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.enabled && entry.tab_stop)
            .map(|entry| entry.id.as_str())
            .collect();
        let last = stops.len().checked_sub(1)?;
        let current = self
            .focus
            .focused()
            .and_then(|id| stops.iter().position(|candidate| *candidate == id));
        let index = match (current, reverse) {
            (None, false) => 0,
            (None, true) => last,
            (Some(index), false) if index < last => index + 1,
            (Some(index), true) if index > 0 => index - 1,
            (_, false) if wrap => 0,
            (_, true) if wrap => last,
            _ => return None,
        };
        self.focus.set(stops[index], FocusOrigin::Keyboard);
        self.focus.focused()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusOrigin {
    Pointer,
    Keyboard,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusRingState {
    focused: Option<String>,
    keyboard: bool,
    hint: Option<String>,
}

impl FocusRingState {
    pub const WIDTH: f32 = Style::FOCUS_RING_WIDTH;
    pub const COLOR: ColorSpec = ColorSpec::FOCUS_RING;

    pub fn focused(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    pub fn set(&mut self, target: impl Into<String>, origin: FocusOrigin) {
        let target = target.into();
        if self.focused.as_deref() != Some(target.as_str()) {
            self.hint = None;
        }
        self.keyboard = origin == FocusOrigin::Keyboard;
        self.focused = Some(target);
    }

    pub fn set_roving_hint(&mut self, target: Option<&str>) {
        self.hint = target.map(str::to_owned);
    }

    pub fn keyboard_used(&mut self) {
        self.keyboard = true;
    }
    pub fn pointer_used(&mut self) {
        self.keyboard = false;
    }

    pub fn visible_for(&self, target: &str) -> bool {
        self.keyboard
            && self.focused.is_some()
            && self.hint.as_deref().or(self.focused()) == Some(target)
    }

    pub fn clear(&mut self) {
        self.focused = None;
        self.hint = None;
        self.keyboard = false;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavKey {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Activate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NavOutcome {
    pub index: usize,
    pub activate: bool,
    pub scroll_into_view: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct RovingListNav {
    pub axis: Axis,
    pub wrap: bool,
    pub follow_focus: bool,
    pub page_size: usize,
    index: Option<usize>,
}

impl Default for RovingListNav {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            wrap: false,
            follow_focus: false,
            page_size: 1,
            index: None,
        }
    }
}

impl RovingListNav {
    pub fn index(&self) -> Option<usize> {
        self.index
    }

    pub fn sync_selection(&mut self, selected: Option<usize>, navigable: &[bool]) -> Option<usize> {
        self.index = selected
            .filter(|index| navigable.get(*index).copied() == Some(true))
            .or_else(|| navigable.iter().position(|&item| item));
        self.index
    }

    pub fn clear(&mut self) {
        self.index = None;
    }

    pub fn handle_key(&mut self, key: NavKey, navigable: &[bool]) -> Option<NavOutcome> {
        let first = navigable.iter().position(|&item| item)?;
        let last = navigable.iter().rposition(|&item| item)?;
        let current = self
            .index
            .filter(|&index| navigable.get(index).copied() == Some(true));
        let index = match key {
            NavKey::Home => first,
            NavKey::End => last,
            NavKey::Activate if !self.follow_focus => {
                return current.map(|index| NavOutcome {
                    index,
                    activate: true,
                    scroll_into_view: false,
                });
            }
            _ => {
                let (forward, steps) = match (self.axis, key) {
                    (Axis::Vertical, NavKey::Up) | (Axis::Horizontal, NavKey::Left) => (false, 1),
                    (Axis::Vertical, NavKey::Down) | (Axis::Horizontal, NavKey::Right) => (true, 1),
                    (_, NavKey::PageUp) => (false, self.page_size.max(1)),
                    (_, NavKey::PageDown) => (true, self.page_size.max(1)),
                    _ => return None,
                };
                if let Some(current) = current {
                    let before = &navigable[..current];
                    let after = &navigable[current + 1..];
                    let count = navigable.iter().filter(|&&item| item).count();
                    let rank = before.iter().filter(|&&item| item).count();
                    let target_rank = if self.wrap {
                        let steps = steps % count;
                        if forward {
                            (rank + steps) % count
                        } else {
                            (rank + count - steps) % count
                        }
                    } else if forward {
                        let available = after.iter().filter(|&&item| item).count();
                        if available == 0 {
                            return None;
                        }
                        rank + steps.min(available)
                    } else {
                        if rank == 0 {
                            return None;
                        }
                        rank.saturating_sub(steps)
                    };
                    navigable
                        .iter()
                        .enumerate()
                        .filter(|&(_, &item)| item)
                        .nth(target_rank)?
                        .0
                } else if forward {
                    first
                } else {
                    last
                }
            }
        };
        self.index = Some(index);
        Some(NavOutcome {
            index,
            activate: self.follow_focus,
            scroll_into_view: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Point {
        Point { x, y }
    }
    fn rect(x: f32, y: f32, width: f32, height: f32) -> HitShape {
        HitShape::Rect(Rect {
            x,
            y,
            width,
            height,
        })
    }

    #[test]
    fn capture_keeps_motion_and_only_activates_on_same_target() {
        let mut input = InputDispatcher::default();
        input.set_entries(vec![
            HitEntry::new("a", rect(0.0, 0.0, 20.0, 20.0)),
            HitEntry::new("b", rect(20.0, 0.0, 20.0, 20.0)),
        ]);
        let button = PointerButton::Primary;
        let a = point(5.0, 5.0);
        let b = point(20.0, 5.0);
        let press = input.pointer_press(a, button);
        assert_eq!(press.len(), 2);
        assert_eq!(input.captured(), Some("a"));
        let events = input.pointer_move(b);
        assert_eq!(
            events
                .iter()
                .map(|event| event.target.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "a"]
        );
        assert_eq!(events[0].event, HitEvent::Leave);
        assert_eq!(events[1].event, HitEvent::Enter { position: b });
        assert!(input
            .pointer_release(b, PointerButton::Secondary)
            .is_empty());
        let release = input.pointer_release(b, button);
        assert_eq!(release[0].target, "a");
        assert!(matches!(
            release[0].event,
            HitEvent::Release {
                activated: false,
                ..
            }
        ));
        input.pointer_press(b, button);
        assert!(matches!(
            input.pointer_release(b, button)[0].event,
            HitEvent::Release {
                activated: true,
                ..
            }
        ));
        assert_eq!(input.captured(), None);
    }

    #[test]
    fn clip_circle_and_capture_cancel_after_tree_change() {
        let mut input = InputDispatcher::default();
        let mut area = HitEntry::new("parent", rect(0.0, 0.0, 20.0, 20.0));
        area.clip = Some(rect(0.0, 0.0, 10.0, 20.0));
        let mut child = HitEntry::new(
            "child",
            HitShape::Circle {
                center: point(9.0, 10.0),
                radius: 5.0,
            },
        );
        child.parent = Some("parent".into());
        input.set_entries(vec![area.clone(), child]);
        assert_eq!(input.hit_test(point(5.0, 6.0)), Some("parent"));
        assert_eq!(input.hit_test(point(10.0, 10.0)), None);
        input.pointer_press(point(9.0, 10.0), PointerButton::Primary);
        let events = input.set_entries(vec![area]);
        assert_eq!(events[0].target, "child");
        assert_eq!(
            events[0].event,
            HitEvent::Cancel {
                source: PointerSource::Mouse
            }
        );
        assert_eq!(events[1].event, HitEvent::Leave);
        assert_eq!(input.hovered(), Some("parent"));
        assert_eq!(input.captured(), None);
    }

    #[test]
    fn scroll_bubbles_then_tries_lower_hits_and_stops_on_consumption() {
        let mut input = InputDispatcher::default();
        let shape = rect(0.0, 0.0, 20.0, 20.0);
        let mut viewport = HitEntry::new("viewport", shape);
        viewport.pointer_events = false;
        let mut child = HitEntry::new("child", shape);
        child.parent = Some("viewport".into());
        input.set_entries(vec![HitEntry::new("background", shape), viewport, child]);
        let mut tried = Vec::new();
        assert!(input.dispatch_scroll(
            point(2.0, 8.0),
            ScrollInput {
                axis: Axis::Vertical,
                pixels: 0.0,
                detents: 1.0,
                finger: false
            },
            |id, _| {
                tried.push(id.to_owned());
                id == "background"
            }
        ));
        assert_eq!(tried, ["child", "viewport", "background"]);
    }

    #[test]
    fn touch_takeover_cancels_old_press_at_eight_px_on_scroll_axis() {
        let mut input = InputDispatcher::default();
        let shape = rect(0.0, 0.0, 50.0, 100.0);
        let mut viewport = HitEntry::new("viewport", shape);
        viewport.touch_scroll_axis = Some(Axis::Vertical);
        let mut child = HitEntry::new("child", shape);
        child.parent = Some("viewport".into());
        input.set_entries(vec![viewport, child]);
        let start = point(5.0, 5.0);
        assert_eq!(input.touch_down(1, start)[0].target, "child");
        assert_eq!(input.touch_move(1, point(20.0, 6.0))[0].target, "child");
        assert_eq!(input.touch_move(1, point(5.0, 12.9))[0].target, "child");
        let takeover = input.touch_move(1, point(5.0, 13.0));
        assert_eq!(
            takeover[0].event,
            HitEvent::Cancel {
                source: PointerSource::Touch(1)
            }
        );
        assert_eq!(takeover[1].target, "viewport");
        assert!(matches!(takeover[1].event, HitEvent::Press { position, .. } if position == start));
        assert_eq!(takeover[2].target, "viewport");
        let release = input.touch_up(1, start);
        assert_eq!(release[0].target, "viewport");
        assert!(matches!(
            release[0].event,
            HitEvent::Release {
                activated: false,
                ..
            }
        ));
    }

    #[test]
    fn roving_pages_wrap_and_skip_disabled() {
        let mut nav = RovingListNav {
            page_size: 2,
            ..RovingListNav::default()
        };
        let items = [false, true, false, true, true];
        assert_eq!(nav.sync_selection(Some(2), &items), Some(1));
        assert_eq!(
            nav.handle_key(NavKey::PageDown, &items)
                .map(|result| result.index),
            Some(4)
        );
        assert!(nav.handle_key(NavKey::Down, &items).is_none());
        nav.wrap = true;
        assert_eq!(
            nav.handle_key(NavKey::Down, &items)
                .map(|result| result.index),
            Some(1)
        );
        assert_eq!(
            nav.handle_key(NavKey::PageUp, &items)
                .map(|result| result.index),
            Some(3)
        );
        assert_eq!(
            nav.handle_key(NavKey::End, &items)
                .map(|result| result.index),
            Some(4)
        );
        nav.follow_focus = true;
        assert_eq!(
            nav.handle_key(NavKey::Home, &items),
            Some(NavOutcome {
                index: 1,
                activate: true,
                scroll_into_view: true
            })
        );
    }

    #[test]
    fn keyboard_focus_visible_and_pointer_hides_ring() {
        let mut input = InputDispatcher::default();
        let mut item = HitEntry::new("host", rect(0.0, 0.0, 10.0, 10.0));
        item.tab_stop = true;
        input.set_entries(vec![item]);
        assert_eq!(input.tab(false, true), Some("host"));
        assert!(input.focus.visible_for("host"));
        input.focus.set_roving_hint(Some("child"));
        assert!(input.focus.visible_for("child"));
        assert!(!input.focus.visible_for("host"));
        input.pointer_press(point(1.0, 1.0), PointerButton::Primary);
        assert_eq!(input.focus.focused(), Some("host"));
        assert!(!input.focus.visible_for("child"));
    }
}
