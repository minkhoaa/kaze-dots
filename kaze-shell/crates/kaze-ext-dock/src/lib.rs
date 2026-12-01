#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ControlState, ElevationLevel,
    ForegroundRole, TypeRole, HAIRLINE, TEXT_CONTRAST,
};
use kaze_core::{
    find_desktop_app_for_class, Anchor, AppState, BarPosition, Color, CornerRadii, DesktopApp,
    DirtyFlags, DockHideMode, EdgeInsets, HitTarget, IconKind, IpcResult, KazeExtension,
    KeyboardMode, Layer, OutputInfo, PaintCmd, PointerButton, Rect, ShellAction, ShellContext,
    Spring, SurfaceSpec, SystemEvent, TextAlign, WindowGeometry,
};
use kaze_ui::menu::{
    build_menu_surface, visible_row_cap, MenuAnchor, MenuBuildParams, MenuEntry, MenuNavState,
    MenuOutcome, MenuToggle,
};
use kaze_ui::primitives;
use std::collections::{BTreeSet, HashMap};

const DOCK_ICON_TRAVEL_MARGIN: f32 = 14.0;

const DOCK_REVEAL_TIMER_PREFIX: &str = "dock:reveal:";
const DOCK_HIDE_TIMER_PREFIX: &str = "dock:hide:";
const DOCK_TRIGGER_PREFIX: &str = "dock:trigger:";

#[derive(Debug, Clone)]
struct DockEntry {
    app_id: String,
    title: String,
    desktop: Option<DesktopApp>,
    window_addrs: Vec<String>,
    focused: bool,
    pinned: bool,
}

#[derive(Debug, Clone)]
struct DockMenuState {
    output_name: String,
    entry: DockEntry,
    nav: MenuNavState,
}

#[derive(Debug, Clone)]
struct DragState {
    surface_id: String,
    app_id: String,
    start_axis: f32,
    active: bool,
}

pub struct DockExtension {
    cached_specs: Vec<SurfaceSpec>,
    pointer_axis: HashMap<String, (f32, bool)>,
    mag_springs: HashMap<String, Spring>,
    focus_springs: HashMap<String, HashMap<String, Spring>>,
    revealed_outputs: BTreeSet<String>,
    pending_reveal: BTreeSet<String>,
    manually_hidden: bool,
    menu: Option<DockMenuState>,
    drag: Option<DragState>,
}

impl Default for DockExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl DockExtension {
    pub fn new() -> Self {
        Self {
            cached_specs: Vec::new(),
            pointer_axis: HashMap::new(),
            mag_springs: HashMap::new(),
            focus_springs: HashMap::new(),
            revealed_outputs: BTreeSet::new(),
            pending_reveal: BTreeSet::new(),
            manually_hidden: false,
            menu: None,
            drag: None,
        }
    }

    fn effective_hide_mode(state: &AppState) -> DockHideMode {
        if state.config.dock.smart_auto_hide && state.config.dock.hide_mode == DockHideMode::Never {
            DockHideMode::DodgeActive
        } else {
            state.config.dock.hide_mode
        }
    }

    fn should_hide_on_output(
        &self,
        state: &AppState,
        output: &OutputInfo,
        entries: &[DockEntry],
    ) -> bool {
        if self.revealed_outputs.contains(&output.name)
            || self
                .menu
                .as_ref()
                .is_some_and(|menu| menu.output_name == output.name)
        {
            return false;
        }
        let workspace = state.active_workspace_for_output(&output.name);
        let dock_rect = dock_screen_rect(state, output, entries.len());
        let overlaps = |w: &WindowGeometry| {
            (w.monitor.is_empty() || w.monitor == output.name)
                && (workspace <= 0 || w.workspace_id <= 0 || w.workspace_id == workspace)
                && (w.fullscreen || rects_overlap(dock_rect, window_rect(w)))
        };
        match Self::effective_hide_mode(state) {
            DockHideMode::Never => false,
            DockHideMode::Always => true,
            DockHideMode::DodgeActive => state.active_window().is_some_and(overlaps),
            DockHideMode::DodgeAny => state.windows.iter().any(overlaps),
        }
    }

    fn sync_springs(&mut self, state: &AppState, snap: bool) {
        self.mag_springs
            .retain(|name, _| state.outputs.contains_key(name));
        if !state.config.dock.enabled || self.manually_hidden || state.session_locked {
            return;
        }
        for output in state.outputs.values() {
            let mag_target = if self
                .pointer_axis
                .get(&output.name)
                .is_some_and(|(_, inside)| *inside)
            {
                1.0
            } else {
                0.0
            };
            let msp = self
                .mag_springs
                .entry(output.name.clone())
                .or_insert_with(|| Spring::unit_expressive(mag_target));
            if snap {
                msp.snap(mag_target);
            } else {
                msp.set_target(mag_target);
            }
        }
    }

    fn clear_hover(&mut self, output: &str, ctx: &mut ShellContext) {
        self.pointer_axis.remove(output);
        self.focus_springs.remove(output);
        for (prefix, set) in [
            (DOCK_REVEAL_TIMER_PREFIX, &mut self.pending_reveal),
            (DOCK_HIDE_TIMER_PREFIX, &mut self.revealed_outputs),
        ] {
            if set.remove(output) {
                ctx.push_action(ShellAction::CancelTimer {
                    id: format!("{prefix}{output}"),
                });
            }
        }
    }

    fn reset_hover(&mut self, ctx: &mut ShellContext) {
        for output in ctx.state.outputs.keys().cloned().collect::<Vec<_>>() {
            self.clear_hover(&output, ctx);
        }
        self.drag = None;
        self.menu = None;
    }

    fn rebuild(&mut self, state: &AppState) {
        self.cached_specs.clear();
        if !state.config.dock.enabled || self.manually_hidden || state.session_locked {
            self.focus_springs.clear();
            return;
        }
        let entries = build_dock_entries(state);
        if entries.is_empty() {
            self.focus_springs.clear();
            return;
        }

        for output in state.outputs.values() {
            if state.is_output_excluded(&output.name)
                || !state.matches_monitor(&output.name, &state.config.dock.monitor)
            {
                continue;
            }
            let mag_sp = self
                .mag_springs
                .get(&output.name)
                .copied()
                .unwrap_or_else(|| Spring::unit_expressive(0.0));
            let ptr = self.pointer_axis.get(&output.name).map(|&(axis, _)| axis);
            let hidden = self.should_hide_on_output(state, output, &entries);

            if hidden {
                // Wayland need not send Leave after the hovered panel is destroyed.
                self.pointer_axis.remove(&output.name);
                self.focus_springs.remove(&output.name);
                if let Some(spring) = self.mag_springs.get_mut(&output.name) {
                    spring.snap(0.0);
                }
            }
            if hidden || self.revealed_outputs.contains(&output.name) {
                self.cached_specs
                    .push(build_dock_trigger_strip(state, output, entries.len()));
            }
            if !hidden {
                let focus = self.focus_springs.entry(output.name.clone()).or_default();
                focus.retain(|id, _| entries.iter().any(|entry| &entry.app_id == id));
                for entry in &entries {
                    let target = if entry.focused { 1.0 } else { 0.0 };
                    focus
                        .entry(entry.app_id.clone())
                        .or_insert_with(|| Spring::unit_expressive(target))
                        .set_target(target);
                }
                let spec = self.build_dock_surface(state, output, &entries, ptr, mag_sp);
                self.cached_specs.push(spec);
            }
        }

        if let Some(ref menu) = self.menu {
            if let Some(output) = state.outputs.get(&menu.output_name) {
                self.cached_specs
                    .push(build_dock_menu_surface(state, output, menu));
            }
        }
    }

