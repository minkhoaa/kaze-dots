use super::common::{
    child_id, inset, positive_scale, rect, tokens::*, unit, ControlCanvas, ControlState,
    ControlTheme,
};
pub use super::display::AppIconColorization;
use super::display::Label;
use crate::{
    geometry::{Point, Rect, Size},
    palette::ColorRole,
};
use kaze_render::core::styles::Radii;
use kaze_render::scene::graph::{TextAlign, TextBaselineMode};
use std::ops::Range;

const INPUT_MIN_WIDTH: f32 = 48.0;
const INPUT_CURSOR_WIDTH: f32 = 1.25;
const INPUT_CURSOR_MIN_HEIGHT: f32 = FONT_BODY;
const INPUT_CURSOR_PAD: f32 = SPACE_XS;
const INPUT_REVEAL_PAD: f32 = FOCUS_RING;
const INPUT_INNER_INSET: f32 = 3.0;
const INPUT_BLINK_MS: u64 = 530;
const INPUT_BLINK_DELAY_MS: u64 = 650;
const INPUT_UNDO_LIMIT: usize = 100;
const INPUT_COALESCE_MS: u64 = 1000;
const PLACEHOLDER_ALPHA: f32 = 0.68;
const CLEAR_SCALE: f32 = 0.85;
const MASK_SCALE: f32 = 0.82;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextModifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey<'a> {
    Text(&'a str),
    Paste(&'a str),
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    DeleteToLineStart,
    DeleteToLineEnd,
    SelectAll,
    Copy,
    Cut,
    Undo,
    Redo,
    Enter,
    Escape,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEditResult {
    pub handled: bool,
    pub changed: bool,
    pub submit: bool,
    pub clipboard: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnterBehavior {
    #[default]
    Newline,
    Submit,
}

#[derive(Clone, Debug)]
struct Snapshot {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
}

#[derive(Clone, Default)]
pub struct TextInput {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    typing_at: Option<u64>,
    preedit: String,
    preedit_cursor: Option<(usize, usize)>,
    pub placeholder: String,
    multiline: bool,
    password: bool,
    secret: bool,
    pub enabled: bool,
    pub read_only: bool,
    pub max_chars: Option<usize>,
    pub enter_behavior: EnterBehavior,
    pub submit_on_blur: bool,
    preferred_column: Option<usize>,
    focused: bool,
    blink_since: u64,
    scroll_x: f32,
    scroll_y: f32,
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secret = self.is_secret();
        f.debug_struct("TextInput")
            .field("value", if secret { &"[REDACTED]" } else { &self.value })
            .field("cursor", &self.cursor)
            .field("anchor", &self.anchor)
            .field("undo_len", &self.undo.len())
            .field("redo_len", &self.redo.len())
            .field("typing_at", &self.typing_at)
            .field(
                "preedit",
                if secret { &"[REDACTED]" } else { &self.preedit },
            )
            .field("placeholder", &self.placeholder)
            .field("multiline", &self.multiline)
            .field("password", &self.password)
            .field("secret", &self.secret)
            .field("enabled", &self.enabled)
            .field("read_only", &self.read_only)
            .field("max_chars", &self.max_chars)
            .field("enter_behavior", &self.enter_behavior)
            .field("submit_on_blur", &self.submit_on_blur)
            .field("preferred_column", &self.preferred_column)
            .field("focused", &self.focused)
            .field("blink_since", &self.blink_since)
            .field("scroll_x", &self.scroll_x)
            .field("scroll_y", &self.scroll_y)
            .finish()
    }
}

impl Drop for TextInput {
    fn drop(&mut self) {
        if self.is_secret() {
            crate::zeroize_string(&mut self.value);
            self.zeroize_history_and_preedit();
        }
    }
}

impl TextInput {
    fn is_secret(&self) -> bool {
        self.password || self.secret
    }

    fn clear_preedit(&mut self) {
        if self.is_secret() {
            crate::zeroize_string(&mut self.preedit);
        } else {
            self.preedit.clear();
        }
        self.preedit_cursor = None;
    }

    fn zeroize_history_and_preedit(&mut self) {
        crate::zeroize_string(&mut self.preedit);
        for snapshot in &mut self.undo {
            crate::zeroize_string(&mut snapshot.value);
        }
        self.undo.clear();
        for snapshot in &mut self.redo {
            crate::zeroize_string(&mut snapshot.value);
        }
        self.redo.clear();
    }

    fn replace_value_with_cleaned(&mut self, mut cleaned: String) {
        if self.is_secret() {
            crate::zeroize_string(&mut self.value);
            self.zeroize_history_and_preedit();
            self.value.push_str(&cleaned);
            crate::zeroize_string(&mut cleaned);
        } else {
            self.value = cleaned;
            self.preedit.clear();
            self.undo.clear();
            self.redo.clear();
        }
        self.cursor = self.value.len();
        self.anchor = None;
        self.typing_at = None;
        self.preferred_column = None;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    pub fn new(value: impl Into<String>) -> Self {
        let mut input = Self::default();
        input.enabled = true;
        input.set_value(value);
        input
    }

    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn focused(&self) -> bool {
        self.focused
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        let mut incoming = value.into();
        let cleaned = self.clean(&incoming);
        if self.is_secret() {
            crate::zeroize_string(&mut incoming);
        }
        self.replace_value_with_cleaned(cleaned);
    }

    pub fn set_multiline(&mut self, multiline: bool) {
        let multiline = multiline && !self.is_secret();
        if self.multiline != multiline {
            self.multiline = multiline;
            let cleaned = self.clean(&self.value);
            self.replace_value_with_cleaned(cleaned);
        }
    }

    pub fn set_password(&mut self, password: bool) {
        if password {
            self.secret = true;
            self.zeroize_history_and_preedit();
        }
        if self.password != password {
            self.password = password;
            if password && self.multiline {
                self.multiline = false;
                let cleaned = self.clean(&self.value);
                self.replace_value_with_cleaned(cleaned);
            } else if self.is_secret() {
                self.zeroize_history_and_preedit();
            }
        }
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        self.anchor
            .filter(|&anchor| anchor != self.cursor)
            .map(|anchor| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    pub fn set_selection(&mut self, anchor: usize, cursor: usize) {
        self.anchor = Some(boundary(&self.value, anchor));
        self.cursor = boundary(&self.value, cursor);
        self.typing_at = None;
        self.preferred_column = None;
    }

    pub fn focus(&mut self, focused: bool, now_ms: u64) -> bool {
        let focused = focused && self.enabled;
        let submit = self.focused && !focused && self.submit_on_blur;
        self.focused = focused;
        self.blink_since = now_ms;
        self.typing_at = None;
        if !focused {
            self.clear_preedit();
            if !self.multiline {
                self.scroll_x = 0.0;
            }
        }
        submit
    }

    pub fn set_preedit(&mut self, text: &str) {
        self.set_preedit_with_range(text, -1, -1);
    }

    pub fn set_preedit_with_range(&mut self, text: &str, cursor_begin: i32, cursor_end: i32) {
        if self.enabled && !self.read_only && !self.is_secret() {
            let cleaned = self.clean(text);
            let len = cleaned.len();
            if cleaned.is_empty() {
                self.preedit.clear();
                self.preedit_cursor = None;
            } else {
                let raw_begin = if cursor_begin < 0 {
                    len
                } else {
                    (cursor_begin as usize).min(len)
                };
                let raw_end = if cursor_end < 0 {
                    raw_begin
                } else {
                    (cursor_end as usize).min(len)
                };
                let begin = boundary(&cleaned, raw_begin);
                let end = boundary(&cleaned, raw_end);
                self.preedit = cleaned;
                self.preedit_cursor = Some((begin, end));
            }
        } else {
            self.clear_preedit();
        }
    }

    pub fn preedit_cursor_range(&self) -> Option<(usize, usize)> {
        self.preedit_cursor
    }

    pub fn surrounding_text(&self) -> Option<(&str, usize, usize)> {
        (!self.is_secret()).then_some((
            &self.value,
            self.cursor,
            self.anchor.unwrap_or(self.cursor),
        ))
    }

    pub fn clear(&mut self, now_ms: u64) -> bool {
        if !self.enabled || self.read_only {
            return false;
        }
        self.replace(0..self.value.len(), "", now_ms, false)
    }

    fn clean(&self, value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        if !self.multiline {
            for c in value.chars() {
                if !c.is_control() {
                    out.push(c);
                }
            }
            return out;
        }
        let mut chars = value.chars().peekable();
        while let Some(c) = chars.next() {
            let normalized = if c == '\r' {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                '\n'
            } else {
                c
            };
            if !normalized.is_control() || matches!(normalized, '\n' | '\t') {
                out.push(normalized);
            }
        }
        out
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            value: self.value.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.value = snapshot.value;
        self.cursor = snapshot.cursor;
        self.anchor = snapshot.anchor;
        self.typing_at = None;
        self.preferred_column = None;
    }

    fn replace(&mut self, range: Range<usize>, text: &str, time: u64, typing: bool) -> bool {
        let secret = self.is_secret();
        let mut text = self.clean(text);
        if let Some(max) = self.max_chars {
            let available = max.saturating_sub(
                self.value.chars().count() - self.value[range.clone()].chars().count(),
            );
            if let Some((end, _)) = text.char_indices().nth(available) {
                text.truncate(boundary(&text, end));
            }
        }
        if secret {
            crate::zeroize_string(&mut self.preedit);
        } else {
            self.preedit.clear();
        }
        self.preedit_cursor = None;
        if self.value[range.clone()] == text {
            if secret {
                crate::zeroize_string(&mut text);
            }
            return false;
        }
        let coalesce = typing
            && range.is_empty()
            && self
                .typing_at
                .is_some_and(|old| time.saturating_sub(old) <= INPUT_COALESCE_MS);
        if !secret {
            if !coalesce {
                if self.undo.len() >= INPUT_UNDO_LIMIT {
                    self.undo.remove(0);
                }
                self.undo.push(self.snapshot());
            }
            self.redo.clear();
        }
        self.typing_at = typing.then_some(time);
        let cursor = range.start + text.len();
        if secret {
            let mut next =
                String::with_capacity(range.start + text.len() + (self.value.len() - range.end));
            next.push_str(&self.value[..range.start]);
            next.push_str(&text);
            next.push_str(&self.value[range.end..]);
            crate::zeroize_string(&mut text);
            crate::zeroize_string(&mut self.value);
            self.value.push_str(&next);
            crate::zeroize_string(&mut next);
        } else {
            self.value.replace_range(range, &text);
        }
        self.cursor = if boundary(&self.value, cursor) == cursor {
            cursor
        } else {
            next_stop(&self.value, cursor)
        };
        self.anchor = None;
        self.blink_since = time;
        self.preferred_column = None;
        true
    }

    fn move_to(&mut self, next: usize, extend: bool, now_ms: u64) {
        self.anchor = if extend {
            Some(self.anchor.unwrap_or(self.cursor))
        } else {
            None
        };
        self.cursor = boundary(&self.value, next);
        self.typing_at = None;
        self.blink_since = now_ms;
    }

    pub fn handle_key(
        &mut self,
        key: TextKey<'_>,
        mods: TextModifiers,
        now_ms: u64,
    ) -> TextEditResult {
        let mut result = TextEditResult {
            handled: self.enabled,
            ..TextEditResult::default()
        };
        if !self.enabled {
            return result;
        }
        let editable = !self.read_only;
        let selection = self.selection();
        let cursor = self.cursor;
        let line = logical_line(&self.value, cursor);
        if !matches!(key, TextKey::Up | TextKey::Down) {
            self.preferred_column = None;
        }
        match key {
            TextKey::Text(text) | TextKey::Paste(text) if editable => {
                if matches!(key, TextKey::Text(_)) && (mods.ctrl || mods.logo) {
                    result.handled = false;
                } else {
                    let typing = matches!(key, TextKey::Text(_)) && self.preedit.is_empty();
                    result.changed =
                        self.replace(selection.unwrap_or(cursor..cursor), text, now_ms, typing);
                }
            }
            TextKey::Backspace | TextKey::Delete if editable => {
                let range = selection.unwrap_or_else(|| match key {
                    TextKey::Backspace => {
                        (if mods.ctrl {
                            word_left(&self.value, cursor)
                        } else {
                            prev_stop(&self.value, cursor)
                        })..cursor
                    }
                    _ => {
                        cursor..if mods.ctrl {
                            word_right(&self.value, cursor)
                        } else {
                            next_stop(&self.value, cursor)
                        }
                    }
                });
                result.changed = self.replace(range, "", now_ms, false);
            }
            TextKey::DeleteToLineStart if editable => {
                let range = line.start..cursor;
                if !range.is_empty() {
                    result.changed = self.replace(range, "", now_ms, false);
                }
            }
            TextKey::DeleteToLineEnd if editable => {
                let range = selection.unwrap_or(cursor..line.end);
                if !range.is_empty() {
                    result.changed = self.replace(range, "", now_ms, false);
                }
            }
            TextKey::Left | TextKey::Right => {
                let left = key == TextKey::Left;
                let line_str = &self.value[line.clone()];
                let line_stops = stops(line_str);
                let visual = kaze_render::text::bidi_visual_stops(line_str, &line_stops);
                let next = if let Some(visual_stops) = visual {
                    let find_visual = |byte: usize| {
                        let rel = byte.saturating_sub(line.start).min(line_str.len());
                        visual_stops.iter().position(|&s| s == rel).unwrap_or(0)
                    };
                    match selection.filter(|_| !mods.shift) {
                        Some(range) => {
                            let s_vis = find_visual(range.start);
                            let e_vis = find_visual(range.end);
                            let start_on_left = s_vis <= e_vis;
                            if left == start_on_left {
                                range.start
                            } else {
                                range.end
                            }
                        }
                        None => {
                            let cur_vis = find_visual(cursor);
                            let target_vis = if mods.ctrl {
                                visual_word_step(line_str, &visual_stops, cur_vis, left)
                            } else if left {
                                cur_vis.saturating_sub(1)
                            } else {
                                (cur_vis + 1).min(visual_stops.len().saturating_sub(1))
                            };
                            line.start + visual_stops[target_vis]
                        }
                    }
                } else {
                    match selection.filter(|_| !mods.shift && !mods.ctrl) {
                        Some(range) if left => range.start,
                        Some(range) => range.end,
                        None if left && mods.ctrl => word_left(&self.value, cursor),
                        None if left => prev_stop(&self.value, cursor),
                        None if mods.ctrl => word_right(&self.value, cursor),
                        None => next_stop(&self.value, cursor),
                    }
                };
                self.move_to(next, mods.shift, now_ms);
            }
            TextKey::Home | TextKey::End => {
                let next = match (key, mods.ctrl) {
                    (TextKey::Home, true) => 0,
                    (TextKey::Home, false) => line.start,
                    (_, true) => self.value.len(),
                    _ => line.end,
                };
                self.move_to(next, mods.shift, now_ms);
            }
            TextKey::Up | TextKey::Down if self.multiline => {
                let column = *self.preferred_column.get_or_insert_with(|| {
                    stops(&self.value[line.start..cursor])
                        .len()
                        .saturating_sub(1)
                });
                let target = if key == TextKey::Up && line.start > 0 {
                    Some(logical_line(&self.value, line.start - 1))
                } else if key == TextKey::Down && line.end < self.value.len() {
                    Some(logical_line(&self.value, line.end + 1))
                } else {
                    None
                };
                if let Some(target) = target {
                    let offset = stops(&self.value[target.clone()])
                        .get(column)
                        .copied()
                        .unwrap_or(target.len());
                    self.move_to(target.start + offset, mods.shift, now_ms);
                }
            }
            TextKey::SelectAll => self.set_selection(0, self.value.len()),
            TextKey::Copy | TextKey::Cut => {
                if let Some(range) = selection.filter(|_| !self.is_secret()) {
                    result.clipboard = Some(self.value[range.clone()].to_owned());
                    if key == TextKey::Cut && editable {
                        result.changed = self.replace(range, "", now_ms, false);
                    }
                }
            }
            TextKey::Undo | TextKey::Redo if editable && !self.is_secret() => {
                if key == TextKey::Undo {
                    if let Some(snapshot) = self.undo.pop() {
                        self.redo.push(self.snapshot());
                        self.restore(snapshot);
                        result.changed = true;
                    }
                } else if let Some(snapshot) = self.redo.pop() {
                    self.undo.push(self.snapshot());
                    self.restore(snapshot);
                    result.changed = true;
                }
            }
            TextKey::Enter
                if !self.multiline
                    || mods.ctrl
                    || (self.enter_behavior == EnterBehavior::Submit && !mods.shift) =>
            {
                result.submit = true
            }
            TextKey::Enter if editable => {
                result.changed =
                    self.replace(selection.unwrap_or(cursor..cursor), "\n", now_ms, false)
            }
            TextKey::Escape if !self.preedit.is_empty() => self.clear_preedit(),
            TextKey::Escape if selection.is_some() => self.move_to(cursor, false, now_ms),
            _ => result.handled = false,
        }
        if result.handled {
            self.blink_since = now_ms;
        }
        result
    }
}

fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036f | 0x0483..=0x0489 | 0x0591..=0x05bd | 0x05bf | 0x05c1..=0x05c2 |
        0x0610..=0x061a | 0x064b..=0x065f | 0x0670 | 0x06d6..=0x06ed |
        0x0900..=0x0903 | 0x093a..=0x094f | 0x0951..=0x0957 |
        0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe00..=0xfe0f |
        0xfe20..=0xfe2f | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f | 0xe0100..=0xe01ef)
}

fn stops(text: &str) -> Vec<usize> {
    let mut result = vec![0];
    let mut last = '\0';
    let mut regional_run = 0;
    for (i, c) in text.char_indices() {
        let regional = matches!(c as u32, 0x1f1e6..=0x1f1ff);
        if i != 0
            && !((last == '\r' && c == '\n')
                || (!last.is_control()
                    && !c.is_control()
                    && (is_extend(c)
                        || last == '\u{200d}'
                        || c == '\u{200d}'
                        || (regional && regional_run % 2 == 1))))
        {
            result.push(i);
        }
        regional_run = if regional { regional_run + 1 } else { 0 };
        last = c;
    }
    if !text.is_empty() {
        result.push(text.len());
    }
    result
}

fn boundary(text: &str, position: usize) -> usize {
    stops(text)
        .into_iter()
        .take_while(|&i| i <= position)
        .last()
        .unwrap_or(0)
}
fn prev_stop(text: &str, position: usize) -> usize {
    stops(text)
        .into_iter()
        .take_while(|&i| i < position)
        .last()
        .unwrap_or(0)
}
fn next_stop(text: &str, position: usize) -> usize {
    stops(text)
        .into_iter()
        .find(|&i| i > position)
        .unwrap_or(text.len())
}

fn word_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn word_left(text: &str, cursor: usize) -> usize {
    let mut chars = text[..cursor]
        .char_indices()
        .rev()
        .filter(|&(_, c)| !is_extend(c))
        .peekable();
    while chars.peek().is_some_and(|&(_, c)| c.is_whitespace()) {
        chars.next();
    }
    let Some((mut start, c)) = chars.next() else {
        return 0;
    };
    while chars
        .peek()
        .is_some_and(|&(_, d)| word_class(d) == word_class(c))
    {
        if let Some((index, _)) = chars.next() {
            start = index;
        }
    }
    boundary(text, start)
}

fn word_right(text: &str, cursor: usize) -> usize {
    let mut chars = text[cursor..]
        .char_indices()
        .filter(|&(_, c)| !is_extend(c))
        .peekable();
    let Some(&(_, first)) = chars.peek() else {
        return text.len();
    };
    while chars
        .peek()
        .is_some_and(|&(_, c)| word_class(c) == word_class(first))
    {
        chars.next();
    }
    if !first.is_whitespace() {
        while chars.peek().is_some_and(|&(_, c)| c.is_whitespace()) {
            chars.next();
        }
    }
    chars
        .peek()
        .map_or(text.len(), |&(i, _)| boundary(text, cursor + i))
}

fn visual_word_step(line: &str, visual_stops: &[usize], cur: usize, left: bool) -> usize {
    if visual_stops.len() <= 1 {
        return cur;
    }
    let char_class_between = |a: usize, b: usize| -> u8 {
        let lo = a.min(b).min(line.len());
        let hi = a.max(b).min(line.len());
        line.get(lo..hi)
            .and_then(|slice| slice.chars().find(|&c| !is_extend(c)))
            .map_or(0, word_class)
    };
    let mut idx = cur;
    let step = |pos: usize| -> Option<usize> {
        if left {
            pos.checked_sub(1)
        } else if pos + 1 < visual_stops.len() {
            Some(pos + 1)
        } else {
            None
        }
    };
    while let Some(next) = step(idx) {
        if char_class_between(visual_stops[idx], visual_stops[next]) != 0 {
            break;
        }
        idx = next;
    }
    let Some(first_next) = step(idx) else {
        return idx;
    };
    let target_class = char_class_between(visual_stops[idx], visual_stops[first_next]);
    idx = first_next;
    while let Some(next) = step(idx) {
        if char_class_between(visual_stops[idx], visual_stops[next]) != target_class {
            break;
        }
        idx = next;
    }
    idx
}

fn logical_line(text: &str, cursor: usize) -> Range<usize> {
    let start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let end = text[cursor..].find('\n').map_or(text.len(), |i| cursor + i);
    start..end
}

#[derive(Clone, Copy, Debug)]
pub struct TextInputStyle<'a> {
    pub font_family: &'a str,
    pub font_size: Option<f32>,
    pub clear_button: bool,
    pub clear_hovered: bool,
    pub password_glyph: &'a str,
    pub invalid: bool,
    pub frame_visible: bool,
    pub embedded_on_primary: bool,
    pub focus_role: ColorRole,
    pub surface_role: ColorRole,
    pub surface_opacity: f32,
    pub align: TextAlign,
}

impl Default for TextInputStyle<'_> {
    fn default() -> Self {
        Self {
            font_family: "",
            font_size: None,
            clear_button: false,
            clear_hovered: false,
            password_glyph: "circle-filled",
            invalid: false,
            frame_visible: true,
            embedded_on_primary: false,
            focus_role: ColorRole::Secondary,
            surface_role: ColorRole::SurfaceContainer,
            surface_opacity: 1.0,
            align: TextAlign::Start,
        }
    }
}

impl TextInputStyle<'_> {
    pub fn min_size(self, theme: ControlTheme) -> Size {
        Size {
            width: theme.px(INPUT_MIN_WIDTH),
            height: theme.px(HEIGHT),
        }
    }

    fn font(self, theme: ControlTheme) -> f32 {
        self.font_size.unwrap_or_else(|| theme.px(FONT_BODY))
    }

    fn label<'a>(self, text: &'a str, font: f32) -> Label<'a>
    where
        Self: 'a,
    {
        Label {
            family: self.font_family,
            size: font,
            single_pua_ink_center: false,
            ..Label::new(text)
        }
    }
}

