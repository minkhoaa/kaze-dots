use kaze_launcher::{
    app_provider::AppProvider,
    fuzzy_match::score,
    launcher_provider::{Activation, LauncherProvider, LauncherResult},
    usage_tracker::UsageTracker,
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    kit_controls::{TextInput, TextKey, TextModifiers},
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
    CopySelected(String),
    ActivateSecondary(String),
    Close,
}

#[derive(Clone, Debug)]
pub struct LauncherPanel {
    query: String,
    pub preedit: String,
    pub cursor: usize,
    pub text_input: TextInput,
    pub clipboard_output: Option<String>,
    pub pending_context_menu: Option<usize>,
    pub pending_category_step: isize,
    pending_selection_reveal: bool,
    results: Vec<LauncherResult>,
    source_results: Vec<LauncherResult>,
    extra_results: Vec<LauncherResult>,
    pre_scored_query: Option<String>,
    selected: usize,
    category: Option<String>,
    hovered: Option<usize>,
    pub prompt_title: Option<String>,
    pub scroll_offset: usize,
    pub pixel_scroll: f32,
    pub columns: usize,
    pub visible_rows: usize,
    pub ignore_mouse: bool,
    pub sort_by_usage: bool,
    pub default_view: String,
}

impl Default for LauncherPanel {
    fn default() -> Self {
        Self {
            query: String::new(),
            preedit: String::new(),
            cursor: 0,
            text_input: TextInput::new(""),
            clipboard_output: None,
            pending_context_menu: None,
            pending_category_step: 0,
            pending_selection_reveal: false,
            results: Vec::new(),
            source_results: Vec::new(),
            extra_results: Vec::new(),
            pre_scored_query: None,
            selected: 0,
            category: None,
            hovered: None,
            prompt_title: None,
            scroll_offset: 0,
            pixel_scroll: 0.0,
            columns: 0,
            visible_rows: 0,
            ignore_mouse: false,
            sort_by_usage: false,
            default_view: String::new(),
        }
    }
}