    fn apply_menu_outcome(&mut self, outcome: MenuOutcome, ctx: &mut ShellContext) -> DirtyFlags {
        match outcome {
            MenuOutcome::Ignored | MenuOutcome::OpenSubmenu(_) | MenuOutcome::Back => {
                DirtyFlags::NONE
            }
            MenuOutcome::Redraw => {
                self.rebuild(ctx.state);
                DirtyFlags::DOCK
            }
            MenuOutcome::Close => {
                if self.menu.take().is_some() {
                    self.rebuild(ctx.state);
                    DirtyFlags::DOCK
                } else {
                    DirtyFlags::NONE
                }
            }
            MenuOutcome::Activate(target_id) => {
                let dirty = handle_menu_click(&mut self.menu, &target_id, ctx);
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                dirty
            }
        }
    }

    fn build_dock_surface(
        &self,
        state: &AppState,
        output: &OutputInfo,
        entries: &[DockEntry],
        pointer_axis: Option<f32>,
        mag_sp: Spring,
    ) -> SurfaceSpec {
        let dock = &state.config.dock;
        let tokens = state.design.as_ref();
        let primary = tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Mark));
        let on_surface = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
        let icon_sz = dock.icon_size.max(24) as f32;
        let spacing = tokens.space.scale[4].0;
        let pad = tokens.space.scale[5].0;
        let max_mag = dock.magnification.clamp(1.0, 2.2);
        let mag_headroom = (icon_sz * (max_mag - 1.0)).ceil();
        let panel_h = icon_sz + pad * 2.0;
        let is_vertical = dock.position.is_vertical();
        let inner_space = (mag_headroom * 1.85 + 30.0).max(if is_vertical {
            134.0
        } else {
            DOCK_ICON_TRAVEL_MARGIN
        });
        let depth = panel_h + inner_space;
        let panel_len = dock_length(state, entries.len());
        let main_len = panel_len + 2 * DOCK_ICON_TRAVEL_MARGIN as u32;
        let (width, height) = if is_vertical {
            (depth.ceil() as u32, main_len)
        } else {
            (main_len, depth.ceil() as u32)
        };
        let anchor = match dock.position {
            BarPosition::Bottom => Anchor::BOTTOM,
            BarPosition::Top => Anchor::TOP,
            BarPosition::Left => Anchor::LEFT,
            BarPosition::Right => Anchor::RIGHT,
        };
        let edge_m = dock.margin_edge;
        let margin = match dock.position {
            BarPosition::Bottom => EdgeInsets {
                bottom: edge_m,
                ..EdgeInsets::default()
            },
            BarPosition::Top => EdgeInsets {
                top: edge_m,
                ..EdgeInsets::default()
            },
            BarPosition::Left => EdgeInsets {
                left: edge_m,
                ..EdgeInsets::default()
            },
            BarPosition::Right => EdgeInsets {
                right: edge_m,
                ..EdgeInsets::default()
            },
        };

        let mut commands = Vec::new();
        let mut hit_targets = Vec::new();
        let panel_rect = match dock.position {
            BarPosition::Bottom => Rect::new(
                DOCK_ICON_TRAVEL_MARGIN,
                height as f32 - panel_h,
                panel_len as f32,
                panel_h,
            ),
            BarPosition::Top => Rect::new(DOCK_ICON_TRAVEL_MARGIN, 0.0, panel_len as f32, panel_h),
            BarPosition::Left => Rect::new(0.0, DOCK_ICON_TRAVEL_MARGIN, panel_h, panel_len as f32),
            BarPosition::Right => Rect::new(
                width as f32 - panel_h,
                DOCK_ICON_TRAVEL_MARGIN,
                panel_h,
                panel_len as f32,
            ),
        };
        let blur_enabled = dock
            .compositor_blur
            .get(&output.name)
            .or_else(|| dock.compositor_blur.get(&state.monitor_id(&output.name)))
            .or_else(|| dock.compositor_blur.get("*"))
            .copied()
            .unwrap_or(true);
        let level = ElevationLevel::Level1;
        let opacity = if blur_enabled {
            dock.background_opacity
        } else {
            1.0
        };
        let translucent = primitives::panel_background(tokens, level, Some(opacity));
        let fill = if tokens.foreground_meets_contrast(on_surface, translucent, TEXT_CONTRAST) {
            translucent
        } else {
            primitives::panel_background(tokens, level, Some(1.0))
        };
        primitives::draw_panel_frame(
            &mut commands,
            tokens,
            panel_rect,
            dock.corner_radius.min(tokens.geometry.panel_radius.0),
            level,
            fill,
            true,
        );
        let focus = self.focus_springs.get(&output.name);

        let mag_radius = icon_sz * 2.4;
        let colorize = if dock.app_icon_colorize {
            Some(tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Fill)))
        } else {
            None
        };
        let saturation = dock.icon_saturation.clamp(0.0, 1.0);

        let mut tooltip = None;
        let mag = mag_sp.value.clamp(0.0, 1.0);
        for (idx, entry) in entries.iter().enumerate() {
            let center_axis = DOCK_ICON_TRAVEL_MARGIN
                + pad
                + mag_headroom * 0.25
                + idx as f32 * (icon_sz + spacing)
                + icon_sz * 0.5;
            let scale = if let Some(px) = pointer_axis {
                let d = (px - center_axis).abs();
                if d < (icon_sz + spacing) * 0.5 && mag > 0.02 {
                    tooltip = Some((entry.title.as_str(), center_axis));
                }
                if d < mag_radius && mag > 0.01 {
                    let bell = 0.5 * (1.0 + (std::f32::consts::PI * d / mag_radius).cos());
                    1.0 + (max_mag - 1.0) * bell * mag
                } else {
                    1.0
                }
            } else {
                1.0
            };
            let item_sz = icon_sz * scale;
            let lift = (scale - 1.0) * icon_sz * 0.85;
            let item_rect = match dock.position {
                BarPosition::Bottom => Rect::new(
                    center_axis - item_sz * 0.5,
                    height as f32 - pad - item_sz - lift,
                    item_sz,
                    item_sz,
                ),
                BarPosition::Top => {
                    Rect::new(center_axis - item_sz * 0.5, pad + lift, item_sz, item_sz)
                }
                BarPosition::Left => {
                    Rect::new(pad + lift, center_axis - item_sz * 0.5, item_sz, item_sz)
                }
                BarPosition::Right => Rect::new(
                    width as f32 - pad - item_sz - lift,
                    center_axis - item_sz * 0.5,
                    item_sz,
                    item_sz,
                ),
            };

            let icon_name = entry
                .desktop
                .as_ref()
                .map(|d| d.icon.trim())
                .filter(|s| !s.is_empty());

            if let Some(icon_name) = icon_name {
                commands.push(PaintCmd::ThemeIcon {
                    rect: item_rect,
                    name: icon_name.to_string(),
                    fallback_color: on_surface,
                    fallback_kind: None,
                    saturation,
                    colorize,
                    shadow: false,
                });
            } else {
                if entry.focused || tokens.high_contrast {
                    let fill = tokens.tonal_background(
                        BackgroundRole::Card,
                        ControlState {
                            selected: entry.focused,
                            ..ControlState::default()
                        },
                        AccentRole::Accent,
                    );
                    let edge = if entry.focused {
                        primary
                    } else {
                        tokens.color(ColorRole::Border(BorderRole::ControlEmphasis))
                    };
                    primitives::draw_frame(
                        &mut commands,
                        item_rect,
                        CornerRadii::uniform(tokens.geometry.card_radius.0),
                        fill,
                        edge,
                        HAIRLINE.0,
                        Color::TRANSPARENT,
                    );
                } else {
                    primitives::draw_tonal_card(
                        &mut commands,
                        tokens,
                        primitives::Control::new(item_rect, BackgroundRole::Panel),
                        tokens.geometry.card_radius.0,
                    );
                }
                let ch = entry
                    .title
                    .chars()
                    .find(|c| !c.is_whitespace())
                    .unwrap_or('A')
                    .to_ascii_uppercase();
                primitives::draw_text(
                    &mut commands,
                    tokens,
                    item_rect,
                    ch.to_string(),
                    on_surface,
                    TypeRole::TitleMd,
                    TextAlign::Center,
                    1,
                );
            }

            if !entry.window_addrs.is_empty() {
                let t = focus
                    .and_then(|springs| springs.get(&entry.app_id))
                    .map_or(0.0, |spring| spring.value.clamp(0.0, 1.0));
                let size = 4.0 + 10.0 * t;
                let along = center_axis - size * 0.5;
                let rect = match dock.position {
                    BarPosition::Bottom => Rect::new(along, height as f32 - 6.5, size, 3.0),
                    BarPosition::Top => Rect::new(along, 3.5, size, 3.0),
                    BarPosition::Left => Rect::new(3.5, along, 3.0, size),
                    BarPosition::Right => Rect::new(width as f32 - 6.5, along, 3.0, size),
                };
                primitives::draw_status_dot(
                    &mut commands,
                    tokens,
                    rect,
                    BackgroundRole::Popover,
                    if entry.focused {
                        AccentRole::Accent
                    } else {
                        AccentRole::Info
                    },
                );
            }

            // The pointer stays over the same logical slot while the icon lifts out of it.
            let cell = icon_sz + spacing;
            let along = center_axis - cell * 0.5;
            let rect = if is_vertical {
                Rect::new(panel_rect.x, along, panel_rect.w, cell)
            } else {
                Rect::new(along, panel_rect.y, cell, panel_rect.h)
            };
            hit_targets.push(HitTarget {
                rect,
                id: format!("dock:item:{}", entry.app_id),
            });
        }

        if let Some((title, axis)) = tooltip {
            let tip_w = if is_vertical {
                116.0
            } else {
                (width as f32 - 4.0).min(148.0)
            };
            let tip_h = 24.0;
            let rect = match dock.position {
                BarPosition::Bottom => Rect::new(
                    (axis - tip_w * 0.5).clamp(2.0, width as f32 - tip_w - 2.0),
                    2.0,
                    tip_w,
                    tip_h,
                ),
                BarPosition::Top => Rect::new(
                    (axis - tip_w * 0.5).clamp(2.0, width as f32 - tip_w - 2.0),
                    height as f32 - tip_h - 2.0,
                    tip_w,
                    tip_h,
                ),
                BarPosition::Left => Rect::new(
                    width as f32 - tip_w - 2.0,
                    (axis - tip_h * 0.5).clamp(2.0, height as f32 - tip_h - 2.0),
                    tip_w,
                    tip_h,
                ),
                BarPosition::Right => Rect::new(
                    2.0,
                    (axis - tip_h * 0.5).clamp(2.0, height as f32 - tip_h - 2.0),
                    tip_w,
                    tip_h,
                ),
            };
            primitives::draw_tooltip(&mut commands, tokens, rect, title);
        }

        let exclusive_zone = if Self::effective_hide_mode(state) == DockHideMode::Never {
            panel_h.round() as i32
        } else {
            -1
        };

        let namespace = if blur_enabled {
            format!("kaze-dock-{}", output.name)
        } else {
            format!("kaze-dock-noblur-{}", output.name)
        };

        SurfaceSpec {
            id: format!("dock:{}", output.name),
            namespace,
            output: Some(output.name.clone()),
            layer: if self.revealed_outputs.contains(&output.name) {
                Layer::Overlay
            } else {
                Layer::Top
            },
            keyboard_interactivity: KeyboardMode::None,
            anchor,
            exclusive_zone,
            width,
            height,
            margin,
            corner_radius: 0.0,
            background: Color::TRANSPARENT,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            commands,
            hit_targets,
            animating: !mag_sp.is_settled()
                || focus.is_some_and(|springs| springs.values().any(|s| !s.is_settled())),
            input_regions: Some(vec![panel_rect]),
            ime_cursor_rect: None,
            track_pointer_motion: true,
        }
    }
}