struct InputLayout {
    viewport: Rect,
    clear: Option<Rect>,
    text: String,
    secret: bool,
    cursor: usize,
    selection: Option<Range<usize>>,
    preedit: Option<Range<usize>>,
    lines: Vec<Range<usize>>,
    line_height: f32,
    font: f32,
    mask_width: f32,
    placeholder: bool,
}

impl Drop for InputLayout {
    fn drop(&mut self) {
        if self.secret {
            crate::zeroize_string(&mut self.text);
        }
    }
}

impl InputLayout {
    fn cursor_line(&self) -> usize {
        self.lines
            .iter()
            .rposition(|line| line.start <= self.cursor)
            .unwrap_or(0)
    }
}

impl TextInput {
    fn layout(
        &self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        style: TextInputStyle<'_>,
    ) -> InputLayout {
        let theme = canvas.theme;
        let pad = theme
            .px(SPACE_MD + INPUT_INNER_INSET)
            .min(bounds.width.max(0.0) * 0.5);
        let clear_width = bounds.height.min((bounds.width - 2.0 * pad).max(0.0));
        let clear =
            (style.clear_button && !self.value.is_empty() && self.enabled && !self.read_only).then(
                || {
                    rect(
                        if canvas.rtl {
                            bounds.x
                        } else {
                            bounds.x + bounds.width - clear_width
                        },
                        bounds.y,
                        clear_width,
                        bounds.height,
                    )
                },
            );
        let mut viewport = inset(
            bounds,
            pad,
            if self.multiline {
                theme.px(SPACE_SM)
            } else {
                0.0
            },
        );
        if clear.is_some() {
            let reserve = (clear_width - pad + theme.px(INPUT_INNER_INSET))
                .max(0.0)
                .min(viewport.width);
            if canvas.rtl {
                viewport.x += reserve;
            }
            viewport.width -= reserve;
        }
        let font = style.font(theme);
        let placeholder =
            self.value.is_empty() && self.preedit.is_empty() && !self.placeholder.is_empty();
        let (text, cursor, selection, preedit) = if placeholder {
            (self.clean(&self.placeholder), 0, None, None)
        } else if !self.preedit.is_empty() {
            let range = self.selection().unwrap_or(self.cursor..self.cursor);
            let mut text = self.value.clone();
            text.replace_range(range.clone(), &self.preedit);
            let preedit_end = range.start + self.preedit.len();
            let (begin_off, end_off) = self
                .preedit_cursor
                .unwrap_or((self.preedit.len(), self.preedit.len()));
            let caret = (range.start + begin_off).min(preedit_end);
            let sel_end = (range.start + end_off).min(preedit_end);
            let preedit_sel = (caret != sel_end).then(|| caret.min(sel_end)..caret.max(sel_end));
            (text, caret, preedit_sel, Some(range.start..preedit_end))
        } else {
            (self.value.clone(), self.cursor, self.selection(), None)
        };
        let font_family = if style.font_family.is_empty() {
            canvas.font_family.as_str()
        } else {
            style.font_family
        };
        let scaled_font = theme.font_px(font);
        let metrics = canvas.text_engine.measure_font(
            font_family,
            scaled_font,
            600,
            false,
            canvas.text_scale,
        );
        let line_height = if self.multiline {
            metrics.logical_height.max(font)
        } else {
            viewport.height
        };
        let lines = if self.multiline {
            visual_lines(canvas, &text, style, font, viewport.width)
        } else {
            std::iter::once(0..text.len()).collect()
        };
        InputLayout {
            viewport,
            clear,
            text,
            secret: !placeholder && self.is_secret(),
            cursor,
            selection,
            preedit,
            lines,
            line_height,
            font,
            mask_width: if self.password && !placeholder {
                (scaled_font * MASK_SCALE).round().max(1.0)
            } else {
                0.0
            },
            placeholder,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer_select(
        &mut self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        style: TextInputStyle<'_>,
        pointer: Point,
        extend: bool,
        click_count: u8,
        now_ms: u64,
    ) -> bool {
        if !self.enabled || !bounds.contains(pointer) && !extend {
            return false;
        }
        self.clear_preedit();
        let layout = self.layout(canvas, bounds, style);
        self.focus(true, now_ms);
        if layout.clear.is_some_and(|area| area.contains(pointer)) && !extend {
            return self.clear(now_ms);
        }
        let at = if layout.placeholder {
            0
        } else {
            let line_index = (((pointer.y - layout.viewport.y + self.scroll_y)
                / layout.line_height.max(1.0))
            .floor()
            .max(0.0) as usize)
                .min(layout.lines.len().saturating_sub(1));
            let Some(line) = layout.lines.get(line_index) else {
                return false;
            };
            let text = &layout.text[line.clone()];
            let width = input_width(canvas, style, &layout, text);
            if !self.multiline {
                let reveal = canvas.theme.px(INPUT_REVEAL_PAD);
                self.scroll_x = self
                    .scroll_x
                    .min((width - layout.viewport.width + reveal).max(0.0));
            }
            let offset = align_offset(style.align, layout.viewport.width, width);
            let x = pointer.x - layout.viewport.x + self.scroll_x - offset;
            let caret_stops = stops(text);
            let at = if layout.mask_width > 0.0 {
                caret_stops
                    .into_iter()
                    .enumerate()
                    .min_by(|(a, _), (b, _)| {
                        let a = (*a as f32 * layout.mask_width - x).abs();
                        let b = (*b as f32 * layout.mask_width - x).abs();
                        a.total_cmp(&b)
                    })
                    .map_or(0, |(_, stop)| stop)
            } else {
                let spec = style.label(text, layout.font).canvas_spec(canvas, None);
                canvas.text_engine.nearest_cursor_x(&spec, caret_stops, x)
            };
            line.start + at
        };
        if click_count >= 3 {
            let line = logical_line(&self.value, at);
            self.set_selection(line.start, line.end);
        } else if click_count == 2 && !self.password {
            let start = word_left(&self.value, next_stop(&self.value, at));
            let end = self.value[start..]
                .char_indices()
                .find(|&(_, c)| c.is_whitespace())
                .map_or(self.value.len(), |(i, _)| start + i);
            self.set_selection(start, end);
        } else {
            self.move_to(at, extend, now_ms);
        }
        true
    }

    pub fn draw(
        &mut self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        style: TextInputStyle<'_>,
        state: ControlState,
        now_ms: u64,
    ) {
        use ColorRole::*;
        let state = ControlState {
            disabled: state.disabled || !self.enabled,
            focused: (state.focused || self.focused) && self.enabled && !state.disabled,
            ..state
        };
        let layout = self.layout(canvas, bounds, style);
        let theme = canvas.theme;
        let radius = RADIUS_MD
            * theme.corner_radius_scale.max(0.0)
            * positive_scale(bounds.height / HEIGHT).min(1.0);
        let border = canvas.color(if style.invalid {
            Error
        } else if state.focused {
            style.focus_role
        } else if state.hovered || style.clear_hovered {
            Hover
        } else {
            OutlineVariant
        });
        let border_w = if style.invalid {
            FOCUS_RING
        } else if !theme.input_borders {
            0.0
        } else if state.focused {
            FOCUS_RING
        } else {
            BORDER
        };
        let embedded = style.embedded_on_primary && !style.frame_visible;
        let color = if style.invalid {
            canvas.color(Error)
        } else if embedded {
            canvas
                .color(OnPrimary)
                .multiply_alpha(if layout.placeholder {
                    0.5
                } else if self.read_only {
                    0.65
                } else {
                    1.0
                })
        } else if layout.placeholder {
            canvas
                .color(OnSurfaceVariant)
                .multiply_alpha(PLACEHOLDER_ALPHA)
        } else if self.read_only {
            canvas.color(OnSurfaceVariant)
        } else {
            canvas.color(OnSurface)
        };
        let caret = canvas.color(if embedded { Surface } else { Primary });
        let selection_color = caret.multiply_alpha(if embedded { 0.4 } else { 0.3 });
        let cursor_line = layout.cursor_line();
        let viewport = layout.viewport;
        let mut cursor_position = 0.0;
        if let Some(line) = layout.lines.get(cursor_line) {
            let text = &layout.text[line.clone()];
            let w = input_width(canvas, style, &layout, text);
            cursor_position = align_offset(style.align, viewport.width, w)
                + cursor_x(
                    canvas,
                    style,
                    &layout,
                    text,
                    layout.cursor.saturating_sub(line.start),
                );
            if state.focused && !self.multiline {
                let reveal = theme.px(INPUT_REVEAL_PAD);
                if cursor_position < self.scroll_x + reveal {
                    self.scroll_x = (cursor_position - reveal).max(0.0);
                }
                if cursor_position > self.scroll_x + viewport.width - reveal {
                    self.scroll_x = (cursor_position - viewport.width + reveal).max(0.0);
                }
                self.scroll_x = self.scroll_x.min((w - viewport.width + reveal).max(0.0));
            }
        }
        if !state.focused || self.multiline {
            self.scroll_x = 0.0;
        }
        if self.multiline && state.focused {
            let top = cursor_line as f32 * layout.line_height;
            if top < self.scroll_y {
                self.scroll_y = top;
            }
            if top + layout.line_height > self.scroll_y + viewport.height {
                self.scroll_y = (top + layout.line_height - viewport.height).max(0.0);
            }
        }
        let elapsed = now_ms.saturating_sub(self.blink_since);
        let cursor_visible = state.focused
            && !self.read_only
            && (elapsed < INPUT_BLINK_DELAY_MS
                || (elapsed.saturating_sub(INPUT_BLINK_DELAY_MS) / INPUT_BLINK_MS)
                    .is_multiple_of(2));
        canvas.hit(id, bounds, state);
        canvas.opacity(
            if state.disabled { DISABLED_ALPHA } else { 1.0 },
            |canvas| {
                if style.frame_visible {
                    let fill = canvas
                        .color(if !theme.input_borders {
                            if state.focused {
                                SurfaceContainerHigh
                            } else {
                                SurfaceContainer
                            }
                        } else if state.focused {
                            Surface
                        } else {
                            style.surface_role
                        })
                        .multiply_alpha(unit(style.surface_opacity));
                    canvas.frame(
                        bounds,
                        Radii::uniform(radius),
                        fill,
                        (border_w > 0.0).then_some((border, border_w)),
                    );
                }
                canvas.clipped(viewport, 0.0, |canvas| {
                    for (i, line) in layout.lines.iter().enumerate() {
                        let y = viewport.y + i as f32 * layout.line_height - self.scroll_y;
                        if y + layout.line_height <= viewport.y || y >= viewport.y + viewport.height
                        {
                            continue;
                        }
                        let text = &layout.text[line.clone()];
                        let w = input_width(canvas, style, &layout, text);
                        let x = viewport.x + align_offset(style.align, viewport.width, w)
                            - self.scroll_x;
                        let cursor_h = (layout.line_height * 0.5)
                            .max(theme.px(INPUT_CURSOR_MIN_HEIGHT))
                            .min((layout.line_height - theme.px(INPUT_CURSOR_PAD) * 2.0).max(0.0));
                        let cursor_y = y + (layout.line_height - cursor_h) * 0.5;
                        if let Some(range) = layout.selection.as_ref().filter(|_| state.focused) {
                            let start = range.start.max(line.start);
                            let end = range.end.min(line.end);
                            let newline = self.multiline
                                && range.end > line.end
                                && layout.text.as_bytes().get(line.end) == Some(&b'\n');
                            if start < end || (start == end && newline) {
                                let a = cursor_x(canvas, style, &layout, text, start - line.start);
                                let b = cursor_x(canvas, style, &layout, text, end - line.start);
                                let extra = if newline { layout.font * 0.4 } else { 0.0 };
                                canvas.rect(
                                    rect(x + a.min(b), cursor_y, (b - a).abs() + extra, cursor_h),
                                    FOCUS_RING,
                                    selection_color,
                                );
                            }
                        }
                        if layout.mask_width > 0.0 {
                            for (column, _) in stops(text).windows(2).enumerate() {
                                canvas.glyph(
                                    rect(
                                        x + column as f32 * layout.mask_width,
                                        y,
                                        layout.mask_width,
                                        layout.line_height,
                                    ),
                                    style.password_glyph,
                                    layout.mask_width,
                                    color,
                                );
                            }
                        } else {
                            let label = Label {
                                color: Some(color),
                                baseline: TextBaselineMode::CapCentered,
                                ..style.label(text, layout.font)
                            };
                            label.draw(
                                canvas,
                                rect(x, y, w.max(viewport.width), layout.line_height),
                            );
                        }
                        if let Some(range) = &layout.preedit {
                            let start = range.start.max(line.start);
                            let end = range.end.min(line.end);
                            if start < end {
                                let a = cursor_x(canvas, style, &layout, text, start - line.start);
                                let b = cursor_x(canvas, style, &layout, text, end - line.start);
                                canvas.rect(
                                    rect(x + a.min(b), cursor_y + cursor_h, (b - a).abs(), BORDER),
                                    0.0,
                                    caret,
                                );
                            }
                        }
                        if cursor_visible && i == cursor_line {
                            canvas.rect(
                                rect(
                                    viewport.x - self.scroll_x + cursor_position,
                                    cursor_y,
                                    theme.px(INPUT_CURSOR_WIDTH),
                                    cursor_h,
                                ),
                                BORDER,
                                caret,
                            );
                        }
                    }
                });
                if let Some(area) = layout.clear {
                    let size = (layout.font * CLEAR_SCALE).round();
                    let color = if embedded {
                        canvas
                            .color(OnPrimary)
                            .multiply_alpha(if style.clear_hovered { 1.0 } else { 0.72 })
                    } else {
                        canvas.color(if style.clear_hovered {
                            OnSurface
                        } else {
                            OnSurfaceVariant
                        })
                    };
                    canvas.glyph(area, "close", size, color);
                    canvas.hit(&child_id(id, "clear"), area, state);
                }
            },
        );
    }
}

fn align_offset(align: TextAlign, available: f32, width: f32) -> f32 {
    (available - width).max(0.0)
        * match align {
            TextAlign::Start => 0.0,
            TextAlign::Center => 0.5,
            TextAlign::End => 1.0,
        }
}

fn input_width(
    canvas: &mut ControlCanvas<'_>,
    style: TextInputStyle<'_>,
    layout: &InputLayout,
    text: &str,
) -> f32 {
    if layout.mask_width > 0.0 {
        stops(text).len().saturating_sub(1) as f32 * layout.mask_width
    } else if text.is_empty() {
        0.0
    } else {
        style.label(text, layout.font).measure(canvas, None).width
    }
}

fn cursor_x(
    canvas: &mut ControlCanvas<'_>,
    style: TextInputStyle<'_>,
    layout: &InputLayout,
    text: &str,
    at: usize,
) -> f32 {
    if layout.mask_width > 0.0 {
        return stops(text).into_iter().take_while(|&i| i < at).count() as f32 * layout.mask_width;
    }
    let spec = style.label(text, layout.font).canvas_spec(canvas, None);
    canvas.text_engine.measure_cursor_x(&spec, at)
}

fn visual_lines(
    canvas: &mut ControlCanvas<'_>,
    text: &str,
    style: TextInputStyle<'_>,
    font: f32,
    width: f32,
) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    let mut base = 0;
    for line in text.split('\n') {
        if line.is_empty() || width <= 0.0 {
            result.push(base..base + line.len());
        } else {
            let stops = stops(line);
            let mut start = 0;
            while start + 1 < stops.len() {
                let mut lo = start + 1;
                let mut hi = stops.len();
                while lo < hi {
                    let m = lo + (hi - lo) / 2;
                    let content = &line[stops[start]..stops[m]];
                    if style.label(content, font).measure(canvas, None).width <= width {
                        lo = m + 1;
                    } else {
                        hi = m;
                    }
                }
                let mut end = lo.saturating_sub(1).max(start + 1);
                if end + 1 < stops.len() {
                    if let Some(word) = ((start + 1)..=end).rev().find(|&i| {
                        line[stops[i - 1]..stops[i]]
                            .chars()
                            .all(char::is_whitespace)
                    }) {
                        end = word;
                    }
                }
                result.push((base + stops[start])..(base + stops[end]));
                start = end;
            }
        }
        base += line.len() + 1;
    }
    result
}

#[cfg(test)]
mod password_zeroize_tests {
    use super::{TextInput, TextKey, TextModifiers};

