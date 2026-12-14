use kaze_render::core::styles::{
    ColorF, FillStyle, ImageFitMode, ImageStyle, Mat3, Radii, RectStyle,
};
use kaze_render::core::{Rect as RenderRect, Texture};
use kaze_render::scene::graph::{GlyphPayload, TextAlign, TextBaselineMode, TextPayload, TextWrap};
use kaze_render::{has_icon_glyph, load_icon_texture_async, PaintOp, PaintScene, Scene};
use kaze_ui::kit_layout::{ColorRole, Palette};
use kaze_ui::widget::Widget;
use kaze_ui::{DrawList, Point, Rect, ThemeStyle, UiRoot, WidgetKind};

pub use crate::tooltip::{
    AnchorRect, PopupPositioning, XDG_ANCHOR_BOTTOM, XDG_ANCHOR_LEFT, XDG_ANCHOR_RIGHT,
    XDG_ANCHOR_TOP, XDG_CONSTRAINT_ALL, XDG_GRAVITY_BOTTOM, XDG_GRAVITY_LEFT, XDG_GRAVITY_RIGHT,
    XDG_GRAVITY_TOP,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuToggleKind {
    #[default]
    None,
    Checkmark,
    Radio,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuToggleState {
    #[default]
    Off,
    On,
    Indeterminate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuItem {
    Entry {
        id: i32,
        label: String,
        enabled: bool,
        checked: Option<bool>,
        children: Vec<TrayMenuItem>,
    },
    ToggleEntry {
        id: i32,
        label: String,
        enabled: bool,
        toggle_kind: MenuToggleKind,
        toggle_state: MenuToggleState,
        icon: Option<String>,
        icon_data: Vec<u8>,
        children: Vec<TrayMenuItem>,
    },
    Separator,
}

impl TrayMenuItem {
    pub fn toggle_entry(
        id: i32,
        label: impl Into<String>,
        enabled: bool,
        toggle_kind: MenuToggleKind,
        toggle_state: MenuToggleState,
        icon: Option<String>,
        children: Vec<TrayMenuItem>,
    ) -> Self {
        Self::ToggleEntry {
            id,
            label: label.into(),
            enabled,
            toggle_kind,
            toggle_state,
            icon,
            icon_data: Vec::new(),
            children,
        }
    }

    pub fn with_icon_data(self, icon_data: Vec<u8>) -> Self {
        match self {
            Self::Entry {
                id,
                label,
                enabled,
                checked,
                children,
            } => {
                let (toggle_kind, toggle_state) = match checked {
                    Some(true) => (MenuToggleKind::Checkmark, MenuToggleState::On),
                    Some(false) => (MenuToggleKind::Checkmark, MenuToggleState::Off),
                    None => (MenuToggleKind::None, MenuToggleState::Off),
                };
                Self::ToggleEntry {
                    id,
                    label,
                    enabled,
                    toggle_kind,
                    toggle_state,
                    icon: None,
                    icon_data,
                    children,
                }
            }
            Self::ToggleEntry {
                id,
                label,
                enabled,
                toggle_kind,
                toggle_state,
                icon,
                icon_data: _,
                children,
            } => Self::ToggleEntry {
                id,
                label,
                enabled,
                toggle_kind,
                toggle_state,
                icon,
                icon_data,
                children,
            },
            Self::Separator => Self::Separator,
        }
    }

    pub fn entry_children(&self) -> Option<&[TrayMenuItem]> {
        match self {
            Self::Entry { children, .. } | Self::ToggleEntry { children, .. } => Some(children),
            Self::Separator => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuView {
    pub items: Vec<TrayMenuItem>,
}

#[derive(Clone, Debug)]
struct RenderRow {
    rect: Rect,
    label: String,
    enabled: bool,
    toggle_kind: MenuToggleKind,
    toggle_state: MenuToggleState,
    icon: Option<String>,
    icon_data: Vec<u8>,
    has_children: bool,
    separator: bool,
    depth: usize,
}

pub struct TrayMenu {
    pub root: UiRoot,
    pub size: (u32, u32),
    pub entries: Vec<(Rect, i32, bool)>,
    entry_has_children: Vec<bool>,
    rows: Vec<RenderRow>,
    hovered: Option<usize>,
    hover_pill: Option<(f32, f32, f32)>,
    scroll_offset: f32,
    content_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuClickOutcome {
    Activated(i32),
    OpenedSubmenu(usize),
    IgnoredDisabled,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuNavResult {
    Ignored,
    Redraw,
    Activated(i32),
    Closed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayMenuNavigator {
    pub submenu_path: Vec<usize>,
    pub root_hovered: Option<usize>,
    pub submenu_hovered: Vec<Option<usize>>,
    pub root_scroll: f32,
    pub submenu_scroll: Vec<f32>,
}

impl TrayMenuNavigator {
    pub fn reset(&mut self) {
        self.submenu_path.clear();
        self.root_hovered = None;
        self.submenu_hovered.clear();
        self.root_scroll = 0.0;
        self.submenu_scroll.clear();
    }

    pub fn hovered_at(&self, depth: usize) -> Option<usize> {
        if depth == 0 {
            self.root_hovered
        } else {
            self.submenu_hovered.get(depth - 1).copied().flatten()
        }
    }

    pub fn scroll_at(&self, depth: usize) -> f32 {
        if depth == 0 {
            self.root_scroll
        } else {
            self.submenu_scroll.get(depth - 1).copied().unwrap_or(0.0)
        }
    }

    fn set_hovered(&mut self, depth: usize, hovered: Option<usize>) {
        if depth == 0 {
            self.root_hovered = hovered;
        } else {
            if self.submenu_hovered.len() < depth {
                self.submenu_hovered.resize(depth, None);
            }
            self.submenu_hovered[depth - 1] = hovered;
        }
    }

    fn set_scroll(&mut self, depth: usize, scroll: f32) {
        if depth == 0 {
            self.root_scroll = scroll;
        } else {
            if self.submenu_scroll.len() < depth {
                self.submenu_scroll.resize(depth, 0.0);
            }
            self.submenu_scroll[depth - 1] = scroll;
        }
    }

    fn open_child(&mut self, depth: usize, idx: usize) -> bool {
        let changed = self.submenu_path.get(depth).copied() != Some(idx)
            || self.submenu_path.len() != depth + 1;
        if changed {
            self.submenu_path.truncate(depth);
            self.submenu_path.push(idx);
            self.submenu_hovered.truncate(depth);
            self.submenu_hovered.push(None);
            self.submenu_scroll.truncate(depth);
            self.submenu_scroll.push(0.0);
        }
        changed
    }

    pub fn items_at<'a>(
        &self,
        root: &'a [TrayMenuItem],
        depth: usize,
    ) -> Option<&'a [TrayMenuItem]> {
        let mut items = root;
        for &idx in self.submenu_path.iter().take(depth) {
            items = TrayMenu::children_at(items, idx)?;
        }
        Some(items)
    }

    pub fn handle_move(
        &mut self,
        root: &[TrayMenuItem],
        depth: usize,
        width: u32,
        style: &ThemeStyle,
        x: f32,
        y: f32,
    ) -> bool {
        let Some(items) = self.items_at(root, depth) else {
            return false;
        };
        let hovered = self.hovered_at(depth);
        let scroll = self.scroll_at(depth);
        let menu = TrayMenu::level_with_interaction(items, width, style, hovered, scroll);
        let next = menu.hovered_index(x, y);
        let mut changed = next != hovered;
        if changed {
            self.set_hovered(depth, next);
        }
        if let Some(idx) = next {
            if menu.entry_has_children(idx) {
                changed |= self.open_child(depth, idx);
            } else if self.submenu_path.len() > depth {
                self.submenu_path.truncate(depth);
                self.submenu_hovered.truncate(depth);
                self.submenu_scroll.truncate(depth);
                changed = true;
            }
        }
        changed
    }

    pub fn handle_scroll(
        &mut self,
        root: &[TrayMenuItem],
        depth: usize,
        width: u32,
        style: &ThemeStyle,
        delta: f32,
    ) -> bool {
        if delta == 0.0 {
            return false;
        }
        let Some(items) = self.items_at(root, depth) else {
            return false;
        };
        let hovered = self.hovered_at(depth);
        let scroll = self.scroll_at(depth);
        let menu = TrayMenu::level_with_interaction(items, width, style, hovered, scroll);
        let next = (scroll + delta).clamp(0.0, menu.max_scroll());
        if (next - scroll).abs() > 0.05 {
            self.set_scroll(depth, next);
            true
        } else {
            false
        }
    }

    pub fn handle_click(
        &mut self,
        root: &[TrayMenuItem],
        depth: usize,
        width: u32,
        style: &ThemeStyle,
        x: f32,
        y: f32,
    ) -> TrayMenuClickOutcome {
        let Some(items) = self.items_at(root, depth) else {
            return TrayMenuClickOutcome::Outside;
        };
        let hovered = self.hovered_at(depth);
        let scroll = self.scroll_at(depth);
        let menu = TrayMenu::level_with_interaction(items, width, style, hovered, scroll);
        let Some((idx, menu_id, enabled)) = menu.hit_entry(x, y) else {
            return TrayMenuClickOutcome::Outside;
        };
        if !enabled {
            return TrayMenuClickOutcome::IgnoredDisabled;
        }
        if menu.entry_has_children(idx) {
            self.open_child(depth, idx);
            return TrayMenuClickOutcome::OpenedSubmenu(idx);
        }
        TrayMenuClickOutcome::Activated(menu_id)
    }

    pub fn handle_key(
        &mut self,
        root: &[TrayMenuItem],
        depth: usize,
        width: u32,
        style: &ThemeStyle,
        key: TrayMenuKey,
    ) -> TrayMenuNavResult {
        let Some(items) = self.items_at(root, depth) else {
            return TrayMenuNavResult::Ignored;
        };
        let hovered = self.hovered_at(depth);
        let scroll = self.scroll_at(depth);
        let menu = TrayMenu::level_with_interaction(items, width, style, hovered, scroll);
        match key {
            TrayMenuKey::Escape => {
                if !self.submenu_path.is_empty() && depth > 0 {
                    self.submenu_path.pop();
                    self.submenu_hovered.truncate(self.submenu_path.len());
                    self.submenu_scroll.truncate(self.submenu_path.len());
                    TrayMenuNavResult::Redraw
                } else {
                    self.reset();
                    TrayMenuNavResult::Closed
                }
            }
            TrayMenuKey::Left => {
                if !self.submenu_path.is_empty() {
                    self.submenu_path.pop();
                    self.submenu_hovered.truncate(self.submenu_path.len());
                    self.submenu_scroll.truncate(self.submenu_path.len());
                    TrayMenuNavResult::Redraw
                } else {
                    self.reset();
                    TrayMenuNavResult::Closed
                }
            }
            TrayMenuKey::Right => {
                if let Some(idx) = hovered.filter(|&i| menu.entry_has_children(i)) {
                    self.open_child(depth, idx);
                    if let Some(slot) = self.submenu_hovered.get_mut(depth) {
                        *slot = Some(0);
                    }
                    TrayMenuNavResult::Redraw
                } else {
                    TrayMenuNavResult::Ignored
                }
            }
            TrayMenuKey::Down | TrayMenuKey::Up => {
                let enabled = menu.enabled_entries();
                if enabled.is_empty() {
                    return TrayMenuNavResult::Ignored;
                }
                let cur = hovered.and_then(|h| enabled.iter().position(|(idx, _)| *idx == h));
                let next_pos = if key == TrayMenuKey::Down {
                    cur.map_or(0, |p| (p + 1) % enabled.len())
                } else {
                    cur.map_or(enabled.len() - 1, |p| {
                        (p + enabled.len() - 1) % enabled.len()
                    })
                };
                let next_idx = enabled[next_pos].0;
                self.set_hovered(depth, Some(next_idx));
                self.set_scroll(depth, menu.scroll_to_entry(next_idx));
                TrayMenuNavResult::Redraw
            }
            TrayMenuKey::Enter => {
                let enabled = menu.enabled_entries();
                let chosen = hovered
                    .and_then(|h| enabled.iter().find(|(idx, _)| *idx == h).copied())
                    .or_else(|| enabled.first().copied());
                if let Some((idx, menu_id)) = chosen {
                    if menu.entry_has_children(idx) {
                        self.open_child(depth, idx);
                        if let Some(slot) = self.submenu_hovered.get_mut(depth) {
                            *slot = Some(0);
                        }
                        TrayMenuNavResult::Redraw
                    } else {
                        TrayMenuNavResult::Activated(menu_id)
                    }
                } else {
                    TrayMenuNavResult::Ignored
                }
            }
        }
    }
}

impl TrayMenu {
    pub fn new(view: &TrayMenuView, width: u32, style: &ThemeStyle) -> Self {
        Self::with_interaction(view, width, style, None, 0.0)
    }

    pub fn with_interaction(
        view: &TrayMenuView,
        width: u32,
        style: &ThemeStyle,
        hovered: Option<usize>,
        scroll_offset: f32,
    ) -> Self {
        Self::build(&view.items, width, style, hovered, scroll_offset, true)
    }

    pub fn level_with_interaction(
        items: &[TrayMenuItem],
        width: u32,
        style: &ThemeStyle,
        hovered: Option<usize>,
        scroll_offset: f32,
    ) -> Self {
        Self::build(items, width, style, hovered, scroll_offset, false)
    }

    pub fn root_popup_positioning(
        bar_edge: &str,
        anchor_rect: AnchorRect,
        menu_size: (u32, u32),
        gap: i32,
    ) -> PopupPositioning {
        let gap = gap.max(2);
        let (anchor, gravity, offset) = match bar_edge {
            "bottom" => (XDG_ANCHOR_TOP, XDG_GRAVITY_TOP, (0, -gap)),
            "left" => (XDG_ANCHOR_RIGHT, XDG_GRAVITY_RIGHT, (gap, 0)),
            "right" => (XDG_ANCHOR_LEFT, XDG_GRAVITY_LEFT, (-gap, 0)),
            _ => (XDG_ANCHOR_BOTTOM, XDG_GRAVITY_BOTTOM, (0, gap)),
        };
        PopupPositioning {
            anchor_rect,
            size: (menu_size.0.max(1), menu_size.1.max(1)),
            anchor,
            gravity,
            constraint_adjustment: XDG_CONSTRAINT_ALL,
            offset,
        }
    }

    pub fn submenu_popup_positioning(
        parent_size: (u32, u32),
        row_y: i32,
        submenu_size: (u32, u32),
    ) -> PopupPositioning {
        PopupPositioning {
            anchor_rect: AnchorRect::new(0, row_y.max(0), parent_size.0 as i32, 30),
            size: (submenu_size.0.max(1), submenu_size.1.max(1)),
            anchor: XDG_ANCHOR_RIGHT,
            gravity: XDG_GRAVITY_RIGHT,
            constraint_adjustment: XDG_CONSTRAINT_ALL,
            offset: (2, 0),
        }
    }

    pub fn submenu_layer_rect(
        parent_rect: (i32, i32, u32, u32),
        row_y: i32,
        submenu_size: (u32, u32),
        monitor_size: (u32, u32),
    ) -> (i32, i32, u32, u32) {
        let sub_w = submenu_size.0.max(1) as i32;
        let sub_h = submenu_size.1.max(1) as i32;
        let mw = monitor_size.0.max(16) as i32;
        let mh = monitor_size.1.max(16) as i32;
        let right_x = parent_rect.0 + parent_rect.2 as i32 + 2;
        let left = if right_x + sub_w <= mw - 8 {
            right_x
        } else {
            (parent_rect.0 - sub_w - 2).max(8)
        };
        let top = (parent_rect.1 + row_y).clamp(8, (mh - sub_h - 8).max(8));
        (left, top, submenu_size.0.max(1), submenu_size.1.max(1))
    }

    fn build(
        items: &[TrayMenuItem],
        width: u32,
        style: &ThemeStyle,
        hovered: Option<usize>,
        scroll_offset: f32,
        flatten_children: bool,
    ) -> Self {
        let mut root = UiRoot::new();
        let mut entries = Vec::new();
        let mut entry_has_children = Vec::new();
        let mut rows = Vec::new();
        let mut y = 6.0;
        #[allow(clippy::too_many_arguments)]
        fn insert(
            items: &[TrayMenuItem],
            root: &mut UiRoot,
            entries: &mut Vec<(Rect, i32, bool)>,
            entry_has_children: &mut Vec<bool>,
            rows: &mut Vec<RenderRow>,
            y: &mut f32,
            width: f32,
            depth: usize,
            flatten_children: bool,
        ) {
            for item in items {
                match item {
                    TrayMenuItem::Separator => {
                        let rect = Rect {
                            x: 8.0,
                            y: *y + 3.0,
                            width: (width - 16.0).max(1.0),
                            height: 1.0,
                        };
                        let id = root.insert(Widget::new(WidgetKind::Separator));
                        root.set_rect(id, rect);
                        rows.push(RenderRow {
                            rect,
                            label: String::new(),
                            enabled: false,
                            toggle_kind: MenuToggleKind::None,
                            toggle_state: MenuToggleState::Off,
                            icon: None,
                            icon_data: Vec::new(),
                            has_children: false,
                            separator: true,
                            depth,
                        });
                        *y += 7.0;
                    }
                    TrayMenuItem::Entry {
                        id: menu_id,
                        label,
                        enabled,
                        checked,
                        children,
                    } => {
                        let (toggle_kind, toggle_state) = match checked {
                            Some(true) => (MenuToggleKind::Checkmark, MenuToggleState::On),
                            Some(false) => (MenuToggleKind::Checkmark, MenuToggleState::Off),
                            None => (MenuToggleKind::None, MenuToggleState::Off),
                        };
                        let rect = Rect {
                            x: 6.0,
                            y: *y,
                            width: (width - 12.0).max(1.0),
                            height: 30.0,
                        };
                        let widget_id = root.insert(Widget::new(if *enabled {
                            WidgetKind::Button(label.clone())
                        } else {
                            WidgetKind::Label(label.clone())
                        }));
                        root.set_rect(widget_id, rect);
                        entries.push((rect, *menu_id, *enabled));
                        entry_has_children.push(!children.is_empty());
                        rows.push(RenderRow {
                            rect,
                            label: label.clone(),
                            enabled: *enabled,
                            toggle_kind,
                            toggle_state,
                            icon: None,
                            icon_data: Vec::new(),
                            has_children: !children.is_empty(),
                            separator: false,
                            depth,
                        });
                        *y += 30.0;
                        if flatten_children {
                            insert(
                                children,
                                root,
                                entries,
                                entry_has_children,
                                rows,
                                y,
                                width,
                                depth + 1,
                                true,
                            );
                        }
                    }
                    TrayMenuItem::ToggleEntry {
                        id: menu_id,
                        label,
                        enabled,
                        toggle_kind,
                        toggle_state,
                        icon,
                        icon_data,
                        children,
                    } => {
                        let rect = Rect {
                            x: 6.0,
                            y: *y,
                            width: (width - 12.0).max(1.0),
                            height: 30.0,
                        };
                        let widget_id = root.insert(Widget::new(if *enabled {
                            WidgetKind::Button(label.clone())
                        } else {
                            WidgetKind::Label(label.clone())
                        }));
                        root.set_rect(widget_id, rect);
                        entries.push((rect, *menu_id, *enabled));
                        entry_has_children.push(!children.is_empty());
                        rows.push(RenderRow {
                            rect,
                            label: label.clone(),
                            enabled: *enabled,
                            toggle_kind: *toggle_kind,
                            toggle_state: *toggle_state,
                            icon: icon.clone(),
                            icon_data: icon_data.clone(),
                            has_children: !children.is_empty(),
                            separator: false,
                            depth,
                        });
                        *y += 30.0;
                        if flatten_children {
                            insert(
                                children,
                                root,
                                entries,
                                entry_has_children,
                                rows,
                                y,
                                width,
                                depth + 1,
                                true,
                            );
                        }
                    }
                }
            }
        }
        let _ = style;
        insert(
            items,
            &mut root,
            &mut entries,
            &mut entry_has_children,
            &mut rows,
            &mut y,
            width as f32,
            0,
            flatten_children,
        );
        let content_height = (y + 6.0).ceil().max(1.0);
        let max_height = 460.0_f32;
        let visible_height = content_height.min(max_height);
        let max_scroll = (content_height - visible_height).max(0.0);
        let clamped_scroll = scroll_offset.clamp(0.0, max_scroll);
        Self {
            root,
            size: (width.max(1), visible_height as u32),
            entries,
            entry_has_children,
            rows,
            hovered,
            hover_pill: None,
            scroll_offset: clamped_scroll,
            content_height,
        }
    }

    pub fn with_hover_motion(mut self, pill: Option<(f32, f32, f32)>) -> Self {
        self.hover_pill = pill;
        self
    }

    pub fn entry_has_children(&self, entry_idx: usize) -> bool {
        self.entry_has_children
            .get(entry_idx)
            .copied()
            .unwrap_or(false)
    }

    pub fn entry_visual_y(&self, entry_idx: usize) -> Option<f32> {
        self.entries
            .get(entry_idx)
            .map(|(rect, _, _)| (rect.y - self.scroll_offset).max(0.0))
    }

    pub fn entry_visual_band(&self, entry_idx: usize) -> Option<(f32, f32)> {
        self.entries
            .get(entry_idx)
            .map(|(rect, _, _)| (rect.y - self.scroll_offset, rect.height))
    }

    pub fn children_at(items: &[TrayMenuItem], entry_idx: usize) -> Option<&[TrayMenuItem]> {
        let mut idx = 0_usize;
        for item in items {
            if let Some(children) = item.entry_children() {
                if idx == entry_idx {
                    return (!children.is_empty()).then_some(children);
                }
                idx += 1;
            }
        }
        None
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height - self.size.1 as f32).max(0.0)
    }

    pub fn scroll_to_entry(&self, entry_idx: usize) -> f32 {
        let Some((rect, _, _)) = self.entries.get(entry_idx) else {
            return self.scroll_offset;
        };
        let pad = 6.0;
        let visible_h = self.size.1 as f32;
        let top = (rect.y - pad).max(0.0);
        let bottom = rect.y + rect.height + pad;
        let mut next = self.scroll_offset;
        if top < next {
            next = top;
        } else if bottom > next + visible_h {
            next = bottom - visible_h;
        }
        next.clamp(0.0, self.max_scroll())
    }

    fn content_clip(&self) -> (RenderRect, f32) {
        let (w, h) = self.size;
        (
            RenderRect::new(
                2.0,
                2.0,
                (w as f32 - 4.0).max(1.0),
                (h as f32 - 4.0).max(1.0),
            ),
            10.0,
        )
    }

    pub fn hit_entry(&self, x: f32, y: f32) -> Option<(usize, i32, bool)> {
        let (clip, radius) = self.content_clip();
        if !(clip.x..clip.right()).contains(&x)
            || !(clip.y..clip.bottom()).contains(&y)
            || kaze_render::backend::analytic::rounded_box_sdf(
                x - clip.x,
                y - clip.y,
                clip,
                Radii::uniform(radius),
                Default::default(),
                Default::default(),
            ) > 0.0
        {
            return None;
        }
        let pt = Point {
            x,
            y: y + self.scroll_offset,
        };
        self.entries
            .iter()
            .enumerate()
            .find_map(|(idx, (rect, id, enabled))| {
                rect.contains(pt).then_some((idx, *id, *enabled))
            })
    }

    pub fn hit_menu_id(&self, x: f32, y: f32) -> Option<i32> {
        self.hit_entry(x, y)
            .and_then(|(_, id, enabled)| enabled.then_some(id))
    }

    pub fn hovered_index(&self, x: f32, y: f32) -> Option<usize> {
        self.hit_entry(x, y)
            .and_then(|(idx, _, enabled)| enabled.then_some(idx))
    }

    pub fn enabled_entries(&self) -> Vec<(usize, i32)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(idx, (_, id, enabled))| enabled.then_some((idx, *id)))
            .collect()
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> Scene {
        let (w, h) = self.size;
        let palette = Palette::from_theme_style(style);
        let bg = palette.color(ColorRole::SurfaceContainer);
        let border = palette.color(ColorRole::OutlineVariant);
        let hover_bg = palette.color(ColorRole::Hover);
        let hover_fg = palette.color(ColorRole::OnHover);
        let fg = palette.color(ColorRole::OnSurface);
        let muted = palette.color(ColorRole::OnSurfaceVariant);
        let primary = palette.color(ColorRole::Primary);

        let mut paint = PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops: Vec::new(),
        };
        paint.ops.push(PaintOp::Rect {
            rect: RenderRect::new(
                0.5,
                0.5,
                (w as f32 - 1.0).max(1.0),
                (h as f32 - 1.0).max(1.0),
            ),
            style: RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(bg.r, bg.g, bg.b, 0.96)),
                border_color: ColorF::rgba(border.r, border.g, border.b, border.a),
                border_width: 1.0,
                radii: Radii::uniform(12.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        let (rect, radius) = self.content_clip();
        paint.ops.push(PaintOp::PushClip { rect, radius });
        if let Some((pill_y, pill_h, alpha)) = self.hover_pill {
            let alpha = alpha.clamp(0.0, 1.0);
            if alpha > 0.005 && pill_h > 1.0 {
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(6.0, pill_y, (w as f32 - 12.0).max(1.0), pill_h),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(
                            hover_bg.r,
                            hover_bg.g,
                            hover_bg.b,
                            hover_bg.a * alpha,
                        )),
                        border_color: ColorF::rgba(primary.r, primary.g, primary.b, 0.22 * alpha),
                        border_width: 1.0,
                        radii: Radii::uniform(8.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
        }
        let mut entry_idx = 0_usize;
        for row in &self.rows {
            let y = row.rect.y - self.scroll_offset;
            if y + row.rect.height < 0.0 || y > h as f32 {
                if !row.separator {
                    entry_idx += 1;
                }
                continue;
            }
            if row.separator {
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(row.rect.x, y, row.rect.width, 1.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(border.r, border.g, border.b, 0.7)),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
                continue;
            }
            let is_hovered = row.enabled && self.hovered == Some(entry_idx);
            entry_idx += 1;
            if is_hovered && self.hover_pill.is_none() {
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(row.rect.x, y, row.rect.width, row.rect.height),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(
                            hover_bg.r, hover_bg.g, hover_bg.b, hover_bg.a,
                        )),
                        radii: Radii::uniform(8.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            let indent = (row.depth.min(6) as f32) * 12.0;
            let mut text_x = row.rect.x + 10.0 + indent;
            let text_color = if is_hovered {
                ColorF::rgba(hover_fg.r, hover_fg.g, hover_fg.b, hover_fg.a)
            } else if row.enabled {
                ColorF::rgba(fg.r, fg.g, fg.b, fg.a)
            } else {
                ColorF::rgba(muted.r, muted.g, muted.b, 0.55)
            };
            let active_toggle_color = if is_hovered {
                text_color
            } else if row.enabled {
                ColorF::rgba(primary.r, primary.g, primary.b, primary.a)
            } else {
                ColorF::rgba(muted.r, muted.g, muted.b, 0.55)
            };
            let indicator_y = y + (row.rect.height - 14.0) * 0.5;
            match row.toggle_kind {
                MenuToggleKind::Checkmark => {
                    let glyph_name = match row.toggle_state {
                        MenuToggleState::On => "check",
                        MenuToggleState::Indeterminate => "minus",
                        MenuToggleState::Off => "rectangle",
                    };
                    let glyph_color = match row.toggle_state {
                        MenuToggleState::On | MenuToggleState::Indeterminate => active_toggle_color,
                        MenuToggleState::Off => text_color,
                    };
                    paint.ops.push(PaintOp::Glyph {
                        rect: RenderRect::new(text_x, indicator_y, 14.0, 14.0),
                        payload: GlyphPayload {
                            name: glyph_name.to_owned(),
                            size: 14.0,
                            color: glyph_color,
                        },
                        transform: Mat3::identity(),
                    });
                    text_x += 20.0;
                }
                MenuToggleKind::Radio => {
                    let glyph_name = match row.toggle_state {
                        MenuToggleState::Indeterminate => "minus",
                        MenuToggleState::On | MenuToggleState::Off => "circle",
                    };
                    let glyph_color = match row.toggle_state {
                        MenuToggleState::On | MenuToggleState::Indeterminate => active_toggle_color,
                        MenuToggleState::Off => text_color,
                    };
                    paint.ops.push(PaintOp::Glyph {
                        rect: RenderRect::new(text_x, indicator_y, 14.0, 14.0),
                        payload: GlyphPayload {
                            name: glyph_name.to_owned(),
                            size: 14.0,
                            color: glyph_color,
                        },
                        transform: Mat3::identity(),
                    });
                    if row.toggle_state == MenuToggleState::On {
                        paint.ops.push(PaintOp::Rect {
                            rect: RenderRect::new(
                                text_x + 4.0,
                                y + (row.rect.height - 6.0) * 0.5,
                                6.0,
                                6.0,
                            ),
                            style: RectStyle {
                                fill: FillStyle::Solid(active_toggle_color),
                                radii: Radii::uniform(3.0),
                                ..RectStyle::default()
                            },
                            transform: Mat3::identity(),
                        });
                    }
                    text_x += 20.0;
                }
                MenuToggleKind::None => {}
            }
            let mut drew_icon = false;
            if let Some(icon_name) = row.icon.as_deref().filter(|name| !name.is_empty()) {
                if has_icon_glyph(icon_name) {
                    paint.ops.push(PaintOp::Glyph {
                        rect: RenderRect::new(text_x, indicator_y, 14.0, 14.0),
                        payload: GlyphPayload {
                            name: icon_name.to_owned(),
                            size: 14.0,
                            color: text_color,
                        },
                        transform: Mat3::identity(),
                    });
                    text_x += 20.0;
                    drew_icon = true;
                } else if let Some(texture) = load_icon_texture_async(icon_name, 14, 14) {
                    paint.ops.push(PaintOp::Image {
                        rect: RenderRect::new(text_x, indicator_y, 14.0, 14.0),
                        texture,
                        style: ImageStyle {
                            fit_mode: ImageFitMode::Contain,
                            ..ImageStyle::default()
                        },
                        transform: Mat3::identity(),
                    });
                    text_x += 20.0;
                    drew_icon = true;
                } else if std::path::Path::new(icon_name).is_file() {
                    text_x += 20.0;
                    drew_icon = true;
                }
            }
            if !drew_icon && !row.icon_data.is_empty() {
                if let Some(texture) = decode_icon_data(&row.icon_data) {
                    paint.ops.push(PaintOp::Image {
                        rect: RenderRect::new(text_x, indicator_y, 14.0, 14.0),
                        texture,
                        style: ImageStyle {
                            fit_mode: ImageFitMode::Contain,
                            ..ImageStyle::default()
                        },
                        transform: Mat3::identity(),
                    });
                    text_x += 20.0;
                }
            }
            let right_reserve = if row.has_children { 24.0 } else { 10.0 };
            let text_w = (row.rect.x + row.rect.width - text_x - right_reserve).max(1.0);
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(text_x, y, text_w, row.rect.height),
                payload: TextPayload {
                    text: row.label.clone(),
                    font_family: String::new(),
                    font_size: 13.0,
                    font_weight: 700,
                    italic: false,
                    color: text_color,
                    align: TextAlign::Start,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: true,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
            if row.has_children {
                paint.ops.push(PaintOp::Glyph {
                    rect: RenderRect::new(
                        row.rect.x + row.rect.width - 20.0,
                        indicator_y,
                        14.0,
                        14.0,
                    ),
                    payload: GlyphPayload {
                        name: "chevron-right".to_owned(),
                        size: 14.0,
                        color: text_color,
                    },
                    transform: Mat3::identity(),
                });
            }
        }
        paint.ops.push(PaintOp::PopClip);
        Scene::from_paint_scene(paint)
    }
}

fn decode_icon_data(data: &[u8]) -> Option<Texture> {
    let img = image::load_from_memory(data).ok()?.to_rgba8();
    Texture::new(img.width(), img.height(), img.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;
    use kaze_theme::color::RgbaColor;

    fn test_style() -> ThemeStyle {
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
    fn renders_file_path_and_dbusmenu_icon_data_alongside_glyphs() {
        let dir = std::env::temp_dir().join(format!("kaze-tray-menu-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let icon_file = dir.join("tray-icon.png");
        let mut png_bytes = Vec::new();
        assert!(image::codecs::png::PngEncoder::new(&mut png_bytes)
            .write_image(&[0, 255, 0, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .is_ok());
        assert!(std::fs::write(&icon_file, &png_bytes).is_ok());

        let items = vec![
            TrayMenuItem::toggle_entry(
                1,
                "Glyph Item",
                true,
                MenuToggleKind::None,
                MenuToggleState::Off,
                Some("settings".into()),
                Vec::new(),
            ),
            TrayMenuItem::toggle_entry(
                2,
                "Path Item",
                true,
                MenuToggleKind::None,
                MenuToggleState::Off,
                Some(icon_file.to_string_lossy().into_owned()),
                Vec::new(),
            ),
            TrayMenuItem::toggle_entry(
                3,
                "Bytes Item",
                true,
                MenuToggleKind::None,
                MenuToggleState::Off,
                None,
                Vec::new(),
            )
            .with_icon_data(png_bytes),
        ];

        let mut menu = TrayMenu::level_with_interaction(&items, 220, &test_style(), None, 0.0);
        let scene = menu.scene(&test_style());
        let ops = &scene.paint_scene.expect("paint scene").ops;
        let glyph_count = ops
            .iter()
            .filter(|op| matches!(op, PaintOp::Glyph { .. }))
            .count();
        let image_count = ops
            .iter()
            .filter(|op| matches!(op, PaintOp::Image { .. }))
            .count();
        assert_eq!(glyph_count, 1);
        assert_eq!(image_count, 2);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scrolled_entries_only_receive_pointer_hits_inside_the_painted_clip() {
        let style = test_style();
        let items: Vec<_> = (1..=17)
            .map(|id| TrayMenuItem::Entry {
                id,
                label: format!("Item {id}"),
                enabled: true,
                checked: None,
                children: Vec::new(),
            })
            .collect();
        let top = TrayMenu::level_with_interaction(&items, 220, &style, None, 35.0);
        let bottom = TrayMenu::level_with_interaction(&items, 220, &style, None, 27.0);
        assert_eq!(top.hit_menu_id(110.0, 0.4), None);
        assert_eq!(bottom.hit_menu_id(110.0, 459.6), None);
        assert_eq!(top.hovered_index(6.5, 2.5), None);
        assert_eq!(bottom.hovered_index(213.5, 457.5), None);
        assert_eq!(top.hit_menu_id(110.0, 2.0), Some(2));
        assert_eq!(bottom.hit_menu_id(110.0, 457.5), Some(16));
        assert_eq!(bottom.hit_menu_id(110.0, 458.0), None);
    }

    #[test]
    fn keyboard_navigation_scrolls_focused_entry_into_view() {
        let items: Vec<TrayMenuItem> = (1..=25)
            .map(|id| TrayMenuItem::Entry {
                id,
                label: format!("Item {id}"),
                enabled: true,
                checked: None,
                children: Vec::new(),
            })
            .collect();
        let style = test_style();
        let mut nav = TrayMenuNavigator::default();

        assert_eq!(
            nav.handle_key(&items, 0, 220, &style, TrayMenuKey::Up),
            TrayMenuNavResult::Redraw
        );
        assert_eq!(nav.root_hovered, Some(24));
        assert!(nav.root_scroll > 0.0);
        let menu_bottom = TrayMenu::level_with_interaction(
            &items,
            220,
            &style,
            nav.root_hovered,
            nav.root_scroll,
        );
        let vis_last = menu_bottom.entry_visual_y(24).expect("last visual y");
        assert!(vis_last >= 0.0 && vis_last + 30.0 <= menu_bottom.size.1 as f32);

        assert_eq!(
            nav.handle_key(&items, 0, 220, &style, TrayMenuKey::Down),
            TrayMenuNavResult::Redraw
        );
        assert_eq!(nav.root_hovered, Some(0));
        assert_eq!(nav.root_scroll, 0.0);

        for _ in 0..18 {
            assert_eq!(
                nav.handle_key(&items, 0, 220, &style, TrayMenuKey::Down),
                TrayMenuNavResult::Redraw
            );
        }
        assert_eq!(nav.root_hovered, Some(18));
        assert!(nav.root_scroll > 0.0);
        let menu_mid = TrayMenu::level_with_interaction(
            &items,
            220,
            &style,
            nav.root_hovered,
            nav.root_scroll,
        );
        let vis_mid = menu_mid.entry_visual_y(18).expect("mid visual y");
        assert!(vis_mid >= 0.0 && vis_mid + 30.0 <= menu_mid.size.1 as f32);
    }

    #[test]
    fn gliding_hover_pill_replaces_static_row_highlight_rect() {
        let items = vec![
            TrayMenuItem::Entry {
                id: 1,
                label: "First".to_owned(),
                enabled: true,
                checked: None,
                children: Vec::new(),
            },
            TrayMenuItem::Entry {
                id: 2,
                label: "Second".to_owned(),
                enabled: true,
                checked: None,
                children: Vec::new(),
            },
        ];
        let style = test_style();
        let mut menu = TrayMenu::level_with_interaction(&items, 220, &style, Some(1), 0.0)
            .with_hover_motion(Some((21.0, 30.0, 0.85)));
        let scene = menu.scene(&style);
        let ops = &scene.paint_scene.expect("paint scene").ops;
        let rect_ops: Vec<_> = ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Rect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(rect_ops.len(), 2);
        assert!((rect_ops[1].y - 21.0).abs() < 0.01);
        assert!((rect_ops[1].height - 30.0).abs() < 0.01);
    }
}
