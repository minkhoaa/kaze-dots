use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ComponentId, ControlState,
    DesignTokens, ForegroundRole, TypeRole, EDGE_MARGIN, HAIRLINE, MENU_ROW_GAP, POPOVER_GAP,
    SCROLL_TRACK, TEXT_CONTRAST,
};
use kaze_core::{
    bar_anchored_placement, Anchor, AppState, BarEdgeInfo, BarPopoverAlign, BarPosition, Color,
    CornerRadii, EdgeInsets, HitTarget, IconKind, KeyEvent, KeyboardMode, Layer, PaintCmd,
    PointerButton, Rect, SurfaceSpec, TextAlign,
};

use crate::primitives::{self, Content, Control};

pub const MAX_VISIBLE_ROWS: usize = 14;
pub const BACK_TARGET_ID: &str = "menu:back";

const KEY_BACKSPACE: u32 = 0xff08;
const KEY_RETURN: u32 = 0xff0d;
const KEY_ESCAPE: u32 = 0xff1b;
const KEY_SPACE: u32 = 0x0020;
const KEY_HOME: u32 = 0xff50;
const KEY_LEFT: u32 = 0xff51;
const KEY_UP: u32 = 0xff52;
const KEY_RIGHT: u32 = 0xff53;
const KEY_DOWN: u32 = 0xff54;
const KEY_PAGE_UP: u32 = 0xff55;
const KEY_PAGE_DOWN: u32 = 0xff56;
const KEY_END: u32 = 0xff57;
const KEY_KP_ENTER: u32 = 0xff8d;