    #[test]
    fn password_text_input_zeroizes_buffers_on_edit_replace_clear_and_redacts_debug() {
        let mut input = TextInput::new("old-secret-before-mask");
        input.handle_key(TextKey::Text("!"), TextModifiers::default(), 1);
        assert!(!input.undo.is_empty());

        input.set_password(true);
        assert!(input.undo.is_empty());
        assert!(input.redo.is_empty());

        let dbg = format!("{input:?}");
        assert!(!dbg.contains("old-secret-before-mask"));
        assert!(dbg.contains("[REDACTED]"));

        let initial_cap = input.value.capacity();
        assert!(initial_cap >= 22);

        input.set_value("hunter2");
        assert_eq!(input.value(), "hunter2");
        {
            let vec = unsafe { input.value.as_mut_vec() };
            assert_eq!(vec.capacity(), initial_cap);
            for slot in vec.spare_capacity_mut() {
                assert_eq!(unsafe { slot.assume_init_read() }, 0);
            }
        }

        let edit = input.handle_key(TextKey::Backspace, TextModifiers::default(), 2);
        assert!(edit.changed);
        assert_eq!(input.value(), "hunter");
        assert!(input.undo.is_empty());
        {
            let vec = unsafe { input.value.as_mut_vec() };
            for slot in vec.spare_capacity_mut() {
                assert_eq!(unsafe { slot.assume_init_read() }, 0);
            }
        }

        input.set_selection(1, 4);
        input.set_password(false);
        assert!(input.is_secret());
        assert_eq!(input.cursor(), 4);
        assert_eq!(input.selection(), Some(1..4));
        assert_eq!(input.surrounding_text(), None);
        input.set_preedit("ime-secret");
        assert!(input.preedit.is_empty());
        input.set_multiline(true);
        assert!(!input.multiline);
        assert!(!format!("{input:?}").contains("hunter"));
        assert!(input.clear(3));
        assert!(input.value().is_empty());
        {
            let vec = unsafe { input.value.as_mut_vec() };
            assert!(vec.capacity() >= initial_cap);
            for slot in vec.spare_capacity_mut() {
                assert_eq!(unsafe { slot.assume_init_read() }, 0);
            }
        }

        let mut multiline_secret = TextInput::new("");
        multiline_secret.set_multiline(true);
        multiline_secret.set_value("line1\r\nline2\r\r\nline3\x07");
        assert_eq!(multiline_secret.value(), "line1\nline2\n\nline3");
        multiline_secret.set_password(true);
        assert!(!multiline_secret.multiline);
        assert_eq!(multiline_secret.value(), "line1line2line3");
    }

