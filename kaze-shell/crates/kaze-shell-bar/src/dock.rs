use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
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
    pub launcher_custom_image: String,
    pub launcher_custom_image_colorize: bool,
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
            shadow: false,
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
            launcher_custom_image: String::new(),
            launcher_custom_image_colorize: false,
        }
    }
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn non_negative_finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        fallback
    }
}

impl DockLayoutConfig {
    fn sanitized(self) -> Self {
        let defaults = Self::default();
        Self {
            position: self.position,
            icon_size: if self.icon_size.is_finite() {
                self.icon_size.max(16.0)
            } else {
                defaults.icon_size
            },
            main_axis_padding: non_negative_finite(
                self.main_axis_padding,
                defaults.main_axis_padding,
            ),
            cross_axis_padding: non_negative_finite(
                self.cross_axis_padding,
                defaults.cross_axis_padding,
            ),
            item_spacing: non_negative_finite(self.item_spacing, defaults.item_spacing),
            background_opacity: clamp_finite(
                self.background_opacity,
                0.0,
                1.0,
                defaults.background_opacity,
            ),
            border_width: non_negative_finite(self.border_width, defaults.border_width),
            radius: non_negative_finite(self.radius, defaults.radius),
            shadow: self.shadow,
            magnification: self.magnification,
            magnification_scale: clamp_finite(
                self.magnification_scale,
                1.0,
                2.5,
                defaults.magnification_scale,
            ),
            active_scale: clamp_finite(self.active_scale, 0.5, 1.5, defaults.active_scale),
            inactive_scale: clamp_finite(self.inactive_scale, 0.5, 1.5, defaults.inactive_scale),
            active_opacity: clamp_finite(self.active_opacity, 0.0, 1.0, defaults.active_opacity),
            inactive_opacity: clamp_finite(
                self.inactive_opacity,
                0.0,
                1.0,
                defaults.inactive_opacity,
            ),
            show_dots: self.show_dots,
            show_instance_count: self.show_instance_count,
            launcher_position: self.launcher_position,
            launcher_icon: if self.launcher_icon.is_empty() {
                defaults.launcher_icon
            } else {
                self.launcher_icon
            },
            launcher_custom_image: self.launcher_custom_image.trim().to_owned(),
            launcher_custom_image_colorize: self.launcher_custom_image_colorize,
        }
    }
}