const MIN_MENU_WIDTH: f32 = 168.0;
const MAX_MENU_WIDTH: f32 = 320.0;
const ROW_PAD_X: f32 = 10.0;
const LEFT_ICON_SLOT: f32 = 16.0;
const LEFT_ICON_GAP: f32 = 8.0;
const RIGHT_SLOT_GAP: f32 = 10.0;
const SEP_HEIGHT: f32 = 9.0;
const SECTION_HEIGHT: f32 = 22.0;
const SCROLL_GUTTER: f32 = 6.0;
const DOCK_GAP: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuToggle {
    #[default]
    None,
    Check(bool),
    Radio(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Action {
        id: String,
        label: String,
        icon: Option<IconKind>,
        shortcut: Option<String>,
        toggle: MenuToggle,
        danger: bool,
        enabled: bool,
        has_submenu: bool,
    },
    SectionLabel(String),
    Separator,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuNavState {
    pub focused: Option<String>,
    pub scroll: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuOutcome {
    Ignored,
    Redraw,
    Activate(String),
    OpenSubmenu(String),
    Back,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBarAlign {
    Start,
    End,
    Pointer { pos: i32, output_span: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAnchor {
    Bar {
        bar: Option<BarEdgeInfo>,
        align: MenuBarAlign,
    },
    Dock {
        position: BarPosition,
        depth: i32,
        margin_edge: i32,
        icon_center: Option<i32>,
        output_span: i32,
    },
}

pub struct MenuBuildParams<'a> {
    pub id: &'a str,
    pub namespace: &'a str,
    pub output_name: Option<String>,
    pub output_height: u32,
    pub entries: &'a [MenuEntry],
    pub header_back: Option<&'a str>,
    pub nav: &'a MenuNavState,
    pub anchor: MenuAnchor,
}

pub fn normalize_entries(entries: &[MenuEntry]) -> Vec<MenuEntry> {
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            MenuEntry::Separator => {
                if !out.is_empty() && !matches!(out.last(), Some(MenuEntry::Separator)) {
                    out.push(MenuEntry::Separator);
                }
            }
            MenuEntry::SectionLabel(label) => {
                if !label.trim().is_empty() {
                    out.push(MenuEntry::SectionLabel(label.clone()));
                }
            }
            MenuEntry::Action { .. } => out.push(entry.clone()),
        }
    }
    while matches!(out.last(), Some(MenuEntry::Separator)) {
        out.pop();
    }
    out
}

pub fn menu_row_height(tokens: &DesignTokens) -> f32 {
    if tokens.geometry.row_height.0 <= 32.0 {
        32.0
    } else {
        34.0
    }
}

pub fn visible_row_cap(tokens: &DesignTokens, output_height: u32, has_back: bool) -> usize {
    let row_h = menu_row_height(tokens);
    let row_gap = MENU_ROW_GAP.0;
    let pad_y = tokens.components.metrics(ComponentId::ContextMenu).pad_y.0;
    let back_h = if has_back {
        row_h + SEP_HEIGHT + row_gap * 2.0
    } else {
        0.0
    };
    let avail = if output_height > 0 {
        (output_height as f32 - 96.0).max(200.0)
    } else {
        540.0
    };
    let usable = (avail - pad_y * 2.0 - back_h).max(row_h);
    let by_height = ((usable + row_gap) / (row_h + row_gap)).floor() as usize;
    by_height.clamp(1, MAX_VISIBLE_ROWS)
}

fn entry_window(total: usize, scroll: usize, cap: usize) -> (usize, usize, bool) {
    let cap = cap.max(1);
    if total <= cap {
        return (0, total, false);
    }
    let max_scroll = total - cap;
    let start = scroll.min(max_scroll);
    (start, (start + cap).min(total), true)
}

fn focusable_indices(entries: &[MenuEntry]) -> Vec<(usize, &str, bool)> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| match entry {
            MenuEntry::Action {
                id,
                enabled: true,
                has_submenu,
                ..
            } => Some((idx, id.as_str(), *has_submenu)),
            _ => None,
        })
        .collect()
}

impl MenuNavState {
    pub fn reset(&mut self) {
        self.focused = None;
        self.scroll = 0;
    }

    pub fn hover_at(&mut self, target_id: Option<&str>) -> bool {
        let Some(id) = target_id.filter(|id| !id.is_empty()) else {
            return false;
        };
        if self.focused.as_deref() == Some(id) {
            return false;
        }
        self.focused = Some(id.to_string());
        true
    }

    pub fn clear_hover(&mut self) -> bool {
        self.focused.take().is_some()
    }

    pub fn scroll_by(&mut self, delta_y: f64, entries: &[MenuEntry], cap: usize) -> bool {
        let normalized = normalize_entries(entries);
        let max_scroll = normalized.len().saturating_sub(cap.max(1));
        if max_scroll == 0 {
            let changed = self.scroll != 0;
            self.scroll = 0;
            return changed;
        }
        let step = if delta_y > 0.0 {
            1isize
        } else if delta_y < 0.0 {
            -1isize
        } else {
            0
        };
        if step == 0 {
            return false;
        }
        let next = (self.scroll as isize + step).clamp(0, max_scroll as isize) as usize;
        if next == self.scroll {
            return false;
        }
        self.scroll = next;
        true
    }

    pub fn handle_key(
        &mut self,
        key: &KeyEvent,
        entries: &[MenuEntry],
        has_back: bool,
        cap: usize,
    ) -> MenuOutcome {
        if !key.pressed {
            return MenuOutcome::Ignored;
        }
        if key.keysym == KEY_ESCAPE {
            return MenuOutcome::Close;
        }
        let normalized = normalize_entries(entries);
        let items = focusable_indices(&normalized);
        let cap = cap.max(1);
        match key.keysym {
            KEY_LEFT | KEY_BACKSPACE => {
                if has_back {
                    MenuOutcome::Back
                } else {
                    MenuOutcome::Ignored
                }
            }
            KEY_RIGHT => {
                let Some(cur) = self.focused.as_deref() else {
                    return MenuOutcome::Ignored;
                };
                if items.iter().any(|(_, id, has_sub)| *id == cur && *has_sub) {
                    MenuOutcome::OpenSubmenu(cur.to_string())
                } else {
                    MenuOutcome::Ignored
                }
            }
            KEY_RETURN | KEY_KP_ENTER | KEY_SPACE => {
                let Some(cur) = self.focused.as_deref() else {
                    return MenuOutcome::Ignored;
                };
                if has_back && cur == BACK_TARGET_ID {
                    return MenuOutcome::Back;
                }
                if let Some((_, _, has_sub)) = items.iter().find(|(_, id, _)| *id == cur) {
                    if *has_sub {
                        MenuOutcome::OpenSubmenu(cur.to_string())
                    } else {
                        MenuOutcome::Activate(cur.to_string())
                    }
                } else {
                    MenuOutcome::Ignored
                }
            }
            KEY_DOWN => self.move_focus(&items, 1, cap),
            KEY_UP => self.move_focus(&items, -1, cap),
            KEY_HOME => self.jump_focus(&items, true, cap),
            KEY_END => self.jump_focus(&items, false, cap),
            KEY_PAGE_DOWN => self.page_focus(&items, true, cap),
            KEY_PAGE_UP => self.page_focus(&items, false, cap),
            _ => MenuOutcome::Ignored,
        }
    }

    pub fn handle_click(
        &mut self,
        target_id: &str,
        button: PointerButton,
        entries: &[MenuEntry],
        has_back: bool,
    ) -> MenuOutcome {
        if button == PointerButton::Right {
            return MenuOutcome::Close;
        }
        if button != PointerButton::Left {
            return MenuOutcome::Ignored;
        }
        if has_back && target_id == BACK_TARGET_ID {
            return MenuOutcome::Back;
        }
        let normalized = normalize_entries(entries);
        for entry in &normalized {
            if let MenuEntry::Action {
                id,
                enabled: true,
                has_submenu,
                ..
            } = entry
            {
                if id == target_id {
                    self.focused = Some(id.clone());
                    return if *has_submenu {
                        MenuOutcome::OpenSubmenu(id.clone())
                    } else {
                        MenuOutcome::Activate(id.clone())
                    };
                }
            }
        }
        MenuOutcome::Ignored
    }

    fn move_focus(
        &mut self,
        items: &[(usize, &str, bool)],
        delta: isize,
        cap: usize,
    ) -> MenuOutcome {
        if items.is_empty() {
            return MenuOutcome::Ignored;
        }
        let next_pos = match self
            .focused
            .as_deref()
            .and_then(|cur| items.iter().position(|(_, id, _)| *id == cur))
        {
            Some(pos) => (pos as isize + delta).rem_euclid(items.len() as isize) as usize,
            None if delta >= 0 => 0,
            None => items.len() - 1,
        };
        self.select_item(items[next_pos].0, items[next_pos].1, cap)
    }

    fn jump_focus(
        &mut self,
        items: &[(usize, &str, bool)],
        first: bool,
        cap: usize,
    ) -> MenuOutcome {
        let Some(&(entry_idx, id, _)) = (if first { items.first() } else { items.last() }) else {
            return MenuOutcome::Ignored;
        };
        self.select_item(entry_idx, id, cap)
    }

    fn page_focus(&mut self, items: &[(usize, &str, bool)], down: bool, cap: usize) -> MenuOutcome {
        if items.is_empty() {
            return MenuOutcome::Ignored;
        }
        let cur_pos = self
            .focused
            .as_deref()
            .and_then(|cur| items.iter().position(|(_, id, _)| *id == cur))
            .unwrap_or(0);
        let step = cap.max(1);
        let next_pos = if down {
            (cur_pos + step).min(items.len() - 1)
        } else {
            cur_pos.saturating_sub(step)
        };
        self.select_item(items[next_pos].0, items[next_pos].1, cap)
    }

    fn select_item(&mut self, entry_idx: usize, id: &str, cap: usize) -> MenuOutcome {
        let old_focus = self.focused.clone();
        let old_scroll = self.scroll;
        self.focused = Some(id.to_string());
        if entry_idx < self.scroll {
            self.scroll = entry_idx;
        } else if entry_idx >= self.scroll + cap {
            self.scroll = entry_idx + 1 - cap;
        }
        if self.focused != old_focus || self.scroll != old_scroll {
            MenuOutcome::Redraw
        } else {
            MenuOutcome::Ignored
        }
    }
}

pub fn build_menu_surface(state: &AppState, params: MenuBuildParams<'_>) -> SurfaceSpec {
    let tokens = state.design.as_ref();
    let menu_metrics = tokens.components.metrics(ComponentId::ContextMenu);
    let pad_x = menu_metrics.pad_x.0;
    let pad_y = menu_metrics.pad_y.0;
    let row_h = menu_row_height(tokens);
    let row_gap = MENU_ROW_GAP.0;
    let has_back = params.header_back.is_some();

    let normalized = normalize_entries(params.entries);
    let cap = visible_row_cap(tokens, params.output_height, has_back);
    let (win_start, win_end, scrollable) = entry_window(normalized.len(), params.nav.scroll, cap);
    let visible = &normalized[win_start..win_end];

    let has_left_slot = normalized.iter().any(|entry| {
        matches!(
            entry,
            MenuEntry::Action { icon, toggle, .. }
                if icon.is_some() || *toggle != MenuToggle::None
        )
    });

    let left_col = if has_left_slot {
        LEFT_ICON_SLOT + LEFT_ICON_GAP
    } else {
        0.0
    };
    let mut natural_w = MIN_MENU_WIDTH;
    if let Some(title) = params.header_back {
        let est = pad_x * 2.0
            + ROW_PAD_X * 2.0
            + LEFT_ICON_SLOT
            + LEFT_ICON_GAP
            + estimate_text_width(title, 7.6);
        natural_w = natural_w.max(est);
    }
    for entry in &normalized {
        let est = match entry {
            MenuEntry::Action {
                label,
                icon,
                shortcut,
                toggle,
                has_submenu,
                ..
            } => {
                let right_w = right_column_width(
                    shortcut.as_deref(),
                    *has_submenu,
                    icon.is_some()
                        && matches!(toggle, MenuToggle::Check(true) | MenuToggle::Radio(true)),
                );
                let right_total = if right_w > 0.0 {
                    right_w + RIGHT_SLOT_GAP
                } else {
                    0.0
                };
                pad_x * 2.0
                    + ROW_PAD_X * 2.0
                    + left_col
                    + estimate_text_width(label, 7.8)
                    + right_total
            }
            MenuEntry::SectionLabel(label) => {
                pad_x * 2.0 + ROW_PAD_X * 2.0 + estimate_text_width(label, 6.8)
            }
            MenuEntry::Separator => MIN_MENU_WIDTH,
        };
        natural_w = natural_w.max(est);
    }
    let scroll_extra = if scrollable { SCROLL_GUTTER } else { 0.0 };
    let width = (natural_w + scroll_extra)
        .clamp(MIN_MENU_WIDTH, MAX_MENU_WIDTH)
        .ceil() as u32;

    let mut total_h = pad_y * 2.0;
    if has_back {
        total_h += row_h + row_gap + SEP_HEIGHT + row_gap;
    }
    for (idx, entry) in visible.iter().enumerate() {
        total_h += entry_height(entry, row_h);
        if idx + 1 < visible.len() {
            total_h += row_gap;
        }
    }
    let height = total_h.max(pad_y * 2.0 + row_h).ceil() as u32;

    let mut commands = Vec::new();
    let mut hit_targets = Vec::new();
    primitives::draw_popover(
        &mut commands,
        tokens,
        Rect::new(0.0, 0.0, width as f32, height as f32),
    );

    let full_row_w = (width as f32 - pad_x * 2.0).max(0.0);
    let item_row_w = (full_row_w - scroll_extra).max(0.0);
    let mut y = pad_y;

    if let Some(title) = params.header_back {
        let back_rect = Rect::new(pad_x, y, full_row_w, row_h);
        let focused = params.nav.focused.as_deref() == Some(BACK_TARGET_ID);
        draw_back_row(&mut commands, tokens, back_rect, title, focused);
        hit_targets.push(HitTarget {
            rect: back_rect,
            id: BACK_TARGET_ID.to_string(),
        });
        y += row_h + row_gap;
        draw_menu_separator(&mut commands, tokens, pad_x, y, full_row_w);
        y += SEP_HEIGHT + row_gap;
    }

    let list_top = y;
    for (idx, entry) in visible.iter().enumerate() {
        let h = entry_height(entry, row_h);
        match entry {
            MenuEntry::Action {
                id,
                label,
                icon,
                shortcut,
                toggle,
                danger,
                enabled,
                has_submenu,
            } => {
                let row_rect = Rect::new(pad_x, y, item_row_w, h);
                let focused = params.nav.focused.as_deref() == Some(id.as_str());
                draw_action_row(
                    &mut commands,
                    tokens,
                    row_rect,
                    ActionRowView {
                        label,
                        icon: *icon,
                        shortcut: shortcut.as_deref(),
                        toggle: *toggle,
                        danger: *danger,
                        enabled: *enabled,
                        has_submenu: *has_submenu,
                        focused,
                        has_left_slot,
                    },
                );
                if *enabled {
                    hit_targets.push(HitTarget {
                        rect: row_rect,
                        id: id.clone(),
                    });
                }
            }
            MenuEntry::SectionLabel(text) => {
                let backing = tokens.color(ColorRole::Background(BackgroundRole::Popover));
                let ink = tokens.foreground_for(
                    ColorRole::Foreground(ForegroundRole::Muted),
                    backing,
                    TEXT_CONTRAST,
                );
                primitives::draw_text(
                    &mut commands,
                    tokens,
                    Rect::new(
                        pad_x + ROW_PAD_X,
                        y,
                        (item_row_w - ROW_PAD_X * 2.0).max(0.0),
                        h,
                    ),
                    text,
                    ink,
                    TypeRole::Caption,
                    TextAlign::Left,
                    1,
                );
            }
            MenuEntry::Separator => {
                draw_menu_separator(&mut commands, tokens, pad_x, y, item_row_w);
            }
        }
        y += h;
        if idx + 1 < visible.len() {
            y += row_gap;
        }
    }

    if scrollable {
        let list_h = (y - list_top).max(20.0);
        draw_scrollbar(
            &mut commands,
            tokens,
            Rect::new(
                width as f32 - pad_x - SCROLL_TRACK.0,
                list_top + 2.0,
                SCROLL_TRACK.0,
                (list_h - 4.0).max(16.0),
            ),
            normalized.len(),
            visible.len(),
            win_start,
        );
    }

    let (anchor, margin, exclusive_zone) = resolve_anchor(params.anchor, width, height);

    SurfaceSpec {
        id: params.id.to_string(),
        namespace: params.namespace.to_string(),
        output: params.output_name,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor,
        exclusive_zone,
        width,
        height,
        margin,
        corner_radius: menu_metrics.radius.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: true,
    }
}

struct ActionRowView<'a> {
    label: &'a str,
    icon: Option<IconKind>,
    shortcut: Option<&'a str>,
    toggle: MenuToggle,
    danger: bool,
    enabled: bool,
    has_submenu: bool,
    focused: bool,
    has_left_slot: bool,
}