    #[test]
    fn borderless_input_theme_renders_filled_surface_without_focus_ring() {
        use super::{rect, ColorRole, ControlCanvas, ControlState, ControlTheme, TextInputStyle};

        let palette = crate::Palette::dark_default();
        let mut engine = kaze_render::text::exact::ExactTextEngine::new();
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let theme = ControlTheme {
            input_borders: false,
            corner_radius_scale: 1.45,
            ..ControlTheme::default()
        };
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, &palette, theme, &mut engine);
        let mut input = TextInput::new("");
        input.placeholder = "Search applications...".to_owned();
        input.draw(
            &mut canvas,
            "search",
            rect(0.0, 0.0, 320.0, 36.0),
            TextInputStyle::default(),
            ControlState {
                focused: true,
                ..ControlState::default()
            },
            0,
        );
        let frame_op = ops.iter().find_map(|op| match op {
            kaze_render::PaintOp::Rect { style, .. } => Some(style),
            _ => None,
        });
        let style = frame_op.expect("input frame rect");
        assert_eq!(style.border_width, 0.0);
        assert_eq!(
            style.fill,
            kaze_render::core::styles::FillStyle::Solid(
                crate::kit_controls::ControlPalette(&palette)
                    .color(ColorRole::SurfaceContainerHigh),
            )
        );
    }
}