impl KazeExtension for DockExtension {
    fn id(&self) -> &'static str {
        "dock"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        self.sync_springs(ctx.state, true);
        self.rebuild(ctx.state);
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::OutputAdded(_)
            | SystemEvent::OutputUpdated(_)
            | SystemEvent::OutputRemoved { .. }
            | SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::ApplicationsChanged => {
                if let SystemEvent::OutputRemoved { name } = event {
                    self.clear_hover(name, ctx);
                } else if matches!(event, SystemEvent::ConfigReloaded) {
                    self.reset_hover(ctx);
                }
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                DirtyFlags::DOCK | DirtyFlags::LAYOUT
            }
            SystemEvent::WindowsUpdated { .. }
            | SystemEvent::CompositorSynced { .. }
            | SystemEvent::WorkspaceChanged { .. }
            | SystemEvent::FocusedMonitorChanged { .. }
            | SystemEvent::SessionLockRequested
            | SystemEvent::SessionUnlockRequested
            | SystemEvent::LockWorkerCommitted
            | SystemEvent::LockWorkerExited => {
                if ctx.state.session_locked
                    || matches!(
                        event,
                        SystemEvent::SessionLockRequested | SystemEvent::LockWorkerCommitted
                    )
                {
                    self.reset_hover(ctx);
                }
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::DOCK
            }
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } => {
                let Some(out) = surface_id.strip_prefix("dock:") else {
                    return DirtyFlags::NONE;
                };
                let mut changed = false;
                if let Some(sp) = self.mag_springs.get_mut(out) {
                    if !sp.is_settled() {
                        sp.step(*dt_secs);
                        changed = true;
                    }
                }
                if let Some(springs) = self.focus_springs.get_mut(out) {
                    for spring in springs.values_mut().filter(|spring| !spring.is_settled()) {
                        spring.step(*dt_secs);
                        changed = true;
                    }
                }
                if self
                    .mag_springs
                    .get(out)
                    .is_some_and(|sp| sp.is_settled() && sp.value == 0.0)
                {
                    self.pointer_axis.remove(out);
                }
                if changed {
                    self.rebuild(ctx.state);
                    DirtyFlags::DOCK
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y } => {
                if let Some(out) = surface_id.strip_prefix(DOCK_TRIGGER_PREFIX) {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: format!("{DOCK_HIDE_TIMER_PREFIX}{out}"),
                    });
                    if !self.revealed_outputs.contains(out)
                        && self.pending_reveal.insert(out.to_string())
                    {
                        ctx.push_action(ShellAction::ScheduleTimer {
                            id: format!("{DOCK_REVEAL_TIMER_PREFIX}{out}"),
                            after_ms: ctx.state.config.dock.reveal_delay_ms,
                        });
                    }
                    return DirtyFlags::NONE;
                }
                if surface_id == "dock:menu" {
                    let hit = self
                        .cached_specs
                        .iter()
                        .find(|s| s.id == "dock:menu")
                        .and_then(|s| s.hit_targets.iter().find(|h| h.rect.contains(*x, *y)))
                        .map(|h| h.id.clone());
                    let changed = self
                        .menu
                        .as_mut()
                        .is_some_and(|menu| menu.nav.hover_at(hit.as_deref()));
                    if changed {
                        self.rebuild(ctx.state);
                        return DirtyFlags::DOCK;
                    }
                    return DirtyFlags::NONE;
                }
                let Some(out) = surface_id
                    .strip_prefix("dock:")
                    .filter(|out| *out != "menu")
                else {
                    return DirtyFlags::NONE;
                };
                if self.revealed_outputs.contains(out) {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: format!("{DOCK_HIDE_TIMER_PREFIX}{out}"),
                    });
                }
                let axis = if ctx.state.config.dock.position.is_vertical() {
                    *y
                } else {
                    *x
                };
                self.pointer_axis.insert(out.to_string(), (axis, true));
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::DOCK
            }
            SystemEvent::PointerLeave { surface_id } => {
                if surface_id == "dock:menu" {
                    let changed = self
                        .menu
                        .as_mut()
                        .is_some_and(|menu| menu.nav.clear_hover());
                    if changed {
                        self.rebuild(ctx.state);
                        return DirtyFlags::DOCK;
                    }
                    return DirtyFlags::NONE;
                }
                let Some(out) = surface_id
                    .strip_prefix(DOCK_TRIGGER_PREFIX)
                    .or_else(|| surface_id.strip_prefix("dock:"))
                    .filter(|out| *out != "menu")
                else {
                    return DirtyFlags::NONE;
                };
                if let Some((_, inside)) = self.pointer_axis.get_mut(out) {
                    *inside = false;
                }
                if self.pending_reveal.remove(out) {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: format!("{DOCK_REVEAL_TIMER_PREFIX}{out}"),
                    });
                }
                if self.revealed_outputs.contains(out) {
                    // Keep the dock open while the pointer crosses from the strip to the panel.
                    ctx.push_action(ShellAction::ScheduleTimer {
                        id: format!("{DOCK_HIDE_TIMER_PREFIX}{out}"),
                        after_ms: 120,
                    });
                }
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::DOCK
            }
            SystemEvent::TimerFired { id } => {
                let changed = if let Some(out) = id.strip_prefix(DOCK_REVEAL_TIMER_PREFIX) {
                    self.pending_reveal.remove(out)
                        && !self.manually_hidden
                        && !ctx.state.session_locked
                        && self
                            .cached_specs
                            .iter()
                            .any(|spec| spec.id.strip_prefix(DOCK_TRIGGER_PREFIX) == Some(out))
                        && self.revealed_outputs.insert(out.to_string())
                } else if let Some(out) = id.strip_prefix(DOCK_HIDE_TIMER_PREFIX) {
                    self.revealed_outputs.remove(out)
                } else {
                    false
                };
                if changed {
                    self.sync_springs(ctx.state, false);
                    self.rebuild(ctx.state);
                    DirtyFlags::DOCK
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerClickAt {
                surface_id,
                target_id,
                button,
                x,
                y,
            } => {
                if surface_id == "dock:menu" {
                    return DirtyFlags::NONE;
                }
                if surface_id.starts_with("dock:") && *button == PointerButton::Left {
                    if let Some(app_id) = target_id.strip_prefix("dock:item:") {
                        let axis = if ctx.state.config.dock.position.is_vertical() {
                            *y
                        } else {
                            *x
                        };
                        self.drag = Some(DragState {
                            surface_id: surface_id.clone(),
                            app_id: app_id.to_string(),
                            start_axis: axis,
                            active: false,
                        });
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerDrag {
                surface_id, x, y, ..
            } => {
                let Some(ref mut drag) = self.drag else {
                    return DirtyFlags::NONE;
                };
                if drag.surface_id != *surface_id {
                    return DirtyFlags::NONE;
                }
                let axis = if ctx.state.config.dock.position.is_vertical() {
                    *y
                } else {
                    *x
                };
                if !drag.active && (axis - drag.start_axis).abs() > 8.0 {
                    drag.active = true;
                }
                if drag.active {
                    let dragged_id = drag.app_id.clone();
                    if let Some(target_idx) = find_pin_drop_index(
                        ctx.state,
                        axis,
                        ctx.state.config.dock.pinned_apps.len(),
                    ) {
                        if let Some(cur_idx) = ctx
                            .state
                            .config
                            .dock
                            .pinned_apps
                            .iter()
                            .position(|p| p == &dragged_id)
                        {
                            if cur_idx != target_idx {
                                let item = ctx.state.config.dock.pinned_apps.remove(cur_idx);
                                ctx.state.config.dock.pinned_apps.insert(
                                    target_idx.min(ctx.state.config.dock.pinned_apps.len()),
                                    item,
                                );
                                self.rebuild(ctx.state);
                                return DirtyFlags::DOCK;
                            }
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerRelease { surface_id, .. } => {
                let Some(drag) = self.drag.take() else {
                    return DirtyFlags::NONE;
                };
                if drag.surface_id == *surface_id {
                    if drag.active {
                        persist_pinned_apps(ctx);
                        return DirtyFlags::DOCK;
                    }
                    activate_or_launch_dock_app(ctx, &drag.app_id);
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } => {
                if surface_id == "dock:menu" {
                    let Some(entries) = self
                        .menu
                        .as_ref()
                        .map(|menu| dock_menu_entries(ctx.state, menu))
                    else {
                        return DirtyFlags::NONE;
                    };
                    let outcome = self
                        .menu
                        .as_mut()
                        .map(|menu| menu.nav.handle_click(target_id, *button, &entries, false))
                        .unwrap_or(MenuOutcome::Ignored);
                    return self.apply_menu_outcome(outcome, ctx);
                }
                let Some(out) = surface_id.strip_prefix("dock:") else {
                    return DirtyFlags::NONE;
                };
                if let Some(app_id) = target_id.strip_prefix("dock:item:") {
                    let entries = build_dock_entries(ctx.state);
                    let Some(entry) = entries.into_iter().find(|e| e.app_id == app_id) else {
                        return DirtyFlags::NONE;
                    };
                    match button {
                        PointerButton::Left => {}
                        PointerButton::Middle => {
                            if let Some(ref d) = entry.desktop {
                                if let Some((program, args)) = d.build_command() {
                                    ctx.push_action(ShellAction::SpawnDetachedApp {
                                        program,
                                        args,
                                    });
                                }
                            }
                        }
                        PointerButton::Right => {
                            let same = self
                                .menu
                                .as_ref()
                                .is_some_and(|m| m.entry.app_id == entry.app_id);
                            self.menu = if same {
                                None
                            } else {
                                Some(DockMenuState {
                                    output_name: out.to_string(),
                                    entry,
                                    nav: MenuNavState::default(),
                                })
                            };
                            self.rebuild(ctx.state);
                            return DirtyFlags::DOCK;
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerScroll {
                surface_id,
                delta_y,
                ..
            } if surface_id == "dock:menu" => {
                let Some((entries, out_h)) = self.menu.as_ref().map(|menu| {
                    let out_h = ctx
                        .state
                        .outputs
                        .get(&menu.output_name)
                        .map(|o| o.height.max(0) as u32)
                        .unwrap_or(1080);
                    (dock_menu_entries(ctx.state, menu), out_h)
                }) else {
                    return DirtyFlags::NONE;
                };
                let cap = visible_row_cap(ctx.state.design.as_ref(), out_h, false);
                let changed = self
                    .menu
                    .as_mut()
                    .is_some_and(|menu| menu.nav.scroll_by(*delta_y, &entries, cap));
                if changed {
                    self.rebuild(ctx.state);
                    DirtyFlags::DOCK
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == "dock:menu" => {
                let Some((entries, out_h)) = self.menu.as_ref().map(|menu| {
                    let out_h = ctx
                        .state
                        .outputs
                        .get(&menu.output_name)
                        .map(|o| o.height.max(0) as u32)
                        .unwrap_or(1080);
                    (dock_menu_entries(ctx.state, menu), out_h)
                }) else {
                    return DirtyFlags::NONE;
                };
                let cap = visible_row_cap(ctx.state.design.as_ref(), out_h, false);
                let outcome = self
                    .menu
                    .as_mut()
                    .map(|menu| menu.nav.handle_key(key, &entries, false, cap))
                    .unwrap_or(MenuOutcome::Ignored);
                self.apply_menu_outcome(outcome, ctx)
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == "dock:menu" =>
            {
                if self.menu.take().is_some() {
                    self.rebuild(ctx.state);
                    return DirtyFlags::DOCK;
                }
                DirtyFlags::NONE
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "dock-toggle" => {
                self.manually_hidden = !self.manually_hidden;
                self.reset_hover(ctx);
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: if self.manually_hidden {
                        "dock hidden".into()
                    } else {
                        "dock shown".into()
                    },
                    dirty: DirtyFlags::DOCK | DirtyFlags::LAYOUT,
                }
            }
            "dock-show" => {
                self.manually_hidden = false;
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: "dock shown".into(),
                    dirty: DirtyFlags::DOCK | DirtyFlags::LAYOUT,
                }
            }
            "dock-hide" => {
                self.manually_hidden = true;
                self.reset_hover(ctx);
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: "dock hidden".into(),
                    dirty: DirtyFlags::DOCK | DirtyFlags::LAYOUT,
                }
            }
            "dock-pin" => {
                let Some(app_id) = args.first().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: dock-pin <app.desktop>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                if !ctx
                    .state
                    .config
                    .dock
                    .pinned_apps
                    .iter()
                    .any(|p| p == app_id)
                {
                    ctx.state.config.dock.pinned_apps.push(app_id.to_string());
                    persist_pinned_apps(ctx);
                }
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: format!("pinned {app_id}"),
                    dirty: DirtyFlags::DOCK,
                }
            }
            "dock-unpin" => {
                let Some(app_id) = args.first().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: dock-unpin <app.desktop>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                ctx.state.config.dock.pinned_apps.retain(|p| p != app_id);
                persist_pinned_apps(ctx);
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: format!("unpinned {app_id}"),
                    dirty: DirtyFlags::DOCK,
                }
            }
            "dock-reorder" => {
                let Some(from_idx) = args.first().and_then(|s| s.parse::<usize>().ok()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: dock-reorder <from> <to>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                let Some(to_idx) = args.get(1).and_then(|s| s.parse::<usize>().ok()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: dock-reorder <from> <to>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                let pins = &mut ctx.state.config.dock.pinned_apps;
                if from_idx < pins.len() && to_idx < pins.len() {
                    let item = pins.remove(from_idx);
                    pins.insert(to_idx, item);
                    persist_pinned_apps(ctx);
                    self.rebuild(ctx.state);
                }
                IpcResult::Handled {
                    ok: true,
                    message: format!("reordered dock {from_idx} -> {to_idx}"),
                    dirty: DirtyFlags::DOCK,
                }
            }
            "dock-menu-open" => {
                let app_id = args.first().map(String::as_str).unwrap_or_default();
                let entries = build_dock_entries(ctx.state);
                if let Some(entry) = entries.into_iter().find(|e| e.app_id == app_id) {
                    if let Some(out) = ctx
                        .state
                        .outputs
                        .keys()
                        .find(|o| !ctx.state.is_output_excluded(o))
                        .cloned()
                    {
                        self.menu = Some(DockMenuState {
                            output_name: out,
                            entry,
                            nav: MenuNavState::default(),
                        });
                        self.rebuild(ctx.state);
                        return IpcResult::Handled {
                            ok: true,
                            message: format!("opened dock menu for {app_id}"),
                            dirty: DirtyFlags::DOCK,
                        };
                    }
                }
                IpcResult::Handled {
                    ok: false,
                    message: format!("dock app '{app_id}' not found"),
                    dirty: DirtyFlags::NONE,
                }
            }
            "dock-menu-close" => {
                self.menu = None;
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: "closed dock menu".into(),
                    dirty: DirtyFlags::DOCK,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_specs.clone()
    }
}

fn activate_or_launch_dock_app(ctx: &mut ShellContext, app_id: &str) {
    let entries = build_dock_entries(ctx.state);
    let Some(entry) = entries.into_iter().find(|e| e.app_id == app_id) else {
        return;
    };
    if ctx.state.capabilities.window_focus && !entry.window_addrs.is_empty() {
        let next_addr = match ctx.state.active_window_address.as_deref() {
            Some(cur) => {
                if let Some(pos) = entry.window_addrs.iter().position(|a| a == cur) {
                    &entry.window_addrs[(pos + 1) % entry.window_addrs.len()]
                } else {
                    &entry.window_addrs[0]
                }
            }
            None => &entry.window_addrs[0],
        };
        ctx.push_action(ShellAction::Wm(kaze_core::compositor::WmAction::Focus(
            next_addr.clone(),
        )));
    } else if let Some(ref d) = entry.desktop {
        if let Some((program, args)) = d.build_command() {
            ctx.push_action(ShellAction::SpawnDetachedApp { program, args });
        }
    }
}

fn persist_pinned_apps(ctx: &mut ShellContext) {
    let encoded = ctx
        .state
        .config
        .dock
        .pinned_apps
        .iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    ctx.push_action(ShellAction::PersistSetting {
        key: "dock.pinned_apps".to_string(),
        value_toml: format!("[{encoded}]"),
    });
}

fn find_pin_drop_index(state: &AppState, axis: f32, pin_count: usize) -> Option<usize> {
    if pin_count == 0 {
        return None;
    }
    let icon_sz = state.config.dock.icon_size.max(24) as f32;
    let step = icon_sz + 8.0;
    let max_mag = state.config.dock.magnification.clamp(1.0, 2.2);
    let pad = DOCK_ICON_TRAVEL_MARGIN + 10.0 + (icon_sz * (max_mag - 1.0)).ceil() * 0.25;
    let idx = ((axis - pad) / step).floor().max(0.0) as usize;
    Some(idx.min(pin_count - 1))
}

fn handle_menu_click(
    menu_slot: &mut Option<DockMenuState>,
    target_id: &str,
    ctx: &mut ShellContext,
) -> DirtyFlags {
    let Some(menu) = menu_slot.take() else {
        return DirtyFlags::NONE;
    };
    if target_id == "dockmenu:pin" {
        if menu.entry.pinned {
            ctx.state
                .config
                .dock
                .pinned_apps
                .retain(|p| p != &menu.entry.app_id);
        } else if !ctx
            .state
            .config
            .dock
            .pinned_apps
            .iter()
            .any(|p| p == &menu.entry.app_id)
        {
            ctx.state
                .config
                .dock
                .pinned_apps
                .push(menu.entry.app_id.clone());
        }
        persist_pinned_apps(ctx);
    } else if target_id == "dockmenu:new" {
        if let Some(ref d) = menu.entry.desktop {
            if let Some((program, args)) = d.build_command() {
                ctx.push_action(ShellAction::SpawnDetachedApp { program, args });
            }
        }
    } else if target_id == "dockmenu:close" {
        for addr in &menu.entry.window_addrs {
            ctx.push_action(ShellAction::Wm(kaze_core::compositor::WmAction::Close(
                addr.clone(),
            )));
        }
    } else if let Some(act_id) = target_id.strip_prefix("dockmenu:act:") {
        if let Some(ref d) = menu.entry.desktop {
            if let Some((program, args)) = d.build_action_command(act_id) {
                ctx.push_action(ShellAction::SpawnDetachedApp { program, args });
            }
        }
    }
    DirtyFlags::DOCK
}

fn build_dock_entries(state: &AppState) -> Vec<DockEntry> {
    let active_addr = state.active_window_address.as_deref();
    let mut entries: Vec<DockEntry> = Vec::new();
    let mut index_by_id: HashMap<String, usize> = HashMap::new();

    for pin in &state.config.dock.pinned_apps {
        let desktop = state
            .desktop_apps
            .iter()
            .find(|d| d.id == *pin || d.id.trim_end_matches(".desktop") == pin)
            .cloned();
        let title = desktop.as_ref().map_or_else(
            || pin.trim_end_matches(".desktop").to_string(),
            |d| d.name.clone(),
        );
        let idx = entries.len();
        index_by_id.insert(pin.clone(), idx);
        entries.push(DockEntry {
            app_id: pin.clone(),
            title,
            desktop,
            window_addrs: Vec::new(),
            focused: false,
            pinned: true,
        });
    }

    for win in &state.windows {
        let cls = if win.class.is_empty() {
            &win.initial_class
        } else {
            &win.class
        };
        let desktop = find_desktop_app_for_class(&state.desktop_apps, cls).cloned();
        let app_id = desktop
            .as_ref()
            .map_or_else(|| cls.to_ascii_lowercase(), |d| d.id.clone());
        let is_focused = win.focused || active_addr == Some(win.address.as_str());
        if let Some(&idx) = index_by_id.get(&app_id) {
            entries[idx].window_addrs.push(win.address.clone());
            entries[idx].focused |= is_focused;
        } else {
            let idx = entries.len();
            index_by_id.insert(app_id.clone(), idx);
            let title = desktop
                .as_ref()
                .map_or_else(|| cls.to_string(), |d| d.name.clone());
            entries.push(DockEntry {
                app_id,
                title,
                desktop,
                window_addrs: vec![win.address.clone()],
                focused: is_focused,
                pinned: false,
            });
        }
    }

    entries
}

fn dock_length(state: &AppState, count: usize) -> u32 {
    let icon = state.config.dock.icon_size.max(24) as f32;
    let headroom = (icon * (state.config.dock.magnification.clamp(1.0, 2.2) - 1.0)).ceil();
    (20.0 + count as f32 * icon + count.saturating_sub(1) as f32 * 8.0 + headroom * 0.5).ceil()
        as u32
}

fn dock_screen_rect(state: &AppState, output: &OutputInfo, count: usize) -> Rect {
    let dock = &state.config.dock;
    let depth = dock.icon_size.max(24) as f32 + 20.0;
    let len = dock_length(state, count) as f32;
    let ow = output.width as f32;
    let oh = output.height as f32;
    let x = output.x as f32;
    let y = output.y as f32;
    let margin = dock.margin_edge as f32;
    match dock.position {
        BarPosition::Bottom => Rect::new(x + (ow - len) * 0.5, y + oh - depth - margin, len, depth),
        BarPosition::Top => Rect::new(x + (ow - len) * 0.5, y + margin, len, depth),
        BarPosition::Left => Rect::new(x + margin, y + (oh - len) * 0.5, depth, len),
        BarPosition::Right => Rect::new(x + ow - depth - margin, y + (oh - len) * 0.5, depth, len),
    }
}

fn window_rect(w: &WindowGeometry) -> Rect {
    Rect::new(w.x as f32, w.y as f32, w.w.max(0) as f32, w.h.max(0) as f32)
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
}

fn build_dock_trigger_strip(state: &AppState, output: &OutputInfo, count: usize) -> SurfaceSpec {
    let length = dock_length(state, count);
    let depth = state.config.dock.margin_edge.clamp(0, 128) as u32 + 2;
    let (anchor, width, height) = match state.config.dock.position {
        BarPosition::Bottom => (Anchor::BOTTOM, length, depth),
        BarPosition::Top => (Anchor::TOP, length, depth),
        BarPosition::Left => (Anchor::LEFT, depth, length),
        BarPosition::Right => (Anchor::RIGHT, depth, length),
    };
    SurfaceSpec {
        id: format!("{DOCK_TRIGGER_PREFIX}{}", output.name),
        namespace: format!("kaze-edge-trigger-{}", output.name),
        output: Some(output.name.clone()),
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::None,
        anchor,
        exclusive_zone: -1,
        width,
        height,
        margin: EdgeInsets::default(),
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands: Vec::new(),
        hit_targets: Vec::new(),
        animating: false,
        input_regions: Some(vec![Rect::new(0.0, 0.0, width as f32, height as f32)]),
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

fn dock_menu_entries(state: &AppState, menu: &DockMenuState) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if let Some(ref d) = menu.entry.desktop {
        for act in d.actions.iter().take(4) {
            entries.push(MenuEntry::Action {
                id: format!("dockmenu:act:{}", act.id),
                label: act.name.clone(),
                icon: None,
                shortcut: None,
                toggle: MenuToggle::None,
                danger: false,
                enabled: true,
                has_submenu: false,
            });
        }
    }
    entries.push(MenuEntry::Action {
        id: "dockmenu:new".into(),
        label: "New Window".into(),
        icon: Some(IconKind::Plus),
        shortcut: None,
        toggle: MenuToggle::None,
        danger: false,
        enabled: true,
        has_submenu: false,
    });
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Action {
        id: "dockmenu:pin".into(),
        label: if menu.entry.pinned {
            "Unpin from Dock".into()
        } else {
            "Pin to Dock".into()
        },
        icon: Some(IconKind::Pin),
        shortcut: None,
        toggle: MenuToggle::Check(menu.entry.pinned),
        danger: false,
        enabled: true,
        has_submenu: false,
    });
    if state.capabilities.window_close && !menu.entry.window_addrs.is_empty() {
        let label = if menu.entry.window_addrs.len() > 1 {
            format!("Close All ({})", menu.entry.window_addrs.len())
        } else {
            "Close Window".into()
        };
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Action {
            id: "dockmenu:close".into(),
            label,
            icon: Some(IconKind::Close),
            shortcut: None,
            toggle: MenuToggle::None,
            danger: true,
            enabled: true,
            has_submenu: false,
        });
    }
    entries
}

fn build_dock_menu_surface(
    state: &AppState,
    output: &OutputInfo,
    menu: &DockMenuState,
) -> SurfaceSpec {
    let tokens = state.design.as_ref();
    let menu_entries = dock_menu_entries(state, menu);

    let dock = &state.config.dock;
    let icon_sz = dock.icon_size.max(24) as f32;
    let dock_pad = tokens.space.scale[5].0;
    let dock_spacing = tokens.space.scale[4].0;
    let dock_depth = (icon_sz + dock_pad * 2.0).ceil() as i32;

    let dock_entries = build_dock_entries(state);
    let max_mag = dock.magnification.clamp(1.0, 2.2);
    let mag_headroom = (icon_sz * (max_mag - 1.0)).ceil();
    let panel_len = dock_length(state, dock_entries.len()) as f32;
    let is_vertical = dock.position.is_vertical();
    let output_span = if is_vertical {
        output.height
    } else {
        output.width
    };
    let icon_center = dock_entries
        .iter()
        .position(|e| e.app_id == menu.entry.app_id)
        .filter(|_| output_span > 0)
        .map(|idx| {
            let center_in_panel = dock_pad
                + mag_headroom * 0.25
                + idx as f32 * (icon_sz + dock_spacing)
                + icon_sz * 0.5;
            ((output_span as f32 - panel_len) * 0.5 + center_in_panel).round() as i32
        });

    build_menu_surface(
        state,
        MenuBuildParams {
            id: "dock:menu",
            namespace: "kaze-dock-menu",
            output_name: Some(output.name.clone()),
            output_height: output.height.max(0) as u32,
            entries: &menu_entries,
            header_back: None,
            nav: &menu.nav,
            anchor: MenuAnchor::Dock {
                position: dock.position,
                depth: dock_depth,
                margin_edge: dock.margin_edge,
                icon_center,
                output_span,
            },
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, DesktopAction};

    fn virtual_out(name: &str) -> OutputInfo {
        OutputInfo {
            name: name.into(),
            width: 1920,
            height: 1080,
            scale: 1,
            ..OutputInfo::default()
        }
    }

    #[test]
    fn dock_panel_uses_profile_radius_and_preserves_explicit_smaller_radius() {
        use kaze_core::LayoutPreset;

        for (preset, override_radius, radius) in [
            (LayoutPreset::Island, None, 24.0),
            (LayoutPreset::Island, Some(16.0), 16.0),
            (LayoutPreset::Zentui, None, 16.0),
            (LayoutPreset::Swiss, None, 0.0),
        ] {
            let mut cfg = Config::default();
            cfg.layout.preset = preset;
            cfg.dock.enabled = true;
            cfg.dock.pinned_apps = vec!["foot.desktop".into()];
            if let Some(value) = override_radius {
                cfg.dock.corner_radius = value;
            }
            let mut state = AppState::new(cfg);
            state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
            let mut ext = DockExtension::new();
            ext.on_init(&mut ShellContext::new(&mut state));
            let spec = &ext.surfaces()[0];
            let PaintCmd::Design(kaze_core::surface::DesignPaint::Frame { radii, .. }) =
                &spec.commands[0]
            else {
                panic!("expected dock panel frame");
            };
            assert_eq!(*radii, CornerRadii::uniform(radius));
        }
    }

    #[test]
    fn tooltip_and_magnification_ease_out_without_expanding_the_input_region() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["foot.desktop".into()];
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        let mut ext = DockExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        let spec = &ext.surfaces()[0];
        let hit = spec.hit_targets[0].rect;
        let regions = spec.input_regions.clone();
        let surface_id = spec.id.clone();
        ext.on_event(
            &SystemEvent::PointerEnter {
                surface_id: surface_id.clone(),
                x: hit.x + hit.w * 0.5,
                y: hit.y + hit.h * 0.5,
            },
            &mut ctx,
        );
        let tick = SystemEvent::FrameTick {
            surface_id: surface_id.clone(),
            dt_secs: 1.0 / 60.0,
        };
        for _ in 0..60 {
            ext.on_event(&tick, &mut ctx);
        }
        assert_eq!(ext.surfaces()[0].hit_targets[0].rect, hit);
        assert_eq!(ext.surfaces()[0].input_regions, regions);
        let is_tooltip = |cmd: &PaintCmd| matches!(cmd, PaintCmd::Design(kaze_core::surface::DesignPaint::Text { text, .. }) if text.chars().count() > 1);
        assert!(ext.surfaces()[0].commands.iter().any(is_tooltip));
        ext.on_event(&SystemEvent::PointerLeave { surface_id }, &mut ctx);
        ext.on_event(&tick, &mut ctx);
        assert!(ext.surfaces()[0].animating);
        for _ in 0..60 {
            ext.on_event(&tick, &mut ctx);
        }
        assert_eq!(ext.surfaces()[0].hit_targets[0].rect, hit);
        assert!(!ext.surfaces()[0].animating);
        assert!(!ext.surfaces()[0].commands.iter().any(is_tooltip));
    }

    #[test]
    fn dock_merges_apps_and_opens_desktop_actions_only_on_eligible_outputs() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["foot.desktop".into()];
        let mut state = AppState::new(cfg);
        state.desktop_apps.push(DesktopApp {
            id: "foot.desktop".into(),
            name: "Foot".into(),
            generic_name: String::new(),
            comment: String::new(),
            keywords: String::new(),
            exec: "foot".into(),
            icon: String::new(),
            startup_wm_class: "foot".into(),
            terminal: false,
            categories: vec![],
            actions: vec![DesktopAction {
                id: "new-window".into(),
                name: "New Terminal".into(),
                exec: "foot".into(),
            }],
        });
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state
            .outputs
            .insert("kaze-share".into(), virtual_out("kaze-share"));
        state.windows.push(WindowGeometry {
            address: "0x1".into(),
            class: "firefox".into(),
            focused: true,
            ..WindowGeometry::default()
        });
        state.active_window_address = Some("0x1".into());

        let mut ext = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-dock-DP-1");
        assert!(specs[0]
            .hit_targets
            .iter()
            .any(|t| t.id == "dock:item:foot.desktop"));
        assert!(specs[0]
            .hit_targets
            .iter()
            .any(|t| t.id == "dock:item:firefox"));

        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:foot.desktop".into(),
                button: PointerButton::Right,
            },
            &mut ctx,
        );
        let specs = ext.surfaces();
        let menu = specs
            .iter()
            .find(|spec| spec.id == "dock:menu")
            .expect("desktop actions menu");
        assert!(menu
            .hit_targets
            .iter()
            .any(|hit| hit.id == "dockmenu:act:new-window"));
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:menu".into(),
                target_id: "dockmenu:act:new-window".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert!(ctx.actions.contains(&ShellAction::SpawnDetachedApp {
            program: "foot".into(),
            args: vec![]
        }));
        assert!(ext.surfaces().iter().all(|spec| spec.id != "dock:menu"));
    }

    #[test]
    fn dock_compositor_blur_false_uses_noblur_namespace() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["foot.desktop".into()];
        cfg.dock.compositor_blur.insert("DP-1".into(), false);
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        let mut ext = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        assert_eq!(ext.surfaces()[0].namespace, "kaze-dock-noblur-DP-1");
    }

    #[test]
    fn dock_auto_hide_can_be_explicitly_disabled() {
        for setting in [
            "hide_mode = 'never'",
            "auto_hide = false",
            "auto_hide = 'never'",
        ] {
            let config = Config::parse_toml(&format!("[dock]\nenabled = true\n{setting}"))
                .expect("dock config");
            assert_eq!(
                DockExtension::effective_hide_mode(&AppState::new(config)),
                DockHideMode::Never
            );
        }
    }

    #[test]
    fn default_dock_dodges_an_overlapping_floating_window_and_waits_to_reveal() {
        let cfg = Config::parse_toml(
            "[dock]\nenabled = true\nreveal_delay_ms = 250\npinned_apps = ['foot.desktop']\n",
        )
        .expect("dock enabled without an explicit hide mode");

        let mut state = AppState::new(cfg);
        let mut output = virtual_out("DP-1");
        output.x = -1920;
        output.y = 1080;
        state.outputs.insert(output.name.clone(), output);
        // Floating window in center of screen -> does not touch bottom dock
        state.windows.push(WindowGeometry {
            address: "0x1".into(),
            class: "foot".into(),
            monitor: "DP-1".into(),
            x: -1320,
            y: 1380,
            w: 500,
            h: 400,
            focused: true,
            ..WindowGeometry::default()
        });
        state.active_window_address = Some("0x1".into());

        let mut ext = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        assert_eq!(ext.surfaces()[0].namespace, "kaze-dock-DP-1");

        // Maximize window on the displaced output -> hides to an edge strip.
        state.windows[0] = WindowGeometry {
            address: "0x1".into(),
            class: "foot".into(),
            monitor: "DP-1".into(),
            x: -1920,
            y: 1080,
            w: 1920,
            h: 1080,
            focused: true,
            floating: true,
            ..WindowGeometry::default()
        };
        {
            let wins = state.windows.clone();
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::WindowsUpdated {
                    windows: wins,
                    active_address: Some("0x1".into()),
                    fullscreen_outputs: vec![],
                },
                &mut ctx,
            );
        }
        // No compositor frame is needed to unmap the covered panel.
        assert_eq!(ext.surfaces().len(), 1);
        assert_eq!(ext.surfaces()[0].namespace, "kaze-edge-trigger-DP-1");
        assert_eq!(ext.surfaces()[0].exclusive_zone, -1);
        assert!(!ext.surfaces()[0].animating);

        // Hover edge schedules reveal delay and timer brings dock back
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerEnter {
                    surface_id: "dock:trigger:DP-1".into(),
                    x: 10.0,
                    y: 1.0,
                },
                &mut ctx,
            );
            assert!(ctx.actions.contains(&ShellAction::ScheduleTimer {
                id: "dock:reveal:DP-1".into(),
                after_ms: 250,
            }));
            assert_eq!(ext.surfaces()[0].id, "dock:trigger:DP-1");
            ext.on_event(
                &SystemEvent::TimerFired {
                    id: "dock:reveal:DP-1".into(),
                },
                &mut ctx,
            );
        }
        assert!(ext
            .surfaces()
            .iter()
            .any(|spec| spec.namespace == "kaze-dock-DP-1" && spec.layer == Layer::Overlay));
        assert!(ext
            .surfaces()
            .iter()
            .any(|spec| spec.id == "dock:trigger:DP-1"));
        let specs = ext.surfaces();
        let panel = specs
            .iter()
            .find(|spec| spec.id == "dock:DP-1")
            .expect("revealed panel");
        assert_eq!(panel.margin.bottom, state.config.dock.margin_edge);
        assert!(!panel.animating);
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(
            &SystemEvent::PointerLeave {
                surface_id: "dock:trigger:DP-1".into(),
            },
            &mut ctx,
        );
        ext.on_event(
            &SystemEvent::TimerFired {
                id: "dock:hide:DP-1".into(),
            },
            &mut ctx,
        );
        assert_eq!(ext.surfaces().len(), 1);
        assert_eq!(ext.surfaces()[0].id, "dock:trigger:DP-1");
    }

    #[test]
    fn dock_drag_reorder_persists_settings_override() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["a.desktop".into(), "b.desktop".into()];
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));

        let mut ext = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(
            &SystemEvent::PointerClickAt {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:a.desktop".into(),
                button: PointerButton::Left,
                x: 20.0,
                y: 25.0,
            },
            &mut ctx,
        );
        ext.on_event(
            &SystemEvent::PointerDrag {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:a.desktop".into(),
                x: 95.0,
                y: 25.0,
            },
            &mut ctx,
        );
        ext.on_event(
            &SystemEvent::PointerRelease {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:a.desktop".into(),
                x: 95.0,
                y: 25.0,
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.state.config.dock.pinned_apps,
            vec!["b.desktop", "a.desktop"]
        );
        assert!(ctx.actions.iter().any(|a| matches!(
            a,
            ShellAction::PersistSetting { key, value_toml }
                if key == "dock.pinned_apps" && value_toml == "[\"b.desktop\", \"a.desktop\"]"
        )));
        assert!(!ctx
            .actions
            .iter()
            .any(|a| matches!(a, ShellAction::SpawnDetachedApp { .. } | ShellAction::Wm(_))));
    }

    #[test]
    fn dock_menu_stays_close_to_dock_and_aligns_near_icon_on_all_presets() {
        use kaze_core::design::{ComponentId, EDGE_MARGIN};
        use kaze_core::LayoutPreset;

        for preset in [
            LayoutPreset::Island,
            LayoutPreset::Zentui,
            LayoutPreset::Swiss,
            LayoutPreset::Ghost,
        ] {
            let mut cfg = Config::default();
            cfg.layout.preset = preset;
            cfg.dock.enabled = true;
            cfg.dock.pinned_apps = vec!["a.desktop".into(), "b.desktop".into(), "c.desktop".into()];
            let mut state = AppState::new(cfg);
            let out = virtual_out("DP-1");
            state.outputs.insert("DP-1".into(), out.clone());
            let mut ext = DockExtension::new();
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "dock:DP-1".into(),
                    target_id: "dock:item:a.desktop".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
            let first = ext
                .surfaces()
                .into_iter()
                .find(|s| s.id == "dock:menu")
                .expect("dock menu for first icon");
            let dock_pad = ctx.state.design.space.scale[5].0;
            let dock_depth =
                (ctx.state.config.dock.icon_size.max(24) as f32 + dock_pad * 2.0).ceil() as i32;
            let expected_bottom = dock_depth + ctx.state.config.dock.margin_edge.max(0) + 6;
            assert_eq!(first.exclusive_zone, -1);
            assert_eq!(first.margin.bottom, expected_bottom);
            assert!(first.margin.left >= EDGE_MARGIN);
            assert!(first.margin.left + first.width as i32 <= out.width - EDGE_MARGIN);
            assert_eq!(
                first.corner_radius,
                ctx.state
                    .design
                    .components
                    .metrics(ComponentId::ContextMenu)
                    .radius
                    .0
            );

            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "dock:DP-1".into(),
                    target_id: "dock:item:c.desktop".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
            let third = ext
                .surfaces()
                .into_iter()
                .find(|s| s.id == "dock:menu")
                .expect("dock menu for third icon");
            assert!(third.margin.left > first.margin.left);
        }
    }

    #[test]
    fn dock_menu_dispatches_single_click_once_and_closes_on_escape_and_focus_loss() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["foot.desktop".into()];
        let mut state = AppState::new(cfg);
        state.capabilities.window_close = true;
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.desktop_apps.push(DesktopApp {
            id: "foot.desktop".into(),
            name: "Foot".into(),
            generic_name: String::new(),
            comment: String::new(),
            keywords: String::new(),
            exec: "foot".into(),
            icon: String::new(),
            terminal: false,
            startup_wm_class: String::new(),
            categories: Vec::new(),
            actions: Vec::new(),
        });
        let mut ext = DockExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);

        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:foot.desktop".into(),
                button: PointerButton::Right,
            },
            &mut ctx,
        );
        let spec = ext
            .surfaces()
            .into_iter()
            .find(|s| s.id == "dock:menu")
            .expect("dock menu open");
        assert_eq!(spec.keyboard_interactivity, KeyboardMode::Exclusive);

        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::PointerClickAt {
                surface_id: "dock:menu".into(),
                target_id: "dockmenu:new".into(),
                button: PointerButton::Left,
                x: 20.0,
                y: 20.0,
            },
            &mut ctx,
        );
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:menu".into(),
                target_id: "dockmenu:new".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        let spawns = ctx
            .actions
            .iter()
            .filter(
                |a| matches!(a, ShellAction::SpawnDetachedApp { program, .. } if program == "foot"),
            )
            .count();
        assert_eq!(spawns, 1);
        assert!(!ext.surfaces().iter().any(|s| s.id == "dock:menu"));

        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:foot.desktop".into(),
                button: PointerButton::Right,
            },
            &mut ctx,
        );
        assert!(ext.surfaces().iter().any(|s| s.id == "dock:menu"));
        ext.on_event(
            &SystemEvent::KeyInput {
                surface_id: "dock:menu".into(),
                key: kaze_core::KeyEvent {
                    keysym: 0xff1b,
                    utf8: None,
                    modifiers: kaze_core::KeyModifiers::default(),
                    pressed: true,
                },
            },
            &mut ctx,
        );
        assert!(!ext.surfaces().iter().any(|s| s.id == "dock:menu"));

        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "dock:DP-1".into(),
                target_id: "dock:item:foot.desktop".into(),
                button: PointerButton::Right,
            },
            &mut ctx,
        );
        assert!(ext.surfaces().iter().any(|s| s.id == "dock:menu"));
        ext.on_event(
            &SystemEvent::KeyboardFocusLost {
                surface_id: "dock:menu".into(),
            },
            &mut ctx,
        );
        assert!(!ext.surfaces().iter().any(|s| s.id == "dock:menu"));
    }
}