fn draw_back_row(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    title: &str,
    focused: bool,
) {
    let state = ControlState {
        hovered: focused,
        ..ControlState::default()
    };
    primitives::draw_list_row(
        commands,
        tokens,
        Control::new(rect, BackgroundRole::Popover).with_state(state),
        Content::default(),
    );
    let backing = tokens.color(ColorRole::Background(BackgroundRole::Popover));
    let fill = if focused {
        tokens.tonal_background(BackgroundRole::Popover, state, AccentRole::Accent)
    } else {
        Color::TRANSPARENT
    };
    let bg = backing.blend_over(fill, 1.0);
    let ink = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        bg,
        TEXT_CONTRAST,
    );
    let icon_rect = Rect::new(
        rect.x + ROW_PAD_X,
        rect.y + (rect.h - LEFT_ICON_SLOT) * 0.5,
        LEFT_ICON_SLOT,
        LEFT_ICON_SLOT,
    );
    primitives::draw_icon(commands, icon_rect, IconKind::ChevronLeft, ink, false, None);
    let text_x = rect.x + ROW_PAD_X + LEFT_ICON_SLOT + LEFT_ICON_GAP;
    let text_w = (rect.x + rect.w - ROW_PAD_X - text_x).max(0.0);
    primitives::draw_text(
        commands,
        tokens,
        Rect::new(text_x, rect.y, text_w, rect.h),
        title,
        ink,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
}