#[cfg(test)]
mod wave2b {
    use super::*;
    #[test]
    fn ime_preedit_offsets_and_secret_suppression() {
        let mut field = TextInput::new("a\u{20ac}");
        field.set_selection(1, 4);
        assert_eq!(field.surrounding_text(), Some(("a\u{20ac}", 4, 1)));
        field.set_preedit_with_range("x\u{20ac}y", 4, 2);
        assert_eq!(field.preedit_cursor_range(), Some((4, 1)));
        field.set_password(true);
        field.set_preedit_with_range("private", 0, 1);
        assert!(field.preedit_cursor_range().is_none() && field.surrounding_text().is_none());
    }
    #[test]
    fn mixed_bidi_visual_moves_selection_and_words() {
        let mut field = TextInput::new("abc \u{05d0}\u{05d1}\u{05d2}");
        field.set_selection(3, 3);
        for expected in [10, 8, 6, 4] {
            field.handle_key(TextKey::Right, Default::default(), 1);
            assert_eq!(field.cursor(), expected);
        }
        field.set_selection(4, 10);
        field.handle_key(TextKey::Left, Default::default(), 2);
        assert_eq!(field.cursor(), 10);
        field.handle_key(
            TextKey::Right,
            TextModifiers {
                ctrl: true,
                ..Default::default()
            },
            3,
        );
        assert_eq!(field.cursor(), 4);
        field.set_selection(4, 10);
        field.handle_key(TextKey::Right, Default::default(), 4);
        assert_eq!(field.cursor(), 4);
        let mut ltr = TextInput::new("abc");
        ltr.set_selection(1, 1);
        ltr.handle_key(TextKey::Right, Default::default(), 1);
        assert_eq!(ltr.cursor(), 2);
    }
}
