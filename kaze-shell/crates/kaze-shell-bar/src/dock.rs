use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
use kaze_ui::input::InputEvent;
use kaze_ui::paint::DrawCommand;
use kaze_ui::palette::Palette;
use kaze_ui::widget::Widget;
use kaze_ui::{DrawList, Point, Rect, ThemeStyle, UiRoot, WidgetId, WidgetKind};

use crate::tray_menu::TrayMenuItem;

const CELL_PAD: f32 = 6.0;
const HOVER_FALLOFF_INFLUENCE: f32 = 1.5;

#[derive(Clone, Debug, PartialEq)]
pub struct DockApp {
    pub id: String,
    pub title: String,
    pub running: bool,
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockVisibility {
    Hidden,
    Revealing,
    #[default]
    Visible,
    Hiding,
}

impl DockVisibility {
    pub fn pointer_enter(self) -> Self {
        match self {
            Self::Hidden | Self::Hiding => Self::Revealing,
            state => state,
        }
    }

    pub fn animation_complete(self) -> Self {
        match self {
            Self::Revealing => Self::Visible,
            Self::Hiding => Self::Hidden,
            state => state,
        }
    }

    pub fn pointer_leave(self) -> Self {
        match self {
            Self::Visible | Self::Revealing => Self::Hiding,
            state => state,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockState {
    pub apps: Vec<DockApp>,
    pub hovered: Option<usize>,
    pub auto_hide: bool,
    pub floating: bool,
    pub visibility: DockVisibility,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockAction {
    LaunchOrFocus(String),
    CloseApp(String),
    TogglePin(String),
    Focus(String),
    Launch(String),
    ContextMenu(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockLayoutConfig {
    pub position: DockEdge,
    pub icon_size: f32,
    pub main_axis_padding: f32,
    pub cross_axis_padding: f32,
    pub item_spacing: f32,
    pub background_opacity: f32,
    pub border_width: f32,
    pub radius: f32,
    pub shadow: bool,
    pub magnification: bool,
    pub magnification_scale: f32,
    pub active_scale: f32,
    pub inactive_scale: f32,
    pub active_opacity: f32,
    pub inactive_opacity: f32,
    pub show_dots: bool,
    pub show_instance_count: bool,
    pub launcher_position: DockLauncherPosition,
    pub launcher_icon: String,
}

impl Default for DockLayoutConfig {
    fn default() -> Self {
        Self {
            position: DockEdge::Bottom,
            icon_size: 28.0,
            main_axis_padding: 10.0,
            cross_axis_padding: 8.0,
            item_spacing: 8.0,
            background_opacity: 0.94,
            border_width: 1.0,
            radius: kaze_ui::style::RADIUS_XL,
            shadow: true,
            magnification: false,
            magnification_scale: 1.45,
            active_scale: 1.0,
            inactive_scale: 1.0,
            active_opacity: 1.0,
            inactive_opacity: 1.0,
            show_dots: true,
            show_instance_count: true,
            launcher_position: DockLauncherPosition::None,
            launcher_icon: "grid-dots".to_owned(),
        }
    }
}

impl From<&DockConfig> for DockLayoutConfig {
    fn from(cfg: &DockConfig) -> Self {
        Self {
            position: cfg.position,
            icon_size: cfg.icon_size.max(16) as f32,
            main_axis_padding: cfg.main_axis_padding.max(0) as f32,
            cross_axis_padding: cfg.cross_axis_padding.max(0) as f32,
            item_spacing: cfg.item_spacing.max(0) as f32,
            background_opacity: cfg.background_opacity.clamp(0.0, 1.0),
            border_width: cfg.border_width.max(0.0),
            radius: cfg.radius.max(0) as f32,
            shadow: cfg.shadow,
            magnification: cfg.magnification,
            magnification_scale: cfg.magnification_scale.clamp(1.0, 2.5),
            active_scale: cfg.active_scale.clamp(0.5, 1.5),
            inactive_scale: cfg.inactive_scale.clamp(0.5, 1.5),
            active_opacity: cfg.active_opacity.clamp(0.0, 1.0),
            inactive_opacity: cfg.inactive_opacity.clamp(0.0, 1.0),
            show_dots: cfg.show_dots,
            show_instance_count: cfg.show_instance_count,
            launcher_position: cfg.launcher_position,
            launcher_icon: if cfg.launcher_icon.is_empty() {
                "grid-dots".to_owned()
            } else {
                cfg.launcher_icon.clone()
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockWindowInfo {
    pub id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockDesktopAction {
    pub id: String,
    pub name: String,
    pub exec: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockAppMeta {
    pub windows: Vec<DockWindowInfo>,
    pub desktop_actions: Vec<DockDesktopAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockDragState {
    pub origin_index: usize,
    pub target_index: usize,
    pub start_main: f32,
    pub pointer_main: f32,
}

impl DockDragState {
    pub fn visual_offset(&self) -> f32 {
        self.pointer_main - self.start_main
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockMenuEntryId {
    Open,
    NewWindow,
    DesktopAction(usize),
    FocusWindow(String),
    ToggleMinimizeWindow(String),
    TogglePin,
    CloseWindow(String),
    CloseAllWindows,
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockContextMenuEntry {
    pub id: DockMenuEntryId,
    pub label: String,
    pub icon: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockClickOutcome {
    ToggleLauncher,
    Launch(String),
    FocusWindow(String),
    MinimizeWindow(String),
    RestoreWindow(String),
}

pub fn dock_magnification_scale(
    pointer_main: f32,
    item_center_main: f32,
    pitch: f32,
    max_scale: f32,
) -> f32 {
    if max_scale <= 1.0 || pitch <= 0.0 {
        return 1.0;
    }
    let influence = pitch * HOVER_FALLOFF_INFLUENCE;
    let distance = (pointer_main - item_center_main).abs();
    if distance >= influence {
        return 1.0;
    }
    let t = distance / influence;
    let cosine = (t * FRAC_PI_2).cos();
    let falloff = cosine * cosine;
    1.0 + (max_scale - 1.0) * falloff
}

#[derive(Clone)]
struct DockSlot {
    id: String,
    title: String,
    app_index: Option<usize>,
    running: bool,
    active: bool,
    instance_count: usize,
    minimized_count: usize,
    is_launcher: bool,
}

pub struct Dock {
    pub root: UiRoot,
    pub state: DockState,
    pub size: (u32, u32),
    targets: Vec<(WidgetId, String)>,
    hits: Vec<(Rect, String)>,
    icon_paths: HashMap<String, String>,
    layout: DockLayoutConfig,
    pointer_pos: Option<Point>,
    app_meta: HashMap<String, DockAppMeta>,
    drag: Option<DockDragState>,
    animated_pointer_main: Option<f32>,
    magnification_strength: f32,
}

impl Dock {
    pub fn new(width: u32, height: u32, state: DockState, style: &ThemeStyle) -> Self {
        let mut root = UiRoot::new();
        let mut targets = Vec::new();
        let item = 50.0;
        let total = (state.apps.len().max(1) as f32 * item + 20.0).min(width as f32);
        let start = (width as f32 - total) / 2.0;
        for (index, app) in state.apps.iter().enumerate() {
            let id = root.insert(Widget::new(WidgetKind::Button(app.title.clone())));
            root.set_rect(
                id,
                Rect {
                    x: start + 10.0 + index as f32 * item,
                    y: ((height as f32 - 42.0) / 2.0).max(0.0),
                    width: 42.0,
                    height: 42.0,
                },
            );
            targets.push((id, app.id.clone()));
        }
        let _ = style;
        Self {
            root,
            state,
            size: (width.max(1), height.max(1)),
            targets,
            hits: Vec::new(),
            icon_paths: HashMap::new(),
            layout: DockLayoutConfig::default(),
            pointer_pos: None,
            app_meta: HashMap::new(),
            drag: None,
            animated_pointer_main: None,
            magnification_strength: 1.0,
        }
    }

    pub fn with_config(mut self, cfg: &DockConfig) -> Self {
        self.configure_from(cfg);
        self
    }

    pub fn with_layout_config(mut self, layout: DockLayoutConfig) -> Self {
        self.layout = layout;
        self
    }

    pub fn configure_from(&mut self, cfg: &DockConfig) {
        self.layout = DockLayoutConfig::from(cfg);
    }

    pub fn layout_config(&self) -> &DockLayoutConfig {
        &self.layout
    }

    pub fn is_vertical(&self) -> bool {
        matches!(self.layout.position, DockEdge::Left | DockEdge::Right)
    }

    pub fn set_icon_paths(&mut self, map: HashMap<String, String>) {
        self.icon_paths = map;
    }

    pub fn set_app_meta(&mut self, app_id: impl Into<String>, meta: DockAppMeta) {
        self.app_meta.insert(app_id.into(), meta);
    }

    pub fn set_pointer_pos(&mut self, point: Option<Point>) -> bool {
        let pos_changed = self.pointer_pos != point;
        self.pointer_pos = point;
        let hover_changed = match point {
            Some(pt) => self.set_hover(pt),
            None => self.state.hovered.take().is_some(),
        };
        pos_changed || hover_changed
    }

    pub fn set_magnification_motion(&mut self, pointer_main: Option<f32>, strength: f32) {
        self.animated_pointer_main = pointer_main.filter(|v| v.is_finite());
        self.magnification_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            1.0
        };
    }

    pub fn drag_state(&self) -> Option<&DockDragState> {
        self.drag.as_ref()
    }

    pub fn set_drag_state(&mut self, drag: Option<DockDragState>) {
        self.drag = drag;
    }

    pub fn drag_active_index(&self) -> Option<usize> {
        self.drag.as_ref().map(|drag| drag.origin_index)
    }

    pub fn drag_target_index(&self) -> Option<usize> {
        self.drag.as_ref().map(|drag| drag.target_index)
    }

    pub fn drag_visual_offset(&self) -> f32 {
        self.drag.as_ref().map_or(0.0, DockDragState::visual_offset)
    }

    pub fn slot_drag_offset(&self, app_index: usize) -> f32 {
        let Some(drag) = &self.drag else {
            return 0.0;
        };
        let pitch = self.item_pitch();
        if app_index == drag.origin_index {
            drag.visual_offset()
        } else if app_index > drag.origin_index && app_index <= drag.target_index {
            -pitch
        } else if app_index < drag.origin_index && app_index >= drag.target_index {
            pitch
        } else {
            0.0
        }
    }

    fn pinned_count(&self) -> usize {
        self.state.apps.iter().take_while(|app| app.pinned).count()
    }

    fn slots(&self) -> Vec<DockSlot> {
        let mut out = Vec::with_capacity(self.state.apps.len() + 1);
        let launcher_slot = || DockSlot {
            id: "launcher".to_owned(),
            title: "Launcher".to_owned(),
            app_index: None,
            running: false,
            active: false,
            instance_count: 0,
            minimized_count: 0,
            is_launcher: true,
        };
        if self.layout.launcher_position == DockLauncherPosition::Start {
            out.push(launcher_slot());
        }
        for (index, app) in self.state.apps.iter().enumerate() {
            let meta = self.app_meta.get(&app.id);
            let instance_count = meta.map_or(usize::from(app.running), |m| m.windows.len());
            let minimized_count =
                meta.map_or(0, |m| m.windows.iter().filter(|w| w.minimized).count());
            let active = meta.is_some_and(|m| m.windows.iter().any(|w| w.active));
            out.push(DockSlot {
                id: app.id.clone(),
                title: app.title.clone(),
                app_index: Some(index),
                running: app.running || instance_count > 0,
                active,
                instance_count,
                minimized_count,
                is_launcher: false,
            });
        }
        if self.layout.launcher_position == DockLauncherPosition::End {
            out.push(launcher_slot());
        }
        out
    }

    fn item_cell_main(&self) -> f32 {
        self.layout.icon_size + CELL_PAD * 2.0
    }

    fn item_pitch(&self) -> f32 {
        self.item_cell_main() + self.layout.item_spacing
    }

    pub fn recommended_size(&self) -> (u32, u32) {
        let slot_count = self.state.apps.len()
            + usize::from(self.layout.launcher_position != DockLauncherPosition::None);
        let n = slot_count.max(1) as f32;
        let cell = self.item_cell_main();
        let main_content = n * cell
            + (n - 1.0).max(0.0) * self.layout.item_spacing
            + self.layout.main_axis_padding * 2.0;
        let zoom_main_pad = if self.layout.magnification && self.layout.magnification_scale > 1.0 {
            (self.layout.icon_size * (self.layout.magnification_scale - 1.0)).ceil()
        } else {
            0.0
        };
        let zoom_cross_pad = if self.layout.magnification && self.layout.magnification_scale > 1.0 {
            (self.layout.icon_size * (self.layout.magnification_scale - 1.0) + CELL_PAD).ceil()
        } else {
            0.0
        };
        let thickness = cell + self.layout.cross_axis_padding * 2.0;
        let main = (main_content + zoom_main_pad).ceil().max(1.0) as u32;
        let cross = (thickness + zoom_cross_pad).ceil().max(1.0) as u32;
        if self.is_vertical() {
            (cross, main)
        } else {
            (main, cross)
        }
    }

    fn rest_layout_geometry(&self, slot_count: usize) -> (Rect, f32) {
        let count = slot_count.max(1);
        let cell = self.item_cell_main();
        let pitch = self.item_pitch();
        let main_len = (count as f32 * cell
            + (count.saturating_sub(1) as f32) * self.layout.item_spacing
            + self.layout.main_axis_padding * 2.0)
            .max(cell);
        let thickness = (cell + self.layout.cross_axis_padding * 2.0).max(cell);
        let w = self.size.0 as f32;
        let h = self.size.1 as f32;
        if self.is_vertical() {
            let outer_h = main_len.min(h);
            let outer_w = thickness.min(w);
            let outer_x = match self.layout.position {
                DockEdge::Left => ((w - outer_w) * 0.5).clamp(0.0, 8.0),
                DockEdge::Right => (w - outer_w - ((w - outer_w) * 0.5).min(8.0)).max(0.0),
                _ => ((w - outer_w) * 0.5).max(0.0),
            };
            let outer_y = ((h - outer_h) * 0.5).max(0.0);
            let first_center = outer_y + self.layout.main_axis_padding + cell * 0.5;
            (
                Rect {
                    x: outer_x,
                    y: outer_y,
                    width: outer_w,
                    height: outer_h,
                },
                first_center,
            )
        } else {
            let outer_w = main_len.min(w);
            let outer_h = thickness.min(h);
            let outer_x = ((w - outer_w) * 0.5).max(0.0);
            let outer_y = match self.layout.position {
                DockEdge::Top => ((h - outer_h) * 0.5).clamp(0.0, 8.0),
                DockEdge::Bottom => (h - outer_h - ((h - outer_h) * 0.5).min(8.0)).max(0.0),
                _ => ((h - outer_h) * 0.5).max(0.0),
            };
            let first_center = outer_x + self.layout.main_axis_padding + cell * 0.5;
            let _ = pitch;
            (
                Rect {
                    x: outer_x,
                    y: outer_y,
                    width: outer_w,
                    height: outer_h,
                },
                first_center,
            )
        }
    }

    pub fn item_scales(&self) -> Vec<f32> {
        let slots = self.slots();
        let (_, first_center) = self.rest_layout_geometry(slots.len());
        let pitch = self.item_pitch();
        let vertical = self.is_vertical();
        let pointer_main = self
            .animated_pointer_main
            .or_else(|| self.pointer_pos.map(|p| if vertical { p.y } else { p.x }));
        let strength = self.magnification_strength.clamp(0.0, 1.0);
        slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let base_scale = if slot.is_launcher || slot.running {
                    self.layout.active_scale
                } else {
                    self.layout.inactive_scale
                };
                let hover_mult = if self.layout.magnification && strength > 0.001 {
                    if let Some(pm) = pointer_main {
                        let center = first_center + i as f32 * pitch;
                        let raw = dock_magnification_scale(
                            pm,
                            center,
                            pitch,
                            self.layout.magnification_scale,
                        );
                        1.0 + (raw - 1.0) * strength
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                base_scale * hover_mult
            })
            .collect()
    }

    pub fn begin_drag(&mut self, index: usize, pointer: Point) -> bool {
        let pinned_count = self.pinned_count();
        if index >= pinned_count || !self.state.apps.get(index).is_some_and(|a| a.pinned) {
            return false;
        }
        let main = if self.is_vertical() {
            pointer.y
        } else {
            pointer.x
        };
        self.drag = Some(DockDragState {
            origin_index: index,
            target_index: index,
            start_main: main,
            pointer_main: main,
        });
        true
    }

    pub fn update_drag(&mut self, pointer: Point) -> Option<usize> {
        let pinned_count = self.pinned_count();
        if pinned_count == 0 {
            return None;
        }
        let vertical = self.is_vertical();
        let slot_count = self.slots().len();
        let (_, first_center) = self.rest_layout_geometry(slot_count);
        let pitch = self.item_pitch();
        let launcher_offset =
            usize::from(self.layout.launcher_position == DockLauncherPosition::Start);
        let drag = self.drag.as_mut()?;
        let main = if vertical { pointer.y } else { pointer.x };
        drag.pointer_main = main;
        let mut best_idx = drag.target_index.min(pinned_count - 1);
        let mut best_dist = f32::INFINITY;
        for i in 0..pinned_count {
            let center = first_center + (i + launcher_offset) as f32 * pitch;
            let dist = (main - center).abs();
            if dist < best_dist {
                best_dist = dist;
                best_idx = i;
            }
        }
        drag.target_index = best_idx;
        Some(best_idx)
    }

    pub fn commit_drag(&mut self) -> Option<Vec<String>> {
        let drag = self.drag.take()?;
        let pinned_count = self.pinned_count();
        if drag.origin_index < pinned_count && drag.target_index < pinned_count {
            let item = self.state.apps.remove(drag.origin_index);
            self.state.apps.insert(drag.target_index, item);
        }
        Some(
            self.state
                .apps
                .iter()
                .filter(|app| app.pinned)
                .map(|app| app.id.clone())
                .collect(),
        )
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub fn reconcile_apps(&mut self, running: &[DockApp]) {
        let mut apps = self
            .state
            .apps
            .iter()
            .filter(|app| app.pinned)
            .cloned()
            .map(|mut app| {
                app.running = false;
                app
            })
            .collect::<Vec<_>>();
        for app in running {
            if let Some(existing) = apps.iter_mut().find(|existing| existing.id == app.id) {
                existing.running = true;
                existing.title = app.title.clone();
            } else if app.running {
                let mut app = app.clone();
                app.pinned = false;
                apps.push(app);
            }
        }
        self.state.apps = apps;
    }

    pub fn resolve_primary_click(&self, app_id: &str) -> Option<DockClickOutcome> {
        if app_id == "launcher" {
            return Some(DockClickOutcome::ToggleLauncher);
        }
        let app = self.state.apps.iter().find(|a| a.id == app_id)?;
        let windows = self
            .app_meta
            .get(app_id)
            .map(|m| m.windows.as_slice())
            .unwrap_or(&[]);
        if windows.is_empty() {
            return Some(DockClickOutcome::Launch(app.id.clone()));
        }
        if windows.len() == 1 {
            let w = &windows[0];
            if w.minimized {
                return Some(DockClickOutcome::RestoreWindow(w.id.clone()));
            }
            if w.active {
                return Some(DockClickOutcome::MinimizeWindow(w.id.clone()));
            }
            return Some(DockClickOutcome::FocusWindow(w.id.clone()));
        }
        if let Some(active_idx) = windows.iter().position(|w| w.active) {
            let next = &windows[(active_idx + 1) % windows.len()];
            if next.minimized {
                return Some(DockClickOutcome::RestoreWindow(next.id.clone()));
            }
            return Some(DockClickOutcome::FocusWindow(next.id.clone()));
        }
        if let Some(first_visible) = windows.iter().find(|w| !w.minimized) {
            return Some(DockClickOutcome::FocusWindow(first_visible.id.clone()));
        }
        Some(DockClickOutcome::RestoreWindow(windows[0].id.clone()))
    }

    pub fn resolve_scroll_cycle(&mut self, point: Point, forward: bool) -> Option<String> {
        let _ = self.set_hover(point);
        let (app_id, _) = self.hovered_hit_rect()?;
        let windows = self
            .app_meta
            .get(&app_id)
            .map(|m| m.windows.as_slice())
            .unwrap_or(&[]);
        if windows.is_empty() {
            return None;
        }
        if windows.len() == 1 {
            let w = &windows[0];
            return (!w.active).then(|| w.id.clone());
        }
        let next_idx = if let Some(active_idx) = windows.iter().position(|w| w.active) {
            if forward {
                (active_idx + 1) % windows.len()
            } else {
                (active_idx + windows.len() - 1) % windows.len()
            }
        } else if forward {
            0
        } else {
            windows.len() - 1
        };
        Some(windows[next_idx].id.clone())
    }

    pub fn context_menu_entries(&self, index: usize) -> Vec<DockContextMenuEntry> {
        let Some(app) = self.state.apps.get(index) else {
            return Vec::new();
        };
        let meta = self.app_meta.get(&app.id);
        let windows = meta.map(|m| m.windows.as_slice()).unwrap_or(&[]);
        let actions = meta.map(|m| m.desktop_actions.as_slice()).unwrap_or(&[]);
        let mut entries = Vec::new();
        if windows.is_empty() {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::Open,
                label: "Open".to_owned(),
                icon: Some("app-window".to_owned()),
                enabled: true,
            });
        } else {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::NewWindow,
                label: "New Window".to_owned(),
                icon: Some("plus".to_owned()),
                enabled: true,
            });
            for win in windows {
                let win_title = if win.title.is_empty() {
                    app.title.clone()
                } else {
                    win.title.clone()
                };
                entries.push(DockContextMenuEntry {
                    id: DockMenuEntryId::FocusWindow(win.id.clone()),
                    label: win_title,
                    icon: Some("app-window".to_owned()),
                    enabled: true,
                });
                entries.push(DockContextMenuEntry {
                    id: DockMenuEntryId::ToggleMinimizeWindow(win.id.clone()),
                    label: if win.minimized {
                        "Restore Window".to_owned()
                    } else {
                        "Minimize Window".to_owned()
                    },
                    icon: Some("minus".to_owned()),
                    enabled: true,
                });
            }
        }
        for (idx, action) in actions.iter().enumerate() {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::DesktopAction(idx),
                label: action.name.clone(),
                icon: None,
                enabled: true,
            });
        }
        entries.push(DockContextMenuEntry {
            id: DockMenuEntryId::Separator,
            label: String::new(),
            icon: None,
            enabled: false,
        });
        entries.push(DockContextMenuEntry {
            id: DockMenuEntryId::TogglePin,
            label: if app.pinned {
                "Unpin from Dock".to_owned()
            } else {
                "Pin to Dock".to_owned()
            },
            icon: Some("pin".to_owned()),
            enabled: true,
        });
        if windows.len() == 1 {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::CloseWindow(windows[0].id.clone()),
                label: "Close Window".to_owned(),
                icon: Some("x".to_owned()),
                enabled: true,
            });
        } else if windows.len() > 1 {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::CloseAllWindows,
                label: "Close All Windows".to_owned(),
                icon: Some("x".to_owned()),
                enabled: true,
            });
        } else if app.running {
            entries.push(DockContextMenuEntry {
                id: DockMenuEntryId::CloseAllWindows,
                label: "Close".to_owned(),
                icon: Some("x".to_owned()),
                enabled: true,
            });
        }
        entries
    }

    pub fn context_menu_tray_items(&self, index: usize) -> Vec<TrayMenuItem> {
        self.context_menu_entries(index)
            .into_iter()
            .enumerate()
            .map(|(i, entry)| match entry.id {
                DockMenuEntryId::Separator => TrayMenuItem::Separator,
                _ => TrayMenuItem::toggle_entry(
                    i as i32 + 1,
                    entry.label,
                    entry.enabled,
                    crate::tray_menu::MenuToggleKind::None,
                    crate::tray_menu::MenuToggleState::Off,
                    entry.icon,
                    Vec::new(),
                ),
            })
            .collect()
    }

    pub fn context_menu(&self, index: usize) -> Vec<String> {
        self.state
            .apps
            .get(index)
            .map(|app| {
                if app.pinned {
                    vec!["Open".into(), "Unpin".into(), "Close".into()]
                } else {
                    vec!["Open".into(), "Pin".into(), "Close".into()]
                }
            })
            .unwrap_or_default()
    }

    pub fn set_hover(&mut self, point: Point) -> bool {
        let next = self
            .hits
            .iter()
            .position(|(rect, _)| contains(*rect, point));
        if next != self.state.hovered {
            self.state.hovered = next;
            true
        } else {
            false
        }
    }

    pub fn hovered_title(&self) -> Option<&str> {
        let idx = self.state.hovered?;
        let slot_id = &self.hits.get(idx)?.1;
        if slot_id == "launcher" {
            return Some("Launcher");
        }
        self.state
            .apps
            .iter()
            .find(|app| &app.id == slot_id)
            .map(|app| app.title.as_str())
    }

    pub fn hovered_hit_rect(&self) -> Option<(String, Rect)> {
        let idx = self.state.hovered?;
        self.hits.get(idx).map(|(rect, id)| (id.clone(), *rect))
    }

    pub fn click_button(&mut self, point: Point, button: u32) -> Option<DockAction> {
        let id = self
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, point))
            .map(|(_, id)| id)?;
        if id == "launcher" {
            return match button {
                1 | 0x110 => Some(DockAction::LaunchOrFocus("launcher".to_owned())),
                _ => None,
            };
        }
        let app = self.state.apps.iter().find(|app| &app.id == id)?;
        match button {
            1 | 0x110 => Some(DockAction::LaunchOrFocus(app.id.clone())),
            2 | 0x112 => Some(DockAction::CloseApp(app.id.clone())),
            3 | 0x111 => Some(DockAction::ContextMenu(app.id.clone())),
            _ => None,
        }
    }

    pub fn click(&mut self, point: Point) -> Option<DockAction> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, point))
            .and_then(|(_, id)| {
                if id == "launcher" {
                    return Some(DockAction::LaunchOrFocus("launcher".to_owned()));
                }
                self.state.apps.iter().find(|app| &app.id == id).map(|app| {
                    if app.running {
                        DockAction::Focus(app.id.clone())
                    } else {
                        DockAction::Launch(app.id.clone())
                    }
                })
            })
    }

    pub fn right_click(&mut self, point: Point) -> Option<DockAction> {
        if let Some(action) = self.click_button(point, 3) {
            return Some(action);
        }
        self.root.dispatch_input(InputEvent::Press {
            position: point,
            button: 3,
        });
        let target = self.root.actions.last()?.target;
        self.targets
            .iter()
            .find(|(id, _)| id.0 == target)
            .map(|(_, app)| DockAction::ContextMenu(app.clone()))
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        let palette = Palette::from_theme_style(style);
        let mut list = DrawList::new();
        self.hits.clear();

        let slots = self.slots();
        let vertical = self.is_vertical();
        let cell = self.item_cell_main();
        let pitch = self.item_pitch();
        let icon_size = self.layout.icon_size;
        let (outer, first_center) = self.rest_layout_geometry(slots.len());
        let scales = self.item_scales();
        let mut spread_offsets = vec![0.0_f32; slots.len()];
        if slots.len() > 1 && self.layout.magnification {
            for index in 1..slots.len() {
                let pair_extra = icon_size * (scales[index - 1] + scales[index] - 2.0) * 0.5;
                if pair_extra > 0.0 {
                    let half = pair_extra * 0.5;
                    spread_offsets[index - 1] -= half;
                    spread_offsets[index] += half;
                }
            }
        }

        if self.layout.shadow {
            list.push(DrawCommand::Shadow {
                rect: outer,
                color: Palette::with_alpha(palette.shadow, 0.24),
                blur: 10.0,
                offset_x: 0.0,
                offset_y: 3.0,
            });
        }
        let border = if self.layout.border_width > 0.0 {
            Some(palette.outline_variant)
        } else {
            None
        };
        list.push_pill(
            outer,
            self.layout.radius.min(outer.width.min(outer.height) * 0.5),
            Palette::with_alpha(palette.surface_container, self.layout.background_opacity),
            border,
        );

        let outer_cross_center = if vertical {
            outer.x + outer.width * 0.5
        } else {
            outer.y + outer.height * 0.5
        };

        let launcher_offset =
            usize::from(self.layout.launcher_position == DockLauncherPosition::Start);

        let mut order: Vec<usize> = (0..slots.len()).collect();
        if let Some(drag) = &self.drag {
            if let Some(pos) = order
                .iter()
                .position(|&idx| slots[idx].app_index == Some(drag.origin_index))
            {
                let active_slot = order.remove(pos);
                order.push(active_slot);
            }
        }

        for slot_idx in order {
            let slot = &slots[slot_idx];
            let mut rest_center = first_center + slot_idx as f32 * pitch + spread_offsets[slot_idx];
            if let Some(app_idx) = slot.app_index {
                rest_center += self.slot_drag_offset(app_idx);
            }

            let scale = scales.get(slot_idx).copied().unwrap_or(1.0);
            let scaled_icon = (icon_size * scale).max(8.0);
            let tile_len = (cell * scale.max(1.0)).max(cell);
            let edge_shift = if scale > 1.0 {
                (scaled_icon - icon_size) * 0.5
            } else {
                0.0
            };

            let (mut tile_x, mut tile_y) = if vertical {
                (
                    outer_cross_center - tile_len * 0.5,
                    rest_center - tile_len * 0.5,
                )
            } else {
                (
                    rest_center - tile_len * 0.5,
                    outer_cross_center - tile_len * 0.5,
                )
            };
            match self.layout.position {
                DockEdge::Bottom => tile_y -= edge_shift,
                DockEdge::Top => tile_y += edge_shift,
                DockEdge::Left => tile_x += edge_shift,
                DockEdge::Right => tile_x -= edge_shift,
            }
            let tile = Rect {
                x: tile_x,
                y: tile_y,
                width: tile_len,
                height: tile_len,
            };

            let hovered = self.state.hovered == Some(slot_idx);
            if hovered {
                list.push_pill(tile, 10.0, palette.hover, None);
            }

            let icon_rect = Rect {
                x: tile.x + (tile.width - scaled_icon) * 0.5,
                y: tile.y + (tile.height - scaled_icon) * 0.5,
                width: scaled_icon,
                height: scaled_icon,
            };

            if slot.is_launcher {
                list.push(DrawCommand::Icon {
                    rect: icon_rect,
                    name: self.layout.launcher_icon.clone(),
                    color: palette.primary,
                });
            } else {
                let opacity = if slot.running {
                    self.layout.active_opacity
                } else {
                    self.layout.inactive_opacity
                };
                if let Some(path) = self
                    .icon_paths
                    .get(&slot.id)
                    .filter(|path| std::path::Path::new(path).is_file())
                {
                    let needs_opacity = opacity < 0.999;
                    if needs_opacity {
                        list.push(DrawCommand::OpacityPush(opacity));
                    }
                    list.push(DrawCommand::Image {
                        rect: icon_rect,
                        source: path.clone(),
                    });
                    if needs_opacity {
                        list.push(DrawCommand::OpacityPop);
                    }
                } else {
                    list.push(DrawCommand::Icon {
                        rect: icon_rect,
                        name: app_icon(&slot.id, &slot.title).into(),
                        color: Palette::with_alpha(palette.primary, opacity),
                    });
                }
            }

            if !slot.is_launcher && slot.running {
                let all_minimized =
                    slot.instance_count > 0 && slot.minimized_count == slot.instance_count;
                let dot_color = if slot.active {
                    palette.primary
                } else {
                    palette.on_surface_variant
                };
                if all_minimized {
                    let bar_rect = if vertical {
                        let bar_x = match self.layout.position {
                            DockEdge::Left => tile.x + 2.0,
                            _ => tile.x + tile.width - 4.0,
                        };
                        Rect {
                            x: bar_x,
                            y: tile.y + (tile.height - 12.0) * 0.5,
                            width: 2.0,
                            height: 12.0,
                        }
                    } else {
                        let bar_y = match self.layout.position {
                            DockEdge::Top => tile.y + 2.0,
                            _ => tile.y + tile.height - 4.0,
                        };
                        Rect {
                            x: tile.x + (tile.width - 12.0) * 0.5,
                            y: bar_y,
                            width: 12.0,
                            height: 2.0,
                        }
                    };
                    list.push_pill(bar_rect, 1.0, dot_color, None);
                } else if self.layout.show_dots {
                    let dot_count = slot.instance_count.clamp(1, 3);
                    let dot_size = 4.0_f32;
                    let dot_gap = 3.0_f32;
                    let span = dot_count as f32 * dot_size + (dot_count - 1) as f32 * dot_gap;
                    for d in 0..dot_count {
                        let offset = d as f32 * (dot_size + dot_gap);
                        let dot_rect = if vertical {
                            let dot_x = match self.layout.position {
                                DockEdge::Left => tile.x + 1.0,
                                _ => tile.x + tile.width - 5.0,
                            };
                            Rect {
                                x: dot_x,
                                y: tile.y + (tile.height - span) * 0.5 + offset,
                                width: dot_size,
                                height: dot_size,
                            }
                        } else {
                            let dot_y = match self.layout.position {
                                DockEdge::Top => tile.y + 1.0,
                                _ => tile.y + tile.height - 5.0,
                            };
                            Rect {
                                x: tile.x + (tile.width - span) * 0.5 + offset,
                                y: dot_y,
                                width: dot_size,
                                height: dot_size,
                            }
                        };
                        list.push_pill(dot_rect, 2.0, dot_color, None);
                    }
                }
                if self.layout.show_instance_count && slot.instance_count > 1 {
                    let badge_size = (scaled_icon * 0.30).max(16.0);
                    let badge_x = match self.layout.position {
                        DockEdge::Right => icon_rect.x - badge_size * 0.45,
                        _ => icon_rect.x + icon_rect.width - badge_size * 0.55,
                    };
                    let badge_y = match self.layout.position {
                        DockEdge::Top => icon_rect.y + icon_rect.height - badge_size * 0.55,
                        _ => icon_rect.y - badge_size * 0.45,
                    };
                    let badge_rect = Rect {
                        x: badge_x,
                        y: badge_y,
                        width: badge_size,
                        height: badge_size,
                    };
                    list.push_pill(badge_rect, badge_size * 0.5, palette.primary, None);
                    let font_size = (badge_size * 0.70).max(9.0);
                    list.push(DrawCommand::Text {
                        origin: Point {
                            x: badge_rect.x + badge_size * 0.28,
                            y: badge_rect.y + (badge_size - font_size) * 0.5,
                        },
                        text: slot.instance_count.to_string(),
                        color: palette.on_primary,
                        size: font_size,
                    });
                }
            }

            let _ = launcher_offset;
            list.push_hit(slot.id.clone(), tile);
            self.hits.push((tile, slot.id.clone()));
        }
        list
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> kaze_render::Scene {
        let mut scene = crate::bridge::draw_list_to_scene(&self.draw_list(style));
        scene.width = self.size.0;
        scene.height = self.size.1;
        scene
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.y >= rect.y
        && point.x < rect.x + rect.width
        && point.y < rect.y + rect.height
}

fn app_icon(id: &str, title: &str) -> &'static str {
    let value = format!("{} {}", id, title).to_lowercase();
    if value.contains("terminal") || value.contains("foot") {
        "terminal-2"
    } else if value.contains("browser") || value.contains("firefox") || value.contains("chrom") {
        "world"
    } else if value.contains("files") || value.contains("thunar") || value.contains("folder") {
        "folder"
    } else if value.contains("settings") {
        "settings"
    } else {
        "app-window"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_theme::color::RgbaColor;
    use kaze_ui::{Point, ThemeStyle};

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
    fn button_actions_and_hover_title() {
        let mut dock = Dock::new(
            200,
            56,
            DockState {
                apps: vec![DockApp {
                    id: "app.test".into(),
                    title: "Test App".into(),
                    running: true,
                    pinned: true,
                }],
                ..DockState::default()
            },
            &style(),
        );
        let _ = dock.draw_list(&style());
        let point = Point { x: 100.0, y: 28.0 };
        assert!(dock.set_hover(point));
        assert_eq!(dock.hovered_title(), Some("Test App"));
        assert_eq!(
            dock.click_button(point, 0x112),
            Some(DockAction::CloseApp("app.test".into()))
        );
        assert_eq!(
            dock.click_button(point, 0x111),
            Some(DockAction::ContextMenu("app.test".into()))
        );
        assert_eq!(
            dock.click_button(point, 0x110),
            Some(DockAction::LaunchOrFocus("app.test".into()))
        );
    }

    #[test]
    fn image_icons_apply_active_and_inactive_opacity_and_expose_drag_offsets() {
        let dir = std::env::temp_dir().join(format!("kaze-dock-op-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let icon_file = dir.join("icon.png");
        assert!(std::fs::write(&icon_file, [0u8; 4]).is_ok());
        let icon_path = icon_file.to_string_lossy().into_owned();

        let cfg = DockConfig {
            active_opacity: 0.9,
            inactive_opacity: 0.4,
            ..DockConfig::default()
        };
        let mut dock = Dock::new(
            240,
            60,
            DockState {
                apps: vec![
                    DockApp {
                        id: "active.app".into(),
                        title: "Active".into(),
                        running: true,
                        pinned: true,
                    },
                    DockApp {
                        id: "idle.app".into(),
                        title: "Idle".into(),
                        running: false,
                        pinned: true,
                    },
                ],
                ..DockState::default()
            },
            &style(),
        )
        .with_config(&cfg);
        dock.set_icon_paths(HashMap::from([
            ("active.app".into(), icon_path.clone()),
            ("idle.app".into(), icon_path),
        ]));

        let list = dock.draw_list(&style());
        assert!(list.is_well_formed());
        assert!(list
            .commands
            .iter()
            .any(|cmd| matches!(cmd, DrawCommand::OpacityPush(v) if (*v - 0.9).abs() < 0.001)));
        assert!(list
            .commands
            .iter()
            .any(|cmd| matches!(cmd, DrawCommand::OpacityPush(v) if (*v - 0.4).abs() < 0.001)));

        dock.set_drag_state(Some(DockDragState {
            origin_index: 0,
            target_index: 1,
            start_main: 20.0,
            pointer_main: 55.0,
        }));
        assert_eq!(dock.drag_active_index(), Some(0));
        assert_eq!(dock.drag_target_index(), Some(1));
        assert!((dock.drag_visual_offset() - 35.0).abs() < 0.001);
        assert!((dock.slot_drag_offset(0) - 35.0).abs() < 0.001);
        assert!(dock.slot_drag_offset(1) < 0.0);

        let _ = std::fs::remove_dir_all(dir);
    }
}