fn draw_action_row(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    row: ActionRowView<'_>,
) {
    let backing = tokens.color(ColorRole::Background(BackgroundRole::Popover));
    let active = row.focused && row.enabled;
    let state = ControlState {
        hovered: active,
        disabled: !row.enabled,
        ..ControlState::default()
    };

    let row_bg = if row.danger {
        let fill = if active {
            tokens.color(ColorRole::Accent(AccentRole::Danger, AccentPart::Tint))
        } else {
            Color::TRANSPARENT
        };
        if active {
            let menu_metrics = tokens.components.metrics(ComponentId::ContextMenu);
            let list_metrics = tokens.components.metrics(ComponentId::ListRow);
            let radius = tokens
                .radius
                .concentric(menu_metrics.radius, menu_metrics.pad_x)
                .0
                .min(list_metrics.radius.0);
            primitives::fill_rect(commands, rect, radius, fill);
        }
        backing.blend_over(fill, 1.0)
    } else {
        primitives::draw_list_row(
            commands,
            tokens,
            Control::new(rect, BackgroundRole::Popover).with_state(state),
            Content::default(),
        );
        let fill = if active {
            tokens.tonal_background(BackgroundRole::Popover, state, AccentRole::Accent)
        } else {
            Color::TRANSPARENT
        };
        backing.blend_over(fill, 1.0)
    };

    let ink = if !row.enabled {
        tokens.color(ColorRole::Foreground(ForegroundRole::Disabled))
    } else if row.danger {
        tokens.foreground_for(
            ColorRole::Accent(AccentRole::Danger, AccentPart::Ink),
            row_bg,
            TEXT_CONTRAST,
        )
    } else {
        tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Primary),
            row_bg,
            TEXT_CONTRAST,
        )
    };
    let muted_ink = if !row.enabled {
        tokens.color(ColorRole::Foreground(ForegroundRole::Disabled))
    } else {
        tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Muted),
            row_bg,
            TEXT_CONTRAST,
        )
    };

    let mut text_x = rect.x + ROW_PAD_X;
    if row.has_left_slot {
        let slot = Rect::new(
            text_x,
            rect.y + (rect.h - LEFT_ICON_SLOT) * 0.5,
            LEFT_ICON_SLOT,
            LEFT_ICON_SLOT,
        );
        if let Some(icon) = row.icon {
            primitives::draw_icon(commands, slot, icon, ink, false, None);
        } else {
            draw_toggle_mark(commands, slot, row.toggle, ink, muted_ink);
        }
        text_x += LEFT_ICON_SLOT + LEFT_ICON_GAP;
    }

    let trailing_toggle = row.icon.is_some()
        && !row.has_submenu
        && row.shortcut.is_none()
        && matches!(
            row.toggle,
            MenuToggle::Check(true) | MenuToggle::Radio(true)
        );
    let right_w = right_column_width(row.shortcut, row.has_submenu, trailing_toggle);
    let right_edge = rect.x + rect.w - ROW_PAD_X;
    let text_right = if right_w > 0.0 {
        right_edge - right_w - RIGHT_SLOT_GAP
    } else {
        right_edge
    };
    let text_w = (text_right - text_x).max(0.0);

    primitives::draw_text(
        commands,
        tokens,
        Rect::new(text_x, rect.y, text_w, rect.h),
        row.label,
        ink,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );

    if row.has_submenu {
        let icon_rect = Rect::new(
            right_edge - LEFT_ICON_SLOT,
            rect.y + (rect.h - LEFT_ICON_SLOT) * 0.5,
            LEFT_ICON_SLOT,
            LEFT_ICON_SLOT,
        );
        primitives::draw_icon(
            commands,
            icon_rect,
            IconKind::ChevronRight,
            muted_ink,
            false,
            None,
        );
    } else if let Some(shortcut) = row.shortcut {
        primitives::draw_text(
            commands,
            tokens,
            Rect::new(right_edge - right_w, rect.y, right_w, rect.h),
            shortcut,
            muted_ink,
            TypeRole::Caption,
            TextAlign::Right,
            1,
        );
    } else if trailing_toggle {
        let mark_rect = Rect::new(
            right_edge - LEFT_ICON_SLOT,
            rect.y + (rect.h - LEFT_ICON_SLOT) * 0.5,
            LEFT_ICON_SLOT,
            LEFT_ICON_SLOT,
        );
        let mark_ink = if row.enabled {
            tokens.foreground_for(
                ColorRole::Accent(AccentRole::Accent, AccentPart::Ink),
                row_bg,
                TEXT_CONTRAST,
            )
        } else {
            ink
        };
        draw_toggle_mark(commands, mark_rect, row.toggle, mark_ink, muted_ink);
    }
}