impl From<&DockConfig> for DockLayoutConfig {
    fn from(cfg: &DockConfig) -> Self {
        let defaults = Self::default();
        Self {
            position: cfg.position,
            icon_size: cfg.icon_size.max(16) as f32,
            main_axis_padding: cfg.main_axis_padding.max(0) as f32,
            cross_axis_padding: cfg.cross_axis_padding.max(0) as f32,
            item_spacing: cfg.item_spacing.max(0) as f32,
            background_opacity: clamp_finite(
                cfg.background_opacity,
                0.0,
                1.0,
                defaults.background_opacity,
            ),
            border_width: non_negative_finite(cfg.border_width, defaults.border_width),
            radius: cfg.radius.max(0) as f32,
            shadow: cfg.shadow,
            magnification: cfg.magnification,
            magnification_scale: clamp_finite(
                cfg.magnification_scale,
                1.0,
                2.5,
                defaults.magnification_scale,
            ),
            active_scale: clamp_finite(cfg.active_scale, 0.5, 1.5, defaults.active_scale),
            inactive_scale: clamp_finite(cfg.inactive_scale, 0.5, 1.5, defaults.inactive_scale),
            active_opacity: clamp_finite(cfg.active_opacity, 0.0, 1.0, defaults.active_opacity),
            inactive_opacity: clamp_finite(
                cfg.inactive_opacity,
                0.0,
                1.0,
                defaults.inactive_opacity,
            ),
            show_dots: cfg.show_dots,
            show_instance_count: cfg.show_instance_count,
            launcher_position: cfg.launcher_position,
            launcher_icon: if cfg.launcher_icon.is_empty() {
                "grid-dots".to_owned()
            } else {
                cfg.launcher_icon.clone()
            },
            launcher_custom_image: cfg.launcher_custom_image.trim().to_owned(),
            launcher_custom_image_colorize: cfg.launcher_custom_image_colorize,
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
        if self.pointer_main.is_finite() && self.start_main.is_finite() {
            let offset = self.pointer_main - self.start_main;
            if offset.is_finite() {
                return offset;
            }
        }
        0.0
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
    if !pointer_main.is_finite()
        || !item_center_main.is_finite()
        || !pitch.is_finite()
        || !max_scale.is_finite()
        || max_scale <= 1.0
        || pitch <= 0.0
    {
        return 1.0;
    }
    let influence = pitch * HOVER_FALLOFF_INFLUENCE;
    if !influence.is_finite() || influence <= 0.0 {
        return 1.0;
    }
    let distance = (pointer_main - item_center_main).abs();
    if !distance.is_finite() || distance >= influence {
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
        self.layout = layout.sanitized();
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
        let point = point.filter(|p| p.x.is_finite() && p.y.is_finite());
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
        self.drag = drag.filter(|d| d.start_main.is_finite() && d.pointer_main.is_finite());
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
        if !pointer.x.is_finite() || !pointer.y.is_finite() {
            return false;
        }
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
        let main = if vertical { pointer.y } else { pointer.x };
        if !main.is_finite() {
            return None;
        }
        let slot_count = self.slots().len();
        let (_, first_center) = self.rest_layout_geometry(slot_count);
        let pitch = self.item_pitch();
        let launcher_offset =
            usize::from(self.layout.launcher_position == DockLauncherPosition::Start);
        let drag = self.drag.as_mut()?;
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
        self.hits.clear();
        self.targets.clear();
        self.state.hovered = None;
        let pinned_count = self.pinned_count();
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.origin_index >= pinned_count || d.target_index >= pinned_count)
        {
            self.drag = None;
        }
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
            .rposition(|(rect, _)| contains(*rect, point));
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
        if !self.hits.is_empty() {
            return self.click_button(point, 3);
        }
        let target = self.root.hit_test(point)?;
        self.targets
            .iter()
            .find(|(id, _)| *id == target)
            .filter(|(_, app)| self.state.apps.iter().any(|existing| existing.id == *app))
            .map(|(_, app)| DockAction::ContextMenu(app.clone()))
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        let palette = Palette::from_theme_style(style);
        let mut list = DrawList::new();
        let had_hits = !self.hits.is_empty();
        let prev_hovered = self.state.hovered.and_then(|idx| {
            let (_, hovered_id) = self.hits.get(idx)?;
            let occurrence = self.hits[..idx]
                .iter()
                .filter(|(_, id)| id == hovered_id)
                .count();
            Some((hovered_id.clone(), occurrence))
        });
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

        let mut next_hovered = None;
        let mut seen_hovered_matches = 0usize;
        for (hit_idx, slot_idx) in order.into_iter().enumerate() {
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

            let hovered = if had_hits {
                if let Some((prev_id, target_occurrence)) = &prev_hovered {
                    if prev_id.as_str() == slot.id.as_str() {
                        let matched = seen_hovered_matches == *target_occurrence;
                        seen_hovered_matches += 1;
                        matched
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                self.state.hovered == Some(hit_idx)
            };
            if hovered && next_hovered.is_none() {
                next_hovered = Some(hit_idx);
                list.push_pill(tile, 10.0, palette.hover, None);
            }

            let icon_rect = Rect {
                x: tile.x + (tile.width - scaled_icon) * 0.5,
                y: tile.y + (tile.height - scaled_icon) * 0.5,
                width: scaled_icon,
                height: scaled_icon,
            };

            if slot.is_launcher {
                let custom_path = (!self.layout.launcher_custom_image.is_empty())
                    .then(|| kaze_config::expand_config_path(&self.layout.launcher_custom_image));
                if let Some(path) = custom_path.filter(|path| path.is_file()) {
                    let source = path.to_string_lossy().into_owned();
                    if self.layout.launcher_custom_image_colorize {
                        list.push(DrawCommand::TintedImage {
                            rect: icon_rect,
                            source,
                            tint: palette.on_surface,
                        });
                    } else {
                        list.push(DrawCommand::Image {
                            rect: icon_rect,
                            source,
                        });
                    }
                } else {
                    list.push(DrawCommand::Icon {
                        rect: icon_rect,
                        name: self.layout.launcher_icon.clone(),
                        color: palette.primary,
                    });
                }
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
        self.state.hovered = next_hovered;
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
    fn dock_shadow_requires_opt_in() {
        let has_shadow = |mut dock: Dock| {
            dock.draw_list(&style())
                .commands
                .iter()
                .any(|command| matches!(command, DrawCommand::Shadow { .. }))
        };
        let make_dock = || Dock::new(200, 56, DockState::default(), &style());
        assert!(!has_shadow(make_dock()));
        assert!(!has_shadow(make_dock().with_config(&DockConfig::default())));
        assert!(has_shadow(make_dock().with_config(&DockConfig {
            shadow: true,
            ..Default::default()
        })));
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

    #[test]
    fn dock_hover_topmost_reordered_draw_reconcile_and_right_click_stay_consistent() {
        let mut dock = Dock::new(
            260,
            60,
            DockState {
                apps: vec![
                    DockApp {
                        id: "app.a".into(),
                        title: "Alpha".into(),
                        running: true,
                        pinned: true,
                    },
                    DockApp {
                        id: "app.b".into(),
                        title: "Beta".into(),
                        running: true,
                        pinned: true,
                    },
                    DockApp {
                        id: "app.c".into(),
                        title: "Gamma".into(),
                        running: true,
                        pinned: false,
                    },
                ],
                ..DockState::default()
            },
            &style(),
        );

        let before_draw_pt = Point { x: 80.0, y: 30.0 };
        assert!(dock.right_click(before_draw_pt).is_some());

        let _ = dock.draw_list(&style());
        let a_rect = dock.hits[0].0;
        let b_rect = dock.hits[1].0;
        let a_center = Point {
            x: a_rect.x + a_rect.width * 0.5,
            y: a_rect.y + a_rect.height * 0.5,
        };
        let b_center = Point {
            x: b_rect.x + b_rect.width * 0.5,
            y: b_rect.y + b_rect.height * 0.5,
        };

        assert!(dock.begin_drag(0, a_center));
        dock.set_drag_state(Some(DockDragState {
            origin_index: 0,
            target_index: 0,
            start_main: a_center.x,
            pointer_main: b_center.x,
        }));
        let _ = dock.draw_list(&style());
        assert_eq!(dock.hits.last().map(|(_, id)| id.as_str()), Some("app.a"));

        assert!(dock.set_hover(b_center));
        assert_eq!(dock.hovered_title(), Some("Alpha"));
        assert_eq!(
            dock.click(b_center),
            Some(DockAction::Focus("app.a".into()))
        );

        let palette = Palette::from_theme_style(&style());
        let list = dock.draw_list(&style());
        assert_eq!(dock.hovered_title(), Some("Alpha"));
        let hover_rects: Vec<Rect> = list
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                DrawCommand::FillRect { rect, color, .. } if *color == palette.hover => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(hover_rects.len(), 1);
        assert_eq!(hover_rects[0], dock.hits[2].0);

        dock.root.actions.push(kaze_ui::input::Action {
            target: dock.targets[0].0 .0,
            name: "activate".into(),
        });
        assert_eq!(dock.right_click(Point { x: 1.0, y: 1.0 }), None);
        assert_eq!(
            dock.right_click(b_center),
            Some(DockAction::ContextMenu("app.a".into()))
        );

        dock.state.apps[0].pinned = false;
        dock.state.apps[1].pinned = false;
        dock.reconcile_apps(&[]);
        assert!(dock.hits.is_empty());
        assert_eq!(dock.state.hovered, None);
        assert!(dock.drag_state().is_none());
        assert_eq!(dock.right_click(before_draw_pt), None);

        let mut dup_dock = Dock::new(
            260,
            60,
            DockState {
                apps: vec![
                    DockApp {
                        id: "dup.app".into(),
                        title: "First".into(),
                        running: true,
                        pinned: true,
                    },
                    DockApp {
                        id: "dup.app".into(),
                        title: "Second".into(),
                        running: true,
                        pinned: true,
                    },
                ],
                ..DockState::default()
            },
            &style(),
        )
        .with_layout_config(DockLayoutConfig {
            launcher_position: DockLauncherPosition::Start,
            ..DockLayoutConfig::default()
        });
        let _ = dup_dock.draw_list(&style());
        let first_dup_rect = dup_dock.hits[1].0;
        let first_dup_center = Point {
            x: first_dup_rect.x + first_dup_rect.width * 0.5,
            y: first_dup_rect.y + first_dup_rect.height * 0.5,
        };
        assert!(dup_dock.set_hover(first_dup_center));
        assert_eq!(dup_dock.state.hovered, Some(1));
        let dup_list = dup_dock.draw_list(&style());
        assert_eq!(dup_dock.state.hovered, Some(1));
        let dup_hovers = dup_list
            .commands
            .iter()
            .filter(
                |cmd| matches!(cmd, DrawCommand::FillRect { color, .. } if *color == palette.hover),
            )
            .count();
        assert_eq!(dup_hovers, 1);

        let second_dup_rect = dup_dock.hits[2].0;
        let second_dup_center = Point {
            x: second_dup_rect.x + second_dup_rect.width * 0.5,
            y: second_dup_rect.y + second_dup_rect.height * 0.5,
        };
        assert!(dup_dock.begin_drag(0, first_dup_center));
        assert_eq!(dup_dock.update_drag(second_dup_center), Some(1));
        let _ = dup_dock.draw_list(&style());
        dup_dock.reconcile_apps(&[DockApp {
            id: "extra.app".into(),
            title: "Extra".into(),
            running: true,
            pinned: false,
        }]);
        assert!(dup_dock.drag_state().is_some());
        let _ = dup_dock.draw_list(&style());
        assert_eq!(
            dup_dock.hits.last().map(|(_, id)| id.as_str()),
            Some("dup.app")
        );
        assert_eq!(
            dup_dock.commit_drag(),
            Some(vec!["dup.app".into(), "dup.app".into()])
        );
    }

    #[test]
    fn dock_sanitizes_non_finite_config_magnification_pointer_and_drag_inputs() {
        assert_eq!(dock_magnification_scale(f32::NAN, 50.0, 40.0, 1.5), 1.0);
        assert_eq!(
            dock_magnification_scale(50.0, f32::INFINITY, 40.0, 1.5),
            1.0
        );
        assert_eq!(dock_magnification_scale(50.0, 50.0, f32::NAN, 1.5), 1.0);
        assert_eq!(dock_magnification_scale(50.0, 50.0, 40.0, f32::NAN), 1.0);
        assert_eq!(
            dock_magnification_scale(50.0, 50.0, 40.0, f32::INFINITY),
            1.0
        );

        let cfg = DockConfig {
            background_opacity: f32::NAN,
            border_width: f32::INFINITY,
            magnification_scale: f32::NAN,
            active_scale: f32::INFINITY,
            inactive_scale: f32::NAN,
            active_opacity: f32::NAN,
            inactive_opacity: f32::NEG_INFINITY,
            ..DockConfig::default()
        };
        let layout = DockLayoutConfig::from(&cfg);
        assert!(layout.background_opacity.is_finite());
        assert!(layout.border_width.is_finite() && layout.border_width >= 0.0);
        assert!(layout.magnification_scale.is_finite() && layout.magnification_scale >= 1.0);
        assert!(layout.active_scale.is_finite() && (0.5..=1.5).contains(&layout.active_scale));
        assert!(layout.inactive_scale.is_finite() && (0.5..=1.5).contains(&layout.inactive_scale));
        assert!(layout.active_opacity.is_finite() && (0.0..=1.0).contains(&layout.active_opacity));
        assert!(
            layout.inactive_opacity.is_finite() && (0.0..=1.0).contains(&layout.inactive_opacity)
        );

        let bad_drag = DockDragState {
            origin_index: 0,
            target_index: 0,
            start_main: f32::NAN,
            pointer_main: 10.0,
        };
        assert_eq!(bad_drag.visual_offset(), 0.0);

        let mut dock = Dock::new(
            240,
            60,
            DockState {
                apps: vec![
                    DockApp {
                        id: "app.one".into(),
                        title: "One".into(),
                        running: true,
                        pinned: true,
                    },
                    DockApp {
                        id: "app.two".into(),
                        title: "Two".into(),
                        running: true,
                        pinned: true,
                    },
                ],
                ..DockState::default()
            },
            &style(),
        );
        let _ = dock.draw_list(&style());

        assert!(!dock.set_pointer_pos(Some(Point {
            x: f32::NAN,
            y: 30.0,
        })));
        assert!(dock.pointer_pos.is_none());

        dock.set_drag_state(Some(bad_drag));
        assert!(dock.drag_state().is_none());

        assert!(!dock.begin_drag(
            0,
            Point {
                x: f32::NAN,
                y: 30.0
            }
        ));
        assert!(dock.begin_drag(0, Point { x: 100.0, y: 30.0 }));
        assert_eq!(
            dock.update_drag(Point {
                x: f32::NAN,
                y: 30.0
            }),
            None
        );
        assert_eq!(dock.drag_state().expect("drag").pointer_main, 100.0);
        assert_eq!(
            dock.update_drag(Point {
                x: f32::INFINITY,
                y: 30.0
            }),
            None
        );
        assert_eq!(dock.drag_state().expect("drag").pointer_main, 100.0);

        let direct_nan_dock = Dock::new(
            240,
            60,
            DockState {
                apps: vec![DockApp {
                    id: "app.nan".into(),
                    title: "NaN".into(),
                    running: true,
                    pinned: true,
                }],
                ..DockState::default()
            },
            &style(),
        )
        .with_layout_config(DockLayoutConfig {
            icon_size: f32::NAN,
            main_axis_padding: f32::INFINITY,
            cross_axis_padding: f32::NAN,
            item_spacing: f32::NAN,
            background_opacity: f32::NAN,
            border_width: f32::INFINITY,
            radius: f32::NAN,
            magnification: true,
            magnification_scale: f32::NAN,
            active_scale: f32::NAN,
            inactive_scale: f32::INFINITY,
            active_opacity: f32::NAN,
            inactive_opacity: f32::INFINITY,
            ..DockLayoutConfig::default()
        });
        let mut direct_nan_dock = direct_nan_dock;
        assert!(direct_nan_dock
            .item_scales()
            .iter()
            .all(|s| s.is_finite() && *s > 0.0));
        let nan_list = direct_nan_dock.draw_list(&style());
        for cmd in &nan_list.commands {
            if let DrawCommand::FillRect {
                rect,
                color,
                radius,
            } = cmd
            {
                assert!(rect.x.is_finite() && rect.y.is_finite());
                assert!(rect.width.is_finite() && rect.height.is_finite());
                assert!(color.a.is_finite() && (0.0..=1.0).contains(&color.a));
                assert!(radius.is_finite());
            }
        }
    }
}