impl LauncherPanel {
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn display_query(&self) -> String {
        if self.preedit.is_empty() {
            return self.query.clone();
        }
        let byte_idx = self
            .query
            .char_indices()
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.query.len());
        let mut out = String::with_capacity(self.query.len() + self.preedit.len());
        out.push_str(&self.query[..byte_idx]);
        out.push_str(&self.preedit);
        out.push_str(&self.query[byte_idx..]);
        out
    }
    pub fn results(&self) -> &[LauncherResult] {
        &self.results
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn select_visible_result(&mut self, index: usize) {
        if index < self.results.len() {
            self.selected = index;
        }
    }
    pub fn max_visible_rows(&self) -> usize {
        if self.visible_rows == 0 {
            MAX_VISIBLE_ROWS
        } else {
            self.visible_rows
        }
    }
    pub fn mode_indicator(&self) -> &'static str {
        let trimmed = self.query.trim_start();
        if matches_slash_prefix(trimmed, "/win") {
            "Window"
        } else if matches_slash_prefix(trimmed, "/calc") {
            "Calc"
        } else if matches_slash_prefix(trimmed, "/wall") {
            "Wallpaper"
        } else if matches_slash_prefix(trimmed, "/pan") {
            "Panels"
        } else if matches_slash_prefix(trimmed, "/session") {
            "Session"
        } else if matches_slash_prefix(trimmed, "/vm") {
            "VMs"
        } else if matches_slash_prefix(trimmed, "/p") {
            "Projects"
        } else if matches_slash_prefix(trimmed, "/clip") {
            "Clipboard"
        } else if matches_slash_prefix(trimmed, "/k") {
            "Keybinds"
        } else if matches_slash_prefix(trimmed, "/theme") {
            "Theme"
        } else if matches_slash_prefix(trimmed, "/ssh") {
            "SSH"
        } else if matches_slash_prefix(trimmed, "/kill") {
            "Kill"
        } else if matches_slash_prefix(trimmed, "/svc") {
            "Services"
        } else if trimmed == "/" || trimmed.starts_with('/') {
            "Providers"
        } else {
            match self.query.chars().next() {
                Some('>') => "Command",
                Some('=') => "Calc",
                Some('@') => "Window",
                Some('#') => "Wallpaper",
                _ => "Apps",
            }
        }
    }
    pub fn take_clipboard_output(&mut self) -> Option<String> {
        self.clipboard_output.take()
    }
    pub fn take_context_menu(&mut self) -> Option<usize> {
        self.pending_context_menu.take()
    }
    pub fn take_selection_reveal(&mut self) -> bool {
        std::mem::take(&mut self.pending_selection_reveal)
    }
    pub fn take_category_step(&mut self) -> isize {
        std::mem::take(&mut self.pending_category_step)
    }
    pub fn scroll_pixels(&mut self, delta_px: f32, viewport_h: f32, content_h: f32) -> bool {
        if !delta_px.is_finite()
            || delta_px == 0.0
            || !viewport_h.is_finite()
            || !content_h.is_finite()
        {
            return false;
        }
        if !self.pixel_scroll.is_finite() {
            self.pixel_scroll = 0.0;
        }
        let max_scroll = (content_h - viewport_h).max(0.0);
        if !max_scroll.is_finite() {
            return false;
        }
        let raw = self.pixel_scroll + delta_px;
        let next = if raw.is_finite() {
            raw.clamp(0.0, max_scroll)
        } else if delta_px > 0.0 {
            max_scroll
        } else {
            0.0
        };
        let changed = (next - self.pixel_scroll).abs() > 1e-4;
        self.pixel_scroll = next;
        changed
    }
    pub fn query_with_app_provider(
        &mut self,
        provider: &AppProvider,
        tracker: Option<&UsageTracker>,
        sort_by_usage: bool,
    ) {
        self.sort_by_usage = sort_by_usage;
        let query = if self.query.starts_with('/') {
            ""
        } else {
            self.query.as_str()
        };
        let mut results = provider.query(query);
        if let Some(tracker) = tracker {
            tracker.annotate(&mut results, provider.track_usage(), sort_by_usage);
            if sort_by_usage {
                results.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then_with(|| {
                            tracker
                                .count("Applications", &b.id)
                                .cmp(&tracker.count("Applications", &a.id))
                        })
                        .then_with(|| b.score.total_cmp(&a.score))
                        .then_with(|| a.title.cmp(&b.title))
                });
            }
        }
        self.source_results = results;
        self.pre_scored_query = if self.query.starts_with('/') {
            None
        } else {
            Some(self.query.clone())
        };
        self.filter();
    }
    pub fn apply_icon_paths(&mut self, icon_paths: &std::collections::HashMap<String, String>) {
        for list in [&mut self.source_results, &mut self.results] {
            for item in list.iter_mut() {
                if item.icon_path.as_os_str().is_empty() {
                    if let Some(path) = icon_paths.get(&item.id) {
                        item.icon_path = std::path::PathBuf::from(path);
                    }
                }
            }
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
        self.pre_scored_query = None;
        self.filter();
    }
    pub fn set_extra_results(&mut self, extras: Vec<LauncherResult>) {
        self.extra_results = extras;
        self.filter();
    }
    fn sync_from_text_input(&mut self) {
        self.query = self.text_input.value().to_owned();
        let byte_cursor = self.text_input.cursor().min(self.query.len());
        self.cursor = self.query[..byte_cursor].chars().count();
    }
    pub fn search(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.preedit.clear();
        self.text_input.set_value(self.query.clone());
        self.text_input.set_preedit("");
        self.cursor = self.query.chars().count();
        self.selected = 0;
        self.scroll_offset = 0;
        self.pixel_scroll = 0.0;
        self.filter();
    }
    pub fn reset(&mut self) {
        self.query.clear();
        self.preedit.clear();
        self.text_input.set_value("");
        self.text_input.set_preedit("");
        self.clipboard_output = None;
        self.pending_context_menu = None;
        self.pending_category_step = 0;
        self.pending_selection_reveal = false;
        self.cursor = 0;
        self.selected = 0;
        self.scroll_offset = 0;
        self.pixel_scroll = 0.0;
        self.hovered = None;
        self.extra_results.clear();
        self.pre_scored_query = None;
        self.filter();
    }
    fn sync_viewport(&mut self) {
        let cols = self.columns.max(1);
        let vis_rows = self.max_visible_rows();
        let page = vis_rows.saturating_mul(cols);
        let max_offset = self.results.len().saturating_sub(page);
        self.scroll_offset = self.scroll_offset.min(max_offset);
        if self.selected < self.scroll_offset {
            self.scroll_offset = (self.selected / cols).saturating_mul(cols);
        } else if self.selected >= self.scroll_offset.saturating_add(page) {
            let sel_row = self.selected / cols;
            self.scroll_offset = sel_row
                .saturating_add(1)
                .saturating_sub(vis_rows)
                .saturating_mul(cols);
        }
        self.scroll_offset = self.scroll_offset.min(max_offset);
    }
    fn filter(&mut self) {
        let empty_query = self.query.trim().is_empty();
        let pre_scored =
            !empty_query && self.pre_scored_query.as_deref() == Some(self.query.as_str());
        let default_view = if empty_query {
            self.default_view.as_str()
        } else {
            ""
        };
        let mut extras: Vec<LauncherResult> = self
            .extra_results
            .iter()
            .filter(|item| {
                self.category
                    .as_deref()
                    .is_none_or(|category| category == item.category)
                    && (default_view != "pinned" || item.pinned)
                    && (empty_query
                        || score(&self.query, &format!("{} {}", item.title, item.subtitle))
                            .is_finite())
            })
            .cloned()
            .collect();
        let mut scored: Vec<(f64, LauncherResult)> = self
            .source_results
            .iter()
            .filter_map(|item| {
                if self
                    .category
                    .as_deref()
                    .is_some_and(|category| category != item.category)
                {
                    return None;
                }
                if empty_query {
                    if default_view == "pinned" && !item.pinned {
                        return None;
                    }
                    return Some((0.0, item.clone()));
                }
                if pre_scored {
                    return Some((item.score, item.clone()));
                }
                let title_score = score(&self.query, &item.title);
                let combined_score =
                    score(&self.query, &format!("{} {}", item.title, item.subtitle));
                let best = if title_score.is_finite() {
                    title_score + 0.5
                } else {
                    combined_score
                };
                best.is_finite().then(|| (best, item.clone()))
            })
            .collect();
        if !empty_query && !pre_scored {
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        } else if empty_query && default_view == "recent" {
            scored.sort_by(|(_, a), (_, b)| {
                let a_recent = a.recently_used_index > 0 || a.score > 0.0;
                let b_recent = b.recently_used_index > 0 || b.score > 0.0;
                b_recent
                    .cmp(&a_recent)
                    .then_with(|| b.recently_used_index.cmp(&a.recently_used_index))
                    .then_with(|| b.score.total_cmp(&a.score))
            });
        }
        extras.extend(scored.into_iter().map(|(_, item)| item));
        self.results = extras;
        self.selected = self.selected.min(self.results.len().saturating_sub(1));
        self.sync_viewport();
    }
    fn move_selection(&mut self, selected: usize) {
        if !self.results.is_empty() {
            self.selected = selected.min(self.results.len() - 1);
            self.pending_selection_reveal = true;
            self.sync_viewport();
        }
    }
    fn scroll_by(&mut self, amount: isize) {
        let cols = self.columns.max(1);
        let vis_rows = self.max_visible_rows();
        let page = vis_rows.saturating_mul(cols);
        let max_offset = self.results.len().saturating_sub(page);
        let step = amount.unsigned_abs().saturating_mul(cols);
        self.scroll_offset = if amount < 0 {
            self.scroll_offset.saturating_sub(step)
        } else {
            self.scroll_offset.saturating_add(step).min(max_offset)
        };
        if self.selected < self.scroll_offset {
            self.selected = self.scroll_offset;
        } else if self.selected >= self.scroll_offset.saturating_add(page) {
            self.selected = self.scroll_offset.saturating_add(page).saturating_sub(1);
        }
        self.selected = self.selected.min(self.results.len().saturating_sub(1));
    }
    fn edit_text_key(&mut self, key: TextKey<'_>, mods: TextModifiers) {
        self.text_input.enabled = true;
        self.text_input.focus(true, 0);
        let result = self.text_input.handle_key(key, mods, 0);
        if let Some(clip) = result.clipboard {
            self.clipboard_output = Some(clip);
        }
        self.finish_edit(result.changed);
    }
    pub fn finish_edit(&mut self, changed: bool) {
        self.sync_from_text_input();
        if changed {
            self.selected = 0;
            self.scroll_offset = 0;
            self.pixel_scroll = 0.0;
            self.filter();
        }
    }
    pub fn handle_input(&mut self, event: &InputEvent) -> Option<LauncherAction> {
        let cols = self.columns.max(1);
        let vis_rows = self.max_visible_rows();
        match event {
            InputEvent::TextInput(kaze_ui::input::TextEvent::PreeditRange {
                text,
                cursor_begin,
                cursor_end,
            }) => {
                self.preedit.clone_from(text);
                self.text_input
                    .set_preedit_with_range(text, *cursor_begin, *cursor_end);
                None
            }
            InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit(text)) => {
                self.preedit = text.clone();
                self.text_input.set_preedit(text);
                None
            }
            InputEvent::TextInput(kaze_ui::input::TextEvent::DeleteSurrounding {
                before_bytes,
                after_bytes,
            }) => {
                let caret_byte = self
                    .query
                    .char_indices()
                    .nth(self.cursor)
                    .map(|(i, _)| i)
                    .unwrap_or(self.query.len());
                let mut start = caret_byte.saturating_sub(*before_bytes);
                while start > 0 && !self.query.is_char_boundary(start) {
                    start -= 1;
                }
                let mut end = caret_byte
                    .saturating_add(*after_bytes)
                    .min(self.query.len());
                while end < self.query.len() && !self.query.is_char_boundary(end) {
                    end += 1;
                }
                if start < end {
                    self.preedit.clear();
                    self.text_input.set_preedit("");
                    self.text_input.set_selection(start, end);
                    self.edit_text_key(TextKey::Backspace, TextModifiers::default());
                }
                None
            }
            InputEvent::TextInput(kaze_ui::input::TextEvent::Paste(text)) => {
                self.preedit.clear();
                self.text_input.set_preedit("");
                self.edit_text_key(TextKey::Paste(text), TextModifiers::default());
                None
            }
            InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(text)) => {
                self.preedit.clear();
                self.text_input.set_preedit("");
                self.edit_text_key(TextKey::Text(text), TextModifiers::default());
                None
            }
            InputEvent::KeyPress { key, modifiers } => {
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                if (modifiers.control || modifiers.alt) && !modifiers.shift {
                    if let Some(idx) = shortcut_digit_index(key.as_str()) {
                        if let Some(item) = self.results.get(idx) {
                            let id = item.id.clone();
                            self.selected = idx;
                            self.sync_viewport();
                            return Some(LauncherAction::Activate(id));
                        }
                        return None;
                    }
                }
                match key.as_str() {
                    "c" | "C" if modifiers.control && !modifiers.shift => {
                        if self.text_input.selection().is_some() {
                            self.edit_text_key(TextKey::Copy, mods);
                            None
                        } else {
                            self.results
                                .get(self.selected)
                                .map(|item| LauncherAction::CopySelected(item.id.clone()))
                        }
                    }
                    "x" | "X" if modifiers.control => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Cut, mods);
                        None
                    }
                    "z" | "Z" if modifiers.control && modifiers.shift => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Redo, mods);
                        None
                    }
                    "z" | "Z" if modifiers.control => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Undo, mods);
                        None
                    }
                    "y" | "Y" if modifiers.control => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Redo, mods);
                        None
                    }
                    "a" | "A" if modifiers.control && modifiers.shift => {
                        self.edit_text_key(TextKey::SelectAll, mods);
                        None
                    }
                    "a" | "A" if modifiers.control => {
                        self.cursor = 0;
                        self.text_input.set_selection(0, 0);
                        None
                    }
                    "e" | "E" if modifiers.control => {
                        self.cursor = self.query.chars().count();
                        let len = self.query.len();
                        self.text_input.set_selection(len, len);
                        None
                    }
                    "u" | "U" if modifiers.control => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        let cur = self.text_input.cursor();
                        if cur > 0 {
                            if cur == self.text_input.value().len()
                                && self.text_input.selection().is_none()
                            {
                                self.text_input.enabled = true;
                                self.text_input.focus(true, 0);
                                if self.text_input.clear(0) {
                                    self.sync_from_text_input();
                                    self.selected = 0;
                                    self.scroll_offset = 0;
                                    self.pixel_scroll = 0.0;
                                    self.filter();
                                }
                            } else {
                                self.text_input.set_selection(0, cur);
                                self.edit_text_key(TextKey::Backspace, TextModifiers::default());
                            }
                        }
                        None
                    }
                    "w" | "W" if modifiers.control => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(
                            TextKey::Backspace,
                            TextModifiers {
                                ctrl: true,
                                ..TextModifiers::default()
                            },
                        );
                        None
                    }
                    "n" | "N" if modifiers.control => {
                        self.move_selection(self.selected.saturating_add(cols));
                        None
                    }
                    "p" | "P" if modifiers.control => {
                        self.move_selection(self.selected.saturating_sub(cols));
                        None
                    }
                    "ArrowDown" | "Down" => {
                        self.move_selection(self.selected.saturating_add(cols));
                        None
                    }
                    "ArrowUp" | "Up" => {
                        self.move_selection(self.selected.saturating_sub(cols));
                        None
                    }
                    "ArrowLeft" | "Left" => {
                        if cols > 1 && !modifiers.control && !modifiers.shift {
                            self.move_selection(self.selected.saturating_sub(1));
                        } else {
                            self.edit_text_key(TextKey::Left, mods);
                        }
                        None
                    }
                    "ArrowRight" | "Right" => {
                        if cols > 1 && !modifiers.control && !modifiers.shift {
                            self.move_selection(self.selected.saturating_add(1));
                        } else {
                            self.edit_text_key(TextKey::Right, mods);
                        }
                        None
                    }
                    "PageDown" | "Next" => {
                        self.move_selection(
                            self.selected.saturating_add(vis_rows.saturating_mul(cols)),
                        );
                        None
                    }
                    "PageUp" | "Prior" => {
                        self.move_selection(
                            self.selected.saturating_sub(vis_rows.saturating_mul(cols)),
                        );
                        None
                    }
                    "Home" => {
                        if self.query.is_empty() && !modifiers.shift {
                            self.move_selection(0);
                        } else {
                            self.edit_text_key(TextKey::Home, mods);
                        }
                        None
                    }
                    "End" => {
                        if self.query.is_empty() && !modifiers.shift {
                            self.move_selection(self.results.len().saturating_sub(1));
                        } else {
                            self.edit_text_key(TextKey::End, mods);
                        }
                        None
                    }
                    "Tab" if modifiers.control && modifiers.shift => {
                        self.pending_category_step = self.pending_category_step.saturating_sub(1);
                        None
                    }
                    "Tab" if modifiers.control => {
                        self.pending_category_step = self.pending_category_step.saturating_add(1);
                        None
                    }
                    "ISO_Left_Tab" if modifiers.control => {
                        self.pending_category_step = self.pending_category_step.saturating_sub(1);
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
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Backspace, mods);
                        None
                    }
                    "Delete" => {
                        self.preedit.clear();
                        self.text_input.set_preedit("");
                        self.edit_text_key(TextKey::Delete, mods);
                        None
                    }
                    "Enter" | "Return" | "KP_Enter" if modifiers.control && !modifiers.shift => {
                        self.results
                            .get(self.selected)
                            .map(|item| LauncherAction::ActivateSecondary(item.id.clone()))
                    }
                    "Enter" | "Return" | "KP_Enter" if modifiers.shift => {
                        if self.selected < self.results.len() {
                            self.pending_context_menu = Some(self.selected);
                        }
                        None
                    }
                    "Enter" | "Return" | "KP_Enter" => self
                        .results
                        .get(self.selected)
                        .map(|item| LauncherAction::Activate(item.id.clone())),
                    "Escape" => Some(LauncherAction::Close),
                    _ => None,
                }
            }
            InputEvent::Scroll { dy, .. } => {
                let steps = dy.round() as isize;
                let clamped = if steps == 0 && dy.abs() > 1e-4 {
                    if *dy > 0.0 {
                        1
                    } else {
                        -1
                    }
                } else {
                    steps.clamp(-3, 3)
                };
                self.scroll_by(clamped);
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
    fn pointer_row_index(&self, point: Point, bounds: Rect) -> Option<usize> {
        let list_y = bounds.y + LIST_TOP;
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !bounds.x.is_finite()
            || !bounds.y.is_finite()
            || !bounds.width.is_finite()
            || !bounds.height.is_finite()
            || point.x < bounds.x
            || point.x >= bounds.x + bounds.width
            || point.y < list_y
            || point.y >= bounds.y + bounds.height
        {
            return None;
        }
        let vis_rows = self.max_visible_rows();
        let index = self
            .scroll_offset
            .saturating_add(((point.y - list_y) / ROW_HEIGHT) as usize);
        (index < self.results.len() && index < self.scroll_offset.saturating_add(vis_rows))
            .then_some(index)
    }
    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> Option<LauncherAction> {
        match event {
            InputEvent::Move(p) => {
                if self.ignore_mouse {
                    return None;
                }
                self.hovered = self.pointer_row_index(p, bounds);
                None
            }
            InputEvent::Leave => {
                self.hovered = None;
                None
            }
            InputEvent::Scroll { .. } => None,
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                let index = self.pointer_row_index(position, bounds)?;
                self.select_visible_result(index);
                self.results
                    .get(index)
                    .map(|item| LauncherAction::Activate(item.id.clone()))
            }
            InputEvent::Press { position, button } if button == 3 || button == 0x111 => {
                if let Some(index) = self.pointer_row_index(position, bounds) {
                    self.select_visible_result(index);
                    self.pending_context_menu = Some(index);
                }
                None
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
        let end = self
            .results
            .len()
            .min(self.scroll_offset.saturating_add(self.max_visible_rows()));
        let start = self.scroll_offset.min(end);
        for (row, index) in (start..end).enumerate() {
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

fn matches_slash_prefix(trimmed: &str, prefix: &str) -> bool {
    trimmed == prefix
        || trimmed
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(' '))
}

fn shortcut_digit_index(key: &str) -> Option<usize> {
    match key {
        "1" | "KP_1" => Some(0),
        "2" | "KP_2" => Some(1),
        "3" | "KP_3" => Some(2),
        "4" | "KP_4" => Some(3),
        "5" | "KP_5" => Some(4),
        "6" | "KP_6" => Some(5),
        "7" | "KP_7" => Some(6),
        "8" | "KP_8" => Some(7),
        "9" | "KP_9" => Some(8),
        _ => None,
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

    #[test]
    fn text_editing_prefixes_grid_and_context_menu_work() {
        let mut panel = LauncherPanel {
            columns: 3,
            ..LauncherPanel::default()
        };
        panel.set_results(results(9));
        let _ = panel.handle_input(&InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(
            "alpha beta".into(),
        )));
        assert_eq!(panel.query(), "alpha beta");
        assert_eq!(panel.cursor, 10);
        let ctrl = InputEvent::KeyPress {
            key: "Left".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        let _ = panel.handle_input(&ctrl);
        assert!(panel.cursor < 10);

        panel.search("/emoji fire");
        assert!(panel.results().is_empty());

        panel.search("/win");
        assert_eq!(panel.mode_indicator(), "Window");

        panel.search("");
        assert!(panel.scroll_pixels(36.0, 200.0, 600.0));
        assert_eq!(panel.pixel_scroll, 36.0);

        let _ = panel.handle_input(&key("ArrowDown"));
        assert_eq!(panel.selected(), 3);
        let _ = panel.handle_input(&key("ArrowRight"));
        assert_eq!(panel.selected(), 4);

        let shift_enter = InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        };
        let _ = panel.handle_input(&shift_enter);
        assert_eq!(panel.take_context_menu(), Some(4));

        let ctrl_tab = InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        let _ = panel.handle_input(&ctrl_tab);
        assert_eq!(panel.take_category_step(), 1);
    }

    #[test]
    fn default_view_pinned_and_recent_control_empty_query_results() {
        let items = vec![
            LauncherResult {
                id: "alpha".into(),
                title: "Alpha".into(),
                pinned: false,
                recently_used_index: 1,
                ..LauncherResult::default()
            },
            LauncherResult {
                id: "beta".into(),
                title: "Beta".into(),
                pinned: true,
                recently_used_index: 0,
                ..LauncherResult::default()
            },
            LauncherResult {
                id: "gamma".into(),
                title: "Gamma".into(),
                pinned: false,
                recently_used_index: 3,
                ..LauncherResult::default()
            },
            LauncherResult {
                id: "delta".into(),
                title: "Delta".into(),
                pinned: true,
                recently_used_index: 0,
                ..LauncherResult::default()
            },
        ];

        let mut pinned_panel = LauncherPanel {
            default_view: "pinned".into(),
            ..LauncherPanel::default()
        };
        pinned_panel.set_results(items.clone());
        let ids: Vec<&str> = pinned_panel
            .results()
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(ids, vec!["beta", "delta"]);

        pinned_panel.search("gamma");
        let search_ids: Vec<&str> = pinned_panel
            .results()
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(search_ids, vec!["gamma"]);

        pinned_panel.search("   ");
        let blank_ids: Vec<&str> = pinned_panel
            .results()
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(blank_ids, vec!["beta", "delta"]);

        let mut recent_panel = LauncherPanel {
            default_view: "recent".into(),
            ..LauncherPanel::default()
        };
        recent_panel.set_results(items.clone());
        let recent_ids: Vec<&str> = recent_panel
            .results()
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(recent_ids, vec!["gamma", "alpha", "beta", "delta"]);

        let mut all_panel = LauncherPanel {
            default_view: "all".into(),
            ..LauncherPanel::default()
        };
        all_panel.set_results(items);
        let all_ids: Vec<&str> = all_panel.results().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(all_ids, vec!["alpha", "beta", "gamma", "delta"]);
    }

    #[test]
    fn mode_indicator_recognizes_all_builtin_slash_prefixes() {
        let cases = [
            ("/win", "Window"),
            ("/win firefox", "Window"),
            ("/calc 2+2", "Calc"),
            ("/wall nature", "Wallpaper"),
            ("/pan settings", "Panels"),
            ("/session lock", "Session"),
            ("/vm alpine", "VMs"),
            ("/p", "Projects"),
            ("/p kaze", "Projects"),
            ("/clip hello", "Clipboard"),
            ("/k terminal", "Keybinds"),
            ("/theme dark", "Theme"),
            ("/ssh prod", "SSH"),
            ("/kill node", "Kill"),
            ("/svc kaze", "Services"),
            ("/unknown", "Providers"),
            ("/", "Providers"),
        ];
        let mut panel = LauncherPanel::default();
        for (query, expected) in cases {
            panel.search(query);
            assert_eq!(panel.mode_indicator(), expected, "query={query}");
        }
    }

    #[test]
    fn query_with_app_provider_preserves_keyword_matches_and_usage_order() {
        use kaze_launcher::DesktopEntry;
        use std::path::PathBuf;

        let entries = vec![
            DesktopEntry {
                id: "alpha.desktop".into(),
                id_lower: "alpha.desktop".into(),
                path: PathBuf::from("/usr/share/applications/alpha.desktop"),
                name: "Alpha".into(),
                name_lower: "alpha".into(),
                keywords: vec!["browser".into()],
                keywords_lower: "browser;".into(),
                ..DesktopEntry::default()
            },
            DesktopEntry {
                id: "zeta.desktop".into(),
                id_lower: "zeta.desktop".into(),
                path: PathBuf::from("/usr/share/applications/zeta.desktop"),
                name: "Zeta".into(),
                name_lower: "zeta".into(),
                keywords: vec!["browser".into()],
                keywords_lower: "browser;".into(),
                ..DesktopEntry::default()
            },
        ];
        let provider = AppProvider {
            entries,
            pinned: std::collections::HashSet::new(),
            hidden: std::collections::HashSet::new(),
            show_app_actions: false,
        };
        let tmp_dir =
            std::env::temp_dir().join(format!("kaze-launcher-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let mut tracker = UsageTracker::load(&tmp_dir);
        let _ = tracker.record("Applications", "/usr/share/applications/zeta.desktop");
        let _ = tracker.record("Applications", "/usr/share/applications/zeta.desktop");
        let _ = tracker.record("Applications", "/usr/share/applications/zeta.desktop");

        let mut panel = LauncherPanel::default();
        panel.search("browser");
        panel.query_with_app_provider(&provider, Some(&tracker), true);
        let ids: Vec<&str> = panel.results().iter().map(|r| r.id.as_str()).collect();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert_eq!(
            ids,
            vec![
                "/usr/share/applications/zeta.desktop",
                "/usr/share/applications/alpha.desktop",
            ]
        );
    }

    #[test]
    fn keyboard_shortcuts_ctrl_digit_ctrl_c_and_ctrl_return() {
        let mut panel = LauncherPanel::default();
        panel.set_results(results(10));

        let ctrl_3 = InputEvent::KeyPress {
            key: "3".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(
            panel.handle_input(&ctrl_3),
            Some(LauncherAction::Activate("item-2".into()))
        );
        assert_eq!(panel.selected(), 2);

        let alt_5 = InputEvent::KeyPress {
            key: "KP_5".into(),
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(
            panel.handle_input(&alt_5),
            Some(LauncherAction::Activate("item-4".into()))
        );
        assert_eq!(panel.selected(), 4);

        let ctrl_c = InputEvent::KeyPress {
            key: "c".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(
            panel.handle_input(&ctrl_c),
            Some(LauncherAction::CopySelected("item-4".into()))
        );

        let ctrl_return = InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(
            panel.handle_input(&ctrl_return),
            Some(LauncherAction::ActivateSecondary("item-4".into()))
        );
    }

    #[test]
    fn commit_edits_preserve_undo_redo_selection_and_clear_preedit() {
        let mut panel = LauncherPanel::default();
        let commit =
            |text: &str| InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(text.into()));
        let preedit =
            |text: &str| InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit(text.into()));
        let ctrl = |key: &str| InputEvent::KeyPress {
            key: key.into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        };
        let ctrl_shift = |key: &str| InputEvent::KeyPress {
            key: key.into(),
            modifiers: Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            },
        };

        let _ = panel.handle_input(&preedit("he"));
        let _ = panel.handle_input(&commit("hello"));
        assert_eq!(panel.query(), "hello");
        assert!(panel.preedit.is_empty());

        let _ = panel.handle_input(&ctrl("z"));
        assert_eq!(panel.query(), "");
        let _ = panel.handle_input(&ctrl("y"));
        assert_eq!(panel.query(), "hello");

        let _ = panel.handle_input(&ctrl_shift("a"));
        let _ = panel.handle_input(&commit("x"));
        assert_eq!(panel.query(), "x");
        let _ = panel.handle_input(&ctrl("z"));
        assert_eq!(panel.query(), "hello");
        let _ = panel.handle_input(&ctrl("e"));

        let _ = panel.handle_input(&commit(" world"));
        assert_eq!(panel.query(), "hello world");
        let _ = panel.handle_input(&preedit("!"));
        let _ = panel.handle_input(&ctrl("w"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello ");
        let _ = panel.handle_input(&ctrl("z"));
        assert_eq!(panel.query(), "hello world");

        let _ = panel.handle_input(&preedit("?"));
        let _ = panel.handle_input(&ctrl("u"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "");
        let _ = panel.handle_input(&ctrl("z"));
        assert_eq!(panel.query(), "hello world");

        let _ = panel.handle_input(&preedit("p"));
        let _ = panel.handle_input(&key("Backspace"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello worl");

        let _ = panel.handle_input(&preedit("q"));
        let _ = panel.handle_input(&InputEvent::TextInput(kaze_ui::input::TextEvent::Paste(
            "d".into(),
        )));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello world");

        let _ = panel.handle_input(&preedit("r"));
        let _ = panel.handle_input(&InputEvent::TextInput(
            kaze_ui::input::TextEvent::DeleteSurrounding {
                before_bytes: 5,
                after_bytes: 0,
            },
        ));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello ");
        let _ = panel.handle_input(&preedit("u"));
        let _ = panel.handle_input(&ctrl("z"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello world");

        let _ = panel.handle_input(&ctrl_shift("a"));
        let _ = panel.handle_input(&key("ArrowLeft"));
        assert_eq!(panel.cursor, 0);
        let _ = panel.handle_input(&ctrl_shift("a"));
        let _ = panel.handle_input(&preedit("c"));
        let _ = panel.handle_input(&ctrl("x"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "");
        let _ = panel.handle_input(&preedit("y"));
        let _ = panel.handle_input(&ctrl("z"));
        assert!(panel.preedit.is_empty());
        assert_eq!(panel.query(), "hello world");
        panel.cursor = usize::MAX;
        let _ = panel.handle_input(&key("ArrowRight"));
        assert_eq!(panel.cursor, "hello world".chars().count());
    }

    #[test]
    fn pointer_bounds_infinity_leave_and_visible_rows_are_safe() {
        let mut panel = LauncherPanel {
            visible_rows: 3,
            ..LauncherPanel::default()
        };
        panel.set_results(results(10));
        panel.scroll_offset = 1;
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 300.0,
        };
        assert_eq!(
            panel.handle_pointer(
                InputEvent::Move(Point {
                    x: 10.0,
                    y: f32::INFINITY,
                }),
                bounds,
            ),
            None
        );
        assert_eq!(panel.hovered, None);
        assert_eq!(
            panel.handle_pointer(
                InputEvent::Press {
                    position: Point { x: -50.0, y: 70.0 },
                    button: 1,
                },
                bounds,
            ),
            None
        );
        assert_eq!(
            panel.handle_pointer(
                InputEvent::Press {
                    position: Point {
                        x: 50.0,
                        y: bounds.height + 20.0,
                    },
                    button: 1,
                },
                bounds,
            ),
            None
        );
        let _ = panel.handle_pointer(InputEvent::Move(Point { x: 50.0, y: 70.0 }), bounds);
        assert_eq!(panel.hovered, Some(1));
        let _ = panel.handle_pointer(InputEvent::Leave, bounds);
        assert_eq!(panel.hovered, None);

        let (_, draw) = panel.render(&ThemeStyle::dark_default(), bounds);
        let result_hits = draw
            .hit_regions
            .iter()
            .filter(|h| h.id.starts_with("result:"))
            .count();
        assert_eq!(result_hits, 3);

        panel.columns = usize::MAX;
        panel.scroll_offset = 1;
        let _ = panel.handle_input(&InputEvent::Scroll {
            position: Point::default(),
            dx: 0.0,
            dy: 1.0,
        });
        assert!(panel.scroll_offset <= 1);
        assert!(!panel.scroll_pixels(f32::MAX, -f32::MAX, f32::MAX));
        assert!(panel.pixel_scroll.is_finite());
    }
}