fn draw_toggle_mark(
    commands: &mut Vec<PaintCmd>,
    slot: Rect,
    toggle: MenuToggle,
    active_ink: Color,
    muted_ink: Color,
) {
    match toggle {
        MenuToggle::None | MenuToggle::Check(false) => {}
        MenuToggle::Check(true) => {
            primitives::draw_icon(commands, slot, IconKind::Check, active_ink, false, None);
        }
        MenuToggle::Radio(checked) => {
            let outer = 12.0;
            let outer_rect = Rect::new(
                slot.x + (slot.w - outer) * 0.5,
                slot.y + (slot.h - outer) * 0.5,
                outer,
                outer,
            );
            primitives::draw_frame(
                commands,
                outer_rect,
                CornerRadii::uniform(outer * 0.5),
                Color::TRANSPARENT,
                if checked { active_ink } else { muted_ink },
                HAIRLINE.0,
                Color::TRANSPARENT,
            );
            if checked {
                let inner = 6.0;
                primitives::fill_rect(
                    commands,
                    Rect::new(
                        slot.x + (slot.w - inner) * 0.5,
                        slot.y + (slot.h - inner) * 0.5,
                        inner,
                        inner,
                    ),
                    inner * 0.5,
                    active_ink,
                );
            }
        }
    }
}

fn draw_menu_separator(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    pad_x: f32,
    y: f32,
    row_w: f32,
) {
    let border = tokens.color(ColorRole::Border(BorderRole::Decorative));
    primitives::draw_hairline(
        commands,
        Rect::new(
            pad_x + ROW_PAD_X,
            y + 4.0,
            (row_w - ROW_PAD_X * 2.0).max(0.0),
            1.0,
        ),
        false,
        border,
    );
}

fn draw_scrollbar(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    track: Rect,
    total: usize,
    visible: usize,
    offset: usize,
) {
    if total <= visible || visible == 0 {
        return;
    }
    let track_color = tokens
        .color(ColorRole::Background(BackgroundRole::Track))
        .with_opacity(0.6);
    let thumb_color = tokens
        .color(ColorRole::Foreground(ForegroundRole::Muted))
        .with_opacity(0.65);
    let r = track.w * 0.5;
    primitives::fill_rect(commands, track, r, track_color);
    let thumb_h = ((visible as f32 / total as f32) * track.h)
        .max(20.0)
        .min(track.h);
    let max_off = (total - visible) as f32;
    let frac = (offset as f32 / max_off).clamp(0.0, 1.0);
    let thumb_y = track.y + frac * (track.h - thumb_h);
    primitives::fill_rect(
        commands,
        Rect::new(track.x, thumb_y, track.w, thumb_h),
        r,
        thumb_color,
    );
}

fn entry_height(entry: &MenuEntry, row_h: f32) -> f32 {
    match entry {
        MenuEntry::Action { .. } => row_h,
        MenuEntry::SectionLabel(_) => SECTION_HEIGHT,
        MenuEntry::Separator => SEP_HEIGHT,
    }
}

fn right_column_width(shortcut: Option<&str>, has_submenu: bool, trailing_toggle: bool) -> f32 {
    if has_submenu {
        LEFT_ICON_SLOT
    } else if let Some(sc) = shortcut {
        (estimate_text_width(sc, 6.8) + 4.0).clamp(24.0, 96.0)
    } else if trailing_toggle {
        LEFT_ICON_SLOT
    } else {
        0.0
    }
}

fn estimate_text_width(text: &str, px_per_char: f32) -> f32 {
    text.chars().count() as f32 * px_per_char + 4.0
}

fn resolve_anchor(anchor: MenuAnchor, width: u32, height: u32) -> (Anchor, EdgeInsets, i32) {
    match anchor {
        MenuAnchor::Bar { bar, align } => {
            let vertical = bar.is_some_and(|edge| edge.position.is_vertical());
            let surface_span = if vertical {
                height as i32
            } else {
                width as i32
            };
            let bar_align = match align {
                MenuBarAlign::Start => BarPopoverAlign::Start,
                MenuBarAlign::End => BarPopoverAlign::End,
                MenuBarAlign::Pointer { pos, output_span } => BarPopoverAlign::Offset {
                    pos,
                    surface_span,
                    output_span,
                },
            };
            let (a, m) = bar_anchored_placement(bar, bar_align, POPOVER_GAP, EDGE_MARGIN);
            (a, m, 0)
        }
        MenuAnchor::Dock {
            position,
            depth,
            margin_edge,
            icon_center,
            output_span,
        } => {
            let perp = depth.max(0) + margin_edge.max(0) + DOCK_GAP;
            let menu_span = if position.is_vertical() {
                height as i32
            } else {
                width as i32
            };
            let axis_offset = icon_center.filter(|_| output_span > 0).map(|center| {
                let max_off = (output_span - menu_span - EDGE_MARGIN).max(EDGE_MARGIN);
                (center - menu_span / 2).clamp(EDGE_MARGIN, max_off)
            });
            let (a, m) = match (position, axis_offset) {
                (BarPosition::Bottom, Some(left)) => (
                    Anchor::BOTTOM | Anchor::LEFT,
                    EdgeInsets {
                        bottom: perp,
                        left,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Bottom, None) => (
                    Anchor::BOTTOM,
                    EdgeInsets {
                        bottom: perp,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Top, Some(left)) => (
                    Anchor::TOP | Anchor::LEFT,
                    EdgeInsets {
                        top: perp,
                        left,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Top, None) => (
                    Anchor::TOP,
                    EdgeInsets {
                        top: perp,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Left, Some(top)) => (
                    Anchor::LEFT | Anchor::TOP,
                    EdgeInsets {
                        left: perp,
                        top,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Left, None) => (
                    Anchor::LEFT,
                    EdgeInsets {
                        left: perp,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Right, Some(top)) => (
                    Anchor::RIGHT | Anchor::TOP,
                    EdgeInsets {
                        right: perp,
                        top,
                        ..EdgeInsets::default()
                    },
                ),
                (BarPosition::Right, None) => (
                    Anchor::RIGHT,
                    EdgeInsets {
                        right: perp,
                        ..EdgeInsets::default()
                    },
                ),
            };
            (a, m, -1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::KeyModifiers;

    fn action(id: &str, label: &str, enabled: bool, has_submenu: bool) -> MenuEntry {
        MenuEntry::Action {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            toggle: MenuToggle::None,
            danger: false,
            enabled,
            has_submenu,
        }
    }

    fn key(keysym: u32) -> KeyEvent {
        KeyEvent {
            keysym,
            utf8: None,
            modifiers: KeyModifiers::default(),
            pressed: true,
        }
    }

    #[test]
    fn normalize_entries_trims_and_collapses_separators() {
        let raw = vec![
            MenuEntry::Separator,
            MenuEntry::SectionLabel("   ".into()),
            action("a", "Open", true, false),
            MenuEntry::Separator,
            MenuEntry::Separator,
            MenuEntry::SectionLabel("Danger".into()),
            action("b", "Quit", true, false),
            MenuEntry::Separator,
        ];
        let norm = normalize_entries(&raw);
        assert_eq!(norm.len(), 4);
        assert!(matches!(&norm[0], MenuEntry::Action { id, .. } if id == "a"));
        assert!(matches!(&norm[1], MenuEntry::Separator));
        assert!(matches!(&norm[2], MenuEntry::SectionLabel(s) if s == "Danger"));
        assert!(matches!(&norm[3], MenuEntry::Action { id, .. } if id == "b"));
    }

    #[test]
    fn keyboard_nav_skips_disabled_and_separators_and_wraps() {
        let entries = vec![
            MenuEntry::SectionLabel("Group".into()),
            action("a", "First", true, false),
            MenuEntry::Separator,
            action("disabled", "Disabled", false, false),
            action("sub", "More", true, true),
            action("c", "Quit", true, false),
        ];
        let mut nav = MenuNavState::default();

        assert_eq!(
            nav.handle_key(&key(KEY_DOWN), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("a"));

        assert_eq!(
            nav.handle_key(&key(KEY_DOWN), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("sub"));
        assert_eq!(
            nav.handle_key(&key(KEY_RIGHT), &entries, false, 14),
            MenuOutcome::OpenSubmenu("sub".into())
        );

        assert_eq!(
            nav.handle_key(&key(KEY_DOWN), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("c"));
        assert_eq!(
            nav.handle_key(&key(KEY_RETURN), &entries, false, 14),
            MenuOutcome::Activate("c".into())
        );

        assert_eq!(
            nav.handle_key(&key(KEY_DOWN), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("a"));

        assert_eq!(
            nav.handle_key(&key(KEY_UP), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("c"));

        assert_eq!(
            nav.handle_key(&key(KEY_HOME), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("a"));

        assert_eq!(
            nav.handle_key(&key(KEY_END), &entries, false, 14),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("c"));

        assert_eq!(
            nav.handle_key(&key(KEY_LEFT), &entries, true, 14),
            MenuOutcome::Back
        );
        assert_eq!(
            nav.handle_key(&key(KEY_BACKSPACE), &entries, true, 14),
            MenuOutcome::Back
        );
        assert_eq!(
            nav.handle_key(&key(KEY_ESCAPE), &entries, true, 14),
            MenuOutcome::Close
        );
    }

    #[test]
    fn long_menus_scroll_beyond_fourteen_items_without_truncating() {
        let entries: Vec<MenuEntry> = (0..22)
            .map(|idx| action(&format!("item:{idx}"), &format!("Entry {idx}"), true, false))
            .collect();
        let state = AppState::new(kaze_core::Config::default());
        let mut nav = MenuNavState::default();
        let cap = visible_row_cap(state.design.as_ref(), 1080, false);
        assert_eq!(cap, MAX_VISIBLE_ROWS);

        let top = build_menu_surface(
            &state,
            MenuBuildParams {
                id: "test:menu",
                namespace: "kaze-test-menu",
                output_name: None,
                output_height: 1080,
                entries: &entries,
                header_back: None,
                nav: &nav,
                anchor: MenuAnchor::Bar {
                    bar: None,
                    align: MenuBarAlign::End,
                },
            },
        );
        assert_eq!(top.hit_targets.len(), MAX_VISIBLE_ROWS);
        assert_eq!(top.hit_targets[0].id, "item:0");
        assert!(top.track_pointer_motion);
        assert_eq!(top.keyboard_interactivity, KeyboardMode::Exclusive);

        assert!(nav.scroll_by(1.0, &entries, cap));
        assert_eq!(nav.scroll, 1);

        assert_eq!(
            nav.handle_key(&key(KEY_END), &entries, false, cap),
            MenuOutcome::Redraw
        );
        assert_eq!(nav.focused.as_deref(), Some("item:21"));
        assert_eq!(nav.scroll, 22 - MAX_VISIBLE_ROWS);

        let bottom = build_menu_surface(
            &state,
            MenuBuildParams {
                id: "test:menu",
                namespace: "kaze-test-menu",
                output_name: None,
                output_height: 1080,
                entries: &entries,
                header_back: None,
                nav: &nav,
                anchor: MenuAnchor::Bar {
                    bar: None,
                    align: MenuBarAlign::End,
                },
            },
        );
        assert_eq!(
            bottom.hit_targets.last().map(|t| t.id.as_str()),
            Some("item:21")
        );
    }

    #[test]
    fn bar_and_dock_anchors_stay_clamped_inside_output() {
        let entries = vec![action("a", "Short", true, false)];
        let state = AppState::new(kaze_core::Config::default());
        let nav = MenuNavState::default();

        let bar_spec = build_menu_surface(
            &state,
            MenuBuildParams {
                id: "bar:menu",
                namespace: "kaze-bar-menu",
                output_name: None,
                output_height: 1080,
                entries: &entries,
                header_back: None,
                nav: &nav,
                anchor: MenuAnchor::Bar {
                    bar: Some(BarEdgeInfo {
                        position: BarPosition::Top,
                        exclusive: true,
                        thickness: 36,
                        margin_edge: 0,
                    }),
                    align: MenuBarAlign::Pointer {
                        pos: 1900,
                        output_span: 1920,
                    },
                },
            },
        );
        assert_eq!(bar_spec.exclusive_zone, 0);
        assert_eq!(bar_spec.margin.top, POPOVER_GAP);
        assert!(bar_spec.margin.left + bar_spec.width as i32 <= 1920 - EDGE_MARGIN);

        let dock_spec = build_menu_surface(
            &state,
            MenuBuildParams {
                id: "dock:menu",
                namespace: "kaze-dock-menu",
                output_name: None,
                output_height: 1080,
                entries: &entries,
                header_back: None,
                nav: &nav,
                anchor: MenuAnchor::Dock {
                    position: BarPosition::Bottom,
                    depth: 64,
                    margin_edge: 8,
                    icon_center: Some(1910),
                    output_span: 1920,
                },
            },
        );
        assert_eq!(dock_spec.exclusive_zone, -1);
        assert_eq!(dock_spec.margin.bottom, 64 + 8 + DOCK_GAP);
        assert!(dock_spec.margin.left + dock_spec.width as i32 <= 1920 - EDGE_MARGIN);
    }
}
