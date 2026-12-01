#![deny(clippy::unwrap_used)]

mod widgets;

use kaze_core::{
    Anchor, AppState, BarLayerMode, BarMonitorOverride, BarPosition, ClockTime, Color, DirtyFlags,
    DisplayStatus, EdgeInsets, HitTarget, IpcResult, KazeExtension, KeyboardMode, Layer,
    LayoutPreset, NetworkKind, OutputInfo, PaintCmd, PointerButton, Rect, ShellAction,
    ShellContext, Spring, SurfaceSpec, SystemEvent, TextAlign,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use widgets::{
    build_widget_visuals, clock_has_seconds, render_visualizer, resolve_widget, WidgetVisual,
};

use kaze_core::compositor::{CompositorKind, WmAction};
use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, DesignTokens, ElevationLevel,
    ForegroundRole, LogicalPx, TypeRole, HAIRLINE, MARK_CONTRAST, STATUS_DOT, TEXT_CONTRAST,
};
use kaze_core::{BarEdgeInfo, CornerRadii, IconKind};
use kaze_ui::menu::{
    build_menu_surface, visible_row_cap, MenuAnchor, MenuBarAlign, MenuBuildParams, MenuEntry,
    MenuNavState, MenuOutcome, MenuToggle,
};
use kaze_ui::primitives::{
    draw_frame, draw_hairline, draw_icon, draw_panel_frame, draw_status_dot, draw_text, fill_rect,
    panel_background,
};

const GHOST_PEEK_TIMER_ID: &str = "bar:ghost-peek-hide";
const GHOST_PEEK_MS: u64 = 2500;
const EXEC_TIMER_PREFIX: &str = "bar:exec:";
const SECONDS_TIMER_ID: &str = "bar:clock-seconds";
const BAR_BACKGROUND: &str = "bar:background";

#[derive(Debug, Clone)]
struct WinMenuState {
    output_name: String,
    bar_id: String,
    bar_edge: BarEdgeInfo,
    anchor_offset: Option<i32>,
    window_addr: String,
    floating: bool,
    fullscreen: bool,
    pinned: bool,
    nav: MenuNavState,
}

#[derive(Debug, Clone)]
struct EffectiveBar {
    surface_id: String,
    style: LayoutPreset,
    namespace: String,
    output_name: String,
    enabled: bool,
    position: BarPosition,
    layer: BarLayerMode,
    section_mode: String,
    island_mode: bool,
    thickness: u32,
    length: u32,
    margin_edge: i32,
    margin_ends: i32,
    corner_radius: f32,
    border_width: f32,
    background_opacity: f32,
    exclusive: bool,
    start_slots: Vec<String>,
    center_slots: Vec<String>,
    end_slots: Vec<String>,
}

/// Production bar extension built strictly against the `KazeExtension` contract:
/// supports multi-bar 4-edge placement, per-monitor overrides, `layer = "auto"`,
/// click-through `input_regions`, `peek` hover springs, tabular digits, middle-click
/// Settings jump, and 30+ built-in widgets across all 4 layout presets.
pub struct BarExtension {
    cached_specs: Vec<SurfaceSpec>,
    configured_lengths: HashMap<String, (BarPosition, u32)>,
    ws_springs: HashMap<String, HashMap<i32, Spring>>,
    peek_springs: HashMap<String, Spring>,
    hovered_targets: HashMap<String, String>,
    peeked_outputs: BTreeSet<String>,
    ghost_peeking: bool,
    ghost_spring: Spring,
    win_menu: Option<WinMenuState>,
    spectrum_fps: Option<u32>,
    subscribed_sysmon: bool,
    seconds_clock: bool,
    lock_keys: (bool, bool, bool),
    scheduled_exec_timers: BTreeMap<String, u64>,
}

impl Default for BarExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl BarExtension {
    pub fn new() -> Self {
        Self {
            cached_specs: Vec::new(),
            configured_lengths: HashMap::new(),
            ws_springs: HashMap::new(),
            peek_springs: HashMap::new(),
            hovered_targets: HashMap::new(),
            peeked_outputs: BTreeSet::new(),
            ghost_peeking: false,
            ghost_spring: Spring::snappy(-42.0),
            win_menu: None,
            spectrum_fps: None,
            subscribed_sysmon: false,
            seconds_clock: false,
            lock_keys: (false, false, false),
            scheduled_exec_timers: BTreeMap::new(),
        }
    }

    fn ghost_should_show(&self, state: &AppState) -> bool {
        self.ghost_peeking || state.display_status.is_active() || state.active_notifications > 0
    }

    fn effective_bars(&self, state: &AppState) -> Vec<EffectiveBar> {
        if !state.config.bar.enabled || state.hide_all_bars {
            return Vec::new();
        }
        let mut out = Vec::new();
        for output in state.outputs.values() {
            let is_share = output.name == "kaze-share";
            if (!is_share && state.is_output_excluded(&output.name))
                || state.is_bar_hidden(&output.name)
            {
                continue;
            }
            let mon_override = find_monitor_override(state, &output.name);
            if state.config.bar.bars.is_empty() {
                if state.hidden_bars.contains(&format!("main:{}", output.name)) {
                    continue;
                }
                let mut eff = EffectiveBar {
                    style: implicit_bar_style(state, mon_override.is_some()),
                    surface_id: format!("bar:{}", output.name),
                    namespace: if state.config.bar.island_mode
                        && state.layout_preset != LayoutPreset::Ghost
                    {
                        "kaze-island".to_string()
                    } else {
                        format!("kaze-bar-{}", output.name)
                    },
                    output_name: output.name.clone(),
                    enabled: true,
                    position: state.config.bar.position,
                    layer: state.config.bar.layer,
                    section_mode: state.config.bar.section_mode.clone(),
                    island_mode: state.config.bar.island_mode,
                    thickness: state.config.bar.thickness,
                    length: state.config.bar.length,
                    margin_edge: state.config.bar.margin_edge,
                    margin_ends: state.config.bar.margin_ends,
                    corner_radius: state.config.bar.corner_radius,
                    border_width: state.config.bar.border_width,
                    background_opacity: state.config.bar.background_opacity,
                    exclusive: state.config.bar.exclusive,
                    start_slots: state.config.bar.start_slots.clone(),
                    center_slots: state.config.bar.center_slots.clone(),
                    end_slots: state.config.bar.end_slots.clone(),
                };
                if state.layout_preset == LayoutPreset::Swiss && eff.style == LayoutPreset::Zentui {
                    if eff.position == BarPosition::Left {
                        eff.position = BarPosition::Top;
                    }
                    eff.thickness = 30;
                    eff.margin_edge = 0;
                    eff.margin_ends = 0;
                }
                if let Some(ov) = mon_override {
                    apply_monitor_override(&mut eff, ov);
                }
                if eff.center_slots.is_empty()
                    && state.config.widget.contains_key("clock")
                    && !eff
                        .start_slots
                        .iter()
                        .chain(&eff.end_slots)
                        .any(|slot| slot == "clock")
                {
                    eff.center_slots.push("clock".into());
                }
                if eff.enabled {
                    out.push(eff);
                }
            } else {
                for inst in &state.config.bar.bars {
                    if !state.matches_monitor(&output.name, &inst.monitor) {
                        continue;
                    }
                    let scoped_id = format!("{}:{}", inst.id, output.name);
                    if state.hidden_bars.contains(&scoped_id) {
                        continue;
                    }
                    let is_main = inst.id == "main";
                    let surface_id = if is_main {
                        format!("bar:{}", output.name)
                    } else {
                        format!("bar:{}:{}", inst.id, output.name)
                    };
                    let namespace =
                        if inst.island_mode && state.layout_preset != LayoutPreset::Ghost {
                            "kaze-island".to_string()
                        } else if is_main {
                            format!("kaze-bar-{}", output.name)
                        } else {
                            format!("kaze-bar-{}-{}", inst.id, output.name)
                        };
                    let mut eff = EffectiveBar {
                        style: LayoutPreset::Zentui,
                        surface_id,
                        namespace,
                        output_name: output.name.clone(),
                        enabled: inst.enabled,
                        position: inst.position,
                        layer: inst.layer,
                        section_mode: inst.section_mode.clone(),
                        island_mode: inst.island_mode,
                        thickness: inst.thickness,
                        length: inst.length,
                        margin_edge: inst.margin_edge,
                        margin_ends: inst.margin_ends,
                        corner_radius: inst.corner_radius,
                        border_width: inst.border_width,
                        background_opacity: inst.background_opacity,
                        exclusive: inst.exclusive,
                        start_slots: inst.start_slots.clone(),
                        center_slots: inst.center_slots.clone(),
                        end_slots: inst.end_slots.clone(),
                    };
                    if is_main {
                        if let Some(ov) = mon_override {
                            apply_monitor_override(&mut eff, ov);
                        }
                    }
                    if eff.enabled {
                        out.push(eff);
                    }
                }
            }
        }
        for bar in &mut out {
            if bar.output_name == "kaze-share" {
                if bar.style == LayoutPreset::Island {
                    bar.position = BarPosition::Top;
                    bar.thickness = 34;
                }
                if bar.style != LayoutPreset::Swiss {
                    bar.style = LayoutPreset::Zentui;
                }
                bar.island_mode = false;
                bar.section_mode = "solid".into();
                bar.length = 0;
                bar.margin_edge = 0;
                bar.margin_ends = 0;
                bar.corner_radius = 0.0;
                bar.exclusive = false;
                if bar.surface_id == "bar:kaze-share" {
                    bar.namespace = "kaze-bar-kaze-share".into();
                }
            }
        }
        out
    }

    fn tick_seconds_clock(ctx: &mut ShellContext) {
        let (clock, wait) = ClockTime::now_and_duration_to_next_second();
        ctx.state.clock = clock;
        ctx.push_action(ShellAction::ScheduleTimer {
            id: SECONDS_TIMER_ID.into(),
            after_ms: wait.as_millis() as u64,
        });
    }

    fn sync_demand(&mut self, ctx: &mut ShellContext) {
        let active_bars = if ctx.state.session_locked || ctx.state.outputs_dpms_off {
            Vec::new()
        } else {
            self.effective_bars(ctx.state)
        };
        let visible_slots: Vec<_> = active_bars
            .iter()
            .filter(|bar| self.is_visible(bar, ctx.state))
            .flat_map(|bar| {
                bar.start_slots
                    .iter()
                    .chain(&bar.center_slots)
                    .chain(&bar.end_slots)
            })
            .map(|slot| resolve_widget(ctx.state, slot))
            .collect();

        let seconds_clock = visible_slots
            .iter()
            .any(|widget| widget.kind == "clock" && clock_has_seconds(&widget.cfg.format));
        if seconds_clock != self.seconds_clock {
            self.seconds_clock = seconds_clock;
            if seconds_clock {
                Self::tick_seconds_clock(ctx);
                self.rebuild(ctx.state);
            } else {
                ctx.push_action(ShellAction::CancelTimer {
                    id: SECONDS_TIMER_ID.into(),
                });
            }
        }

        let spectrum_fps = visible_slots
            .iter()
            .any(|widget| widget.kind == "audio_visualizer")
            .then_some(ctx.state.config.audio.spectrum_frame_rate);
        if spectrum_fps != self.spectrum_fps {
            self.spectrum_fps = spectrum_fps;
            ctx.push_action(ShellAction::SetSpectrumSubscriber {
                owner: "bar".to_string(),
                active: spectrum_fps.is_some(),
            });
        }

        let need_sysmon = visible_slots.iter().any(|widget| widget.kind == "sysmon");
        if need_sysmon != self.subscribed_sysmon {
            self.subscribed_sysmon = need_sysmon;
            ctx.push_action(ShellAction::SetSysmonSubscriber {
                owner: "bar".to_string(),
                active: need_sysmon,
            });
        }

        let mut desired_exec: BTreeMap<String, u64> = BTreeMap::new();
        for rw in visible_slots {
            if !rw.cfg.exec.trim().is_empty() && rw.cfg.exec_interval_secs >= 5 {
                desired_exec.insert(rw.instance_id, rw.cfg.exec_interval_secs);
            }
        }
        let stale: Vec<String> = self
            .scheduled_exec_timers
            .keys()
            .filter(|id| !desired_exec.contains_key(*id))
            .cloned()
            .collect();
        for id in stale {
            self.scheduled_exec_timers.remove(&id);
            ctx.push_action(ShellAction::CancelTimer {
                id: format!("{EXEC_TIMER_PREFIX}{id}"),
            });
        }
        for (id, secs) in desired_exec {
            if self.scheduled_exec_timers.get(&id).copied() != Some(secs) {
                self.scheduled_exec_timers.insert(id.clone(), secs);
                ctx.push_action(ShellAction::ScheduleTimer {
                    id: format!("{EXEC_TIMER_PREFIX}{id}"),
                    after_ms: secs * 1000,
                });
            }
        }
    }

    fn sync_springs(&mut self, state: &AppState, snap: bool) {
        let hide_offset = -(state.config.bar.thickness as f32);
        let ghost_target = if self.ghost_should_show(state) {
            0.0
        } else {
            hide_offset
        };
        if state.layout_preset == LayoutPreset::Ghost {
            if snap {
                self.ghost_spring.snap(ghost_target);
            } else {
                self.ghost_spring.set_target(ghost_target);
            }
        } else {
            self.ghost_spring.snap(hide_offset);
        }

        let bars = self.effective_bars(state);
        self.ws_springs
            .retain(|id, _| bars.iter().any(|bar| &bar.surface_id == id));
        let has_win_menu = self.win_menu.is_some();
        self.hovered_targets.retain(|id, _| {
            (has_win_menu && id == "bar:winmenu") || bars.iter().any(|bar| &bar.surface_id == id)
        });
        for bar in bars.iter().filter(|bar| bar.style != LayoutPreset::Swiss) {
            let workspaces = collect_workspaces(state, &bar.output_name);
            let springs = self.ws_springs.entry(bar.surface_id.clone()).or_default();
            springs.retain(|id, _| workspaces.iter().any(|(ws, _, _)| id == ws));
            for (id, focused, occupied) in workspaces {
                let target = workspace_target(focused, occupied);
                let entry = springs
                    .entry(id)
                    .or_insert_with(|| Spring::unit_expressive(target));
                if snap {
                    entry.snap(target);
                } else {
                    entry.set_target(target);
                }
            }
        }

        let hovered_keys: BTreeSet<String> = self
            .hovered_targets
            .iter()
            .map(|(surf, tgt)| format!("{surf}|{tgt}"))
            .collect();
        for (key, sp) in &mut self.peek_springs {
            let target = if hovered_keys.contains(key) { 1.0 } else { 0.0 };
            if snap {
                sp.snap(target);
            } else {
                sp.set_target(target);
            }
        }
        for key in hovered_keys {
            let sp = self
                .peek_springs
                .entry(key)
                .or_insert_with(|| Spring::effects_fast(0.0));
            if snap {
                sp.snap(1.0);
            } else {
                sp.set_target(1.0);
            }
        }
        self.peek_springs.retain(|key, sp| {
            (sp.value > 0.0 || !sp.is_settled())
                && key
                    .split_once('|')
                    .is_some_and(|(id, _)| bars.iter().any(|bar| bar.surface_id == id))
        });
    }

    fn is_visible(&self, bar: &EffectiveBar, state: &AppState) -> bool {
        bar.style != LayoutPreset::Ghost
            || self.ghost_should_show(state)
            || !self.ghost_spring.is_settled()
    }

    fn rebuild(&mut self, state: &AppState) {
        let keyboard = &state.keyboard;
        self.lock_keys = (keyboard.caps_lock, keyboard.num_lock, keyboard.scroll_lock);
        self.cached_specs.clear();
        if !has_win_menu_actions(&state.capabilities) {
            self.win_menu = None;
        }
        let mut bars = self.effective_bars(state);
        // Map the horizontal exclusive edges first so they own the corners.
        bars.sort_by_key(|bar| bar.position.is_vertical());
        self.configured_lengths
            .retain(|id, _| bars.iter().any(|bar| &bar.surface_id == id));
        if let Some(menu) = &self.win_menu {
            if !bars.iter().any(|bar| bar.surface_id == menu.bar_id) {
                self.win_menu = None;
            }
        }
        for bar in &bars {
            if !self.is_visible(bar, state) {
                continue;
            }
            let Some(output) = state.outputs.get(&bar.output_name) else {
                continue;
            };
            let ws_springs = self.ws_springs.get(&bar.surface_id);
            let menu_open_for_bar = self
                .win_menu
                .as_ref()
                .is_some_and(|m| m.bar_id == bar.surface_id);
            let layer = resolve_bar_layer(
                bar.layer,
                bar.style == LayoutPreset::Ghost && self.ghost_peeking,
                menu_open_for_bar || state.cc_open || state.tray_menu_open || state.popover_open,
                state.fullscreen_outputs.contains(&output.name)
                    && self.peeked_outputs.contains(&output.name),
            );
            // The compositor can shorten a stretched bar around other exclusive layers.
            let length = self
                .configured_lengths
                .get(&bar.surface_id)
                .filter(|(edge, _)| *edge == bar.position)
                .map(|&(_, length)| length);
            let mut spec = match bar.style {
                LayoutPreset::Zentui => build_bar_surface(
                    state,
                    output,
                    bar,
                    ws_springs,
                    None,
                    &self.peek_springs,
                    length,
                ),
                LayoutPreset::Island => build_island_bar_surface(state, output, bar, ws_springs),
                LayoutPreset::Swiss => build_swiss_bar_surface(state, output, bar),
                LayoutPreset::Ghost => build_bar_surface(
                    state,
                    output,
                    bar,
                    ws_springs,
                    Some(&self.ghost_spring),
                    &self.peek_springs,
                    length,
                ),
            };
            spec.layer = layer;
            spec.track_pointer_motion = true;
            spec.animating |=
                ws_springs.is_some_and(|springs| springs.values().any(|s| !s.is_settled()));
            for (key, spring) in &self.peek_springs {
                if let Some((_, target)) = key.split_once('|').filter(|(id, _)| *id == spec.id) {
                    spec.animating |= !spring.is_settled();
                    if let Some(hit) = spec
                        .hit_targets
                        .iter()
                        .find(|hit| hit.id == target && spring.value > 0.0)
                    {
                        let tokens = &state.design;
                        let tint = tokens
                            .color(ColorRole::Border(BorderRole::Control))
                            .with_opacity(spring.value);
                        fill_rect(
                            &mut spec.commands,
                            hit.rect,
                            tokens.geometry.control_radius.0,
                            tint,
                        );
                    }
                }
            }
            if spec.height == 0 && bar.position.is_vertical() {
                // Non-exclusive bars use the full output rather than the compositor's usable area.
                for horizontal in &self.cached_specs {
                    if horizontal.output != spec.output
                        || horizontal.width != 0
                        || (horizontal.exclusive_zone > 0 && spec.exclusive_zone > 0)
                    {
                        continue;
                    }
                    if horizontal.anchor.contains(Anchor::TOP) {
                        spec.margin.top = spec.margin.top.max(
                            horizontal
                                .margin
                                .top
                                .saturating_add(horizontal.height as i32),
                        );
                    } else if horizontal.anchor.contains(Anchor::BOTTOM) {
                        spec.margin.bottom = spec.margin.bottom.max(
                            horizontal
                                .margin
                                .bottom
                                .saturating_add(horizontal.height as i32),
                        );
                    }
                }
            }
            spec.hit_targets.push(HitTarget {
                rect: Rect::new(0.0, 0.0, output.width as f32, output.height as f32),
                id: BAR_BACKGROUND.into(),
            });
            self.cached_specs.push(spec);
        }

        if let Some(ref menu) = self.win_menu {
            if let Some(output) = state.outputs.get(&menu.output_name) {
                if let Some(spec) = build_win_menu_surface(state, output, menu) {
                    self.cached_specs.push(spec);
                }
            }
        }
    }

    fn apply_win_menu_outcome(
        &mut self,
        outcome: MenuOutcome,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        match outcome {
            MenuOutcome::Ignored | MenuOutcome::OpenSubmenu(_) | MenuOutcome::Back => {
                DirtyFlags::NONE
            }
            MenuOutcome::Redraw => {
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            MenuOutcome::Close => {
                self.win_menu = None;
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            MenuOutcome::Activate(id) => {
                match id.as_str() {
                    "winmenu:fullscreen" => {
                        ctx.push_action(ShellAction::Wm(WmAction::Fullscreen));
                    }
                    "winmenu:float" => {
                        ctx.push_action(ShellAction::Wm(WmAction::Floating));
                    }
                    "winmenu:pin" => {
                        ctx.push_action(ShellAction::Wm(WmAction::Pin));
                    }
                    "winmenu:close" => {
                        if let Some(ref m) = self.win_menu {
                            ctx.push_action(ShellAction::Wm(WmAction::Close(
                                m.window_addr.clone(),
                            )));
                        }
                    }
                    _ => {}
                }
                self.win_menu = None;
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
        }
    }

    fn update_hover(&mut self, state: &AppState, surface_id: &str, x: f32, y: f32) -> bool {
        let Some(spec) = self.cached_specs.iter().find(|s| s.id == surface_id) else {
            return false;
        };
        let hit = spec
            .hit_targets
            .iter()
            .find(|t| t.id != BAR_BACKGROUND && t.rect.contains(x, y))
            .map(|t| t.id.clone());
        let prev = self.hovered_targets.get(surface_id).cloned();
        if prev != hit {
            if let Some(tgt) = hit {
                self.hovered_targets.insert(surface_id.to_string(), tgt);
            } else {
                self.hovered_targets.remove(surface_id);
            }
            self.sync_springs(state, false);
            return true;
        }
        false
    }
}

impl KazeExtension for BarExtension {
    fn id(&self) -> &'static str {
        "bar"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        self.sync_springs(ctx.state, true);
        self.rebuild(ctx.state);
        self.sync_demand(ctx);
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::OutputAdded(_)
            | SystemEvent::OutputUpdated(_)
            | SystemEvent::OutputRemoved { .. } => {
                self.peeked_outputs
                    .retain(|name| ctx.state.outputs.contains_key(name));
                self.hovered_targets.retain(|id, _| {
                    id.rsplit(':')
                        .next()
                        .is_some_and(|name| ctx.state.outputs.contains_key(name))
                });
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                DirtyFlags::BAR | DirtyFlags::LAYOUT
            }
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } => {
                if !surface_id.starts_with("bar:") {
                    return DirtyFlags::NONE;
                }
                let mut changed = false;
                if let Some(springs) = self.ws_springs.get_mut(surface_id) {
                    for sp in springs.values_mut().filter(|sp| !sp.is_settled()) {
                        sp.step(*dt_secs);
                        changed = true;
                    }
                }
                if ctx.state.layout_preset == LayoutPreset::Ghost && !self.ghost_spring.is_settled()
                {
                    self.ghost_spring.step(*dt_secs);
                    if self.ghost_spring.is_settled() {
                        self.sync_demand(ctx);
                    }
                    changed = true;
                }
                let prefix = format!("{surface_id}|");
                for (k, sp) in &mut self.peek_springs {
                    if k.starts_with(&prefix) && !sp.is_settled() {
                        sp.step(*dt_secs);
                        changed = true;
                    }
                }
                if changed {
                    self.peek_springs
                        .retain(|_, sp| sp.value > 0.0 || !sp.is_settled());
                    self.rebuild(ctx.state);
                    DirtyFlags::BAR
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::SurfaceResized {
                surface_id,
                width,
                height,
            } if surface_id.starts_with("bar:") => {
                if let Some(spec) = self.cached_specs.iter().find(|spec| &spec.id == surface_id) {
                    let length = if spec.width == 0 { *width } else { *height };
                    self.configured_lengths
                        .insert(surface_id.clone(), (bar_position(spec.anchor), length));
                }
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y } => {
                if surface_id == "bar:winmenu" {
                    let hit = self
                        .cached_specs
                        .iter()
                        .find(|s| s.id == "bar:winmenu")
                        .and_then(|s| s.hit_targets.iter().find(|t| t.rect.contains(*x, *y)))
                        .map(|t| t.id.clone());
                    let changed = self
                        .win_menu
                        .as_mut()
                        .is_some_and(|menu| menu.nav.hover_at(hit.as_deref()));
                    if changed {
                        self.rebuild(ctx.state);
                        return DirtyFlags::BAR;
                    }
                    return DirtyFlags::NONE;
                }
                if !surface_id.starts_with("bar:") {
                    return DirtyFlags::NONE;
                }
                let mut changed = false;
                if let Some(out_name) = surface_id.rsplit(':').next() {
                    if ctx.state.fullscreen_outputs.contains(out_name)
                        && self.peeked_outputs.insert(out_name.to_string())
                    {
                        changed = true;
                    }
                }
                if self.update_hover(ctx.state, surface_id, *x, *y) {
                    changed = true;
                }
                if changed {
                    self.rebuild(ctx.state);
                    DirtyFlags::BAR
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerLeave { surface_id } => {
                if surface_id == "bar:winmenu" {
                    let changed = self
                        .win_menu
                        .as_mut()
                        .is_some_and(|menu| menu.nav.clear_hover());
                    if changed {
                        self.rebuild(ctx.state);
                        return DirtyFlags::BAR;
                    }
                    return DirtyFlags::NONE;
                }
                if !surface_id.starts_with("bar:") {
                    return DirtyFlags::NONE;
                }
                let mut changed = self.hovered_targets.remove(surface_id).is_some();
                if let Some(out_name) = surface_id.rsplit(':').next() {
                    changed |= self.peeked_outputs.remove(out_name);
                }
                if changed {
                    self.sync_springs(ctx.state, false);
                    self.rebuild(ctx.state);
                    DirtyFlags::BAR
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::IslandStyleChanged => {
                self.rebuild(ctx.state);
                DirtyFlags::BAR | DirtyFlags::LAYOUT
            }
            SystemEvent::LayoutPresetChanged(_) => {
                self.win_menu = None;
                self.hovered_targets.clear();
                self.peek_springs.clear();
                self.ws_springs.clear();
                self.ghost_peeking = false;
                ctx.push_action(ShellAction::CancelTimer {
                    id: GHOST_PEEK_TIMER_ID.to_string(),
                });
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                DirtyFlags::BAR | DirtyFlags::LAYOUT
            }
            SystemEvent::CompositorSynced { .. }
            | SystemEvent::WorkspaceChanged { .. }
            | SystemEvent::FocusedMonitorChanged { .. }
            | SystemEvent::WindowsUpdated { .. } => {
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::PluginsChanged => {
                let prev = self.cached_specs.clone();
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                if self.cached_specs != prev {
                    DirtyFlags::BAR
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::ModifiersChanged {
                caps_lock,
                num_lock,
                scroll_lock,
                ..
            } if self.lock_keys != (*caps_lock, *num_lock, *scroll_lock) => {
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::SysmonUpdated(_) if !self.subscribed_sysmon => DirtyFlags::NONE,
            SystemEvent::CompositorConnectionChanged { .. }
            | SystemEvent::ClockTick(_)
            | SystemEvent::NetworkChanged(_)
            | SystemEvent::BluetoothChanged(_)
            | SystemEvent::BatteryChanged(_)
            | SystemEvent::AudioChanged { .. }
            | SystemEvent::BacklightChanged { .. }
            | SystemEvent::MediaChanged(_)
            | SystemEvent::DndChanged(_)
            | SystemEvent::NightLightChanged { .. }
            | SystemEvent::CaffeineChanged(_)
            | SystemEvent::ControlCenterChanged(_)
            | SystemEvent::PopoverChanged(_)
            | SystemEvent::TrayMenuVisibility(_)
            | SystemEvent::TrayItemsChanged(_)
            | SystemEvent::PowerProfileChanged(_)
            | SystemEvent::PrivacyChanged(_)
            | SystemEvent::KeyboardLayoutChanged { .. }
            | SystemEvent::LockKeysChanged { .. }
            | SystemEvent::WidgetExecOutput { .. }
            | SystemEvent::SysmonUpdated(_)
            | SystemEvent::WeatherUpdated(_)
            | SystemEvent::ScreenTimeUpdated(_)
            | SystemEvent::CalendarUpdated(_) => {
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::AudioSpectrum(_) if self.spectrum_fps.is_some() => {
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::NotificationsCountChanged(_) | SystemEvent::NotificationClearAll => {
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                DirtyFlags::BAR
            }
            SystemEvent::ConfigReloaded | SystemEvent::ThemeChanged(_) => {
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                DirtyFlags::BAR | DirtyFlags::LAYOUT | DirtyFlags::THEME
            }
            SystemEvent::SessionLockRequested | SystemEvent::LockWorkerCommitted => {
                let closed = self.win_menu.take().is_some();
                if closed {
                    self.rebuild(ctx.state);
                }
                self.sync_demand(ctx);
                if closed {
                    DirtyFlags::BAR
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::LockWorkerExited
            | SystemEvent::SessionUnlockRequested
            | SystemEvent::PrepareForSleep(_)
            | SystemEvent::OutputsPowerChanged => {
                self.sync_demand(ctx);
                DirtyFlags::NONE
            }
            SystemEvent::TimerFired { id } => {
                if id == SECONDS_TIMER_ID && self.seconds_clock {
                    Self::tick_seconds_clock(ctx);
                    self.rebuild(ctx.state);
                    DirtyFlags::BAR
                } else if id == GHOST_PEEK_TIMER_ID {
                    let mut changed = false;
                    if self.ghost_peeking {
                        self.ghost_peeking = false;
                        changed = true;
                    }
                    if !self.peeked_outputs.is_empty() {
                        self.peeked_outputs.clear();
                        changed = true;
                    }
                    if changed {
                        self.sync_springs(ctx.state, false);
                        self.rebuild(ctx.state);
                        self.sync_demand(ctx);
                        DirtyFlags::BAR | DirtyFlags::LAYOUT
                    } else {
                        DirtyFlags::NONE
                    }
                } else if let Some(inst_id) = id.strip_prefix(EXEC_TIMER_PREFIX) {
                    if let Some(&secs) = self.scheduled_exec_timers.get(inst_id) {
                        let rw = resolve_widget(ctx.state, inst_id);
                        if !rw.cfg.exec.trim().is_empty() {
                            ctx.push_action(ShellAction::RunWidgetExec {
                                instance_id: inst_id.to_string(),
                                command: rw.cfg.exec,
                            });
                        }
                        ctx.push_action(ShellAction::ScheduleTimer {
                            id: id.clone(),
                            after_ms: secs * 1000,
                        });
                    }
                    DirtyFlags::NONE
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } => {
                if surface_id == "bar:winmenu" {
                    let Some(entries) = self
                        .win_menu
                        .as_ref()
                        .map(|menu| win_menu_entries(ctx.state, menu))
                    else {
                        return DirtyFlags::NONE;
                    };
                    let outcome = self
                        .win_menu
                        .as_mut()
                        .map(|menu| menu.nav.handle_click(target_id, *button, &entries, false))
                        .unwrap_or(MenuOutcome::Ignored);
                    return self.apply_win_menu_outcome(outcome, ctx);
                }

                if !surface_id.starts_with("bar:") {
                    return DirtyFlags::NONE;
                }
                let output_name = surface_id
                    .rsplit(':')
                    .next()
                    .unwrap_or_default()
                    .to_string();

                if let Some(id) = target_id.strip_prefix("plugin:") {
                    match button {
                        PointerButton::Middle => {
                            ctx.push_action(ShellAction::SettingsOpen("system".into()))
                        }
                        PointerButton::Left | PointerButton::Right => {
                            if let Some(card) = ctx
                                .state
                                .plugin_ui
                                .get(id)
                                .and_then(|view| view.bar.as_ref())
                            {
                                let action = if card.action.is_empty() {
                                    "bar_click".into()
                                } else {
                                    card.action.clone()
                                };
                                let button = if *button == PointerButton::Left {
                                    "left"
                                } else {
                                    "right"
                                };
                                ctx.push_action(ShellAction::PluginAction {
                                    id: id.into(),
                                    action,
                                    args: vec![button.into()],
                                });
                            }
                        }
                    }
                    return DirtyFlags::NONE;
                }
                if let Some(ws_str) = target_id.strip_prefix("ws:") {
                    if *button == PointerButton::Left {
                        if let Ok(ws_id) = ws_str.parse::<i32>() {
                            ctx.push_action(ShellAction::Wm(WmAction::Workspace(ws_id)));
                        }
                    } else if *button == PointerButton::Middle {
                        ctx.push_action(ShellAction::SettingsOpen("widget:workspaces".into()));
                    }
                    return DirtyFlags::NONE;
                }

                if let Some(addr) = target_id.strip_prefix("taskbar:win:") {
                    match button {
                        PointerButton::Left => {
                            if ctx.state.capabilities.window_minimize
                                && ctx.state.active_window_address.as_deref() == Some(addr)
                            {
                                ctx.push_action(ShellAction::Wm(WmAction::Minimize(addr.into())));
                            } else {
                                ctx.push_action(ShellAction::Wm(WmAction::Focus(addr.into())));
                            }
                        }
                        PointerButton::Right => {
                            ctx.push_action(ShellAction::Wm(WmAction::Close(addr.into())));
                        }
                        PointerButton::Middle => {
                            ctx.push_action(ShellAction::SettingsOpen("widget:taskbar".into()));
                        }
                    }
                    return DirtyFlags::NONE;
                }

                if let Some(idx_str) = target_id.strip_prefix("tray:item:") {
                    if let Ok(idx) = idx_str.parse::<usize>() {
                        if let Some(item) = ctx.state.tray_items.get(idx) {
                            match button {
                                PointerButton::Left => {
                                    ctx.push_action(ShellAction::TrayActivate {
                                        service: item.service.clone(),
                                        object_path: item.object_path.clone(),
                                        x: 0,
                                        y: 0,
                                        secondary: false,
                                    });
                                }
                                PointerButton::Right => {
                                    if !item.menu_path.is_empty() {
                                        ctx.push_action(ShellAction::TrayOpenMenu {
                                            service: item.service.clone(),
                                            menu_path: item.menu_path.clone(),
                                        });
                                    } else {
                                        ctx.push_action(ShellAction::TrayActivate {
                                            service: item.service.clone(),
                                            object_path: item.object_path.clone(),
                                            x: 0,
                                            y: 0,
                                            secondary: true,
                                        });
                                    }
                                }
                                PointerButton::Middle => {
                                    ctx.push_action(ShellAction::SettingsOpen(
                                        "widget:tray".into(),
                                    ));
                                }
                            }
                        }
                    }
                    return DirtyFlags::NONE;
                }

                let named_bar = !ctx.state.config.bar.bars.is_empty();
                if let Some(inst_id) = target_id.strip_prefix("widget:") {
                    let rw = resolve_widget(ctx.state, inst_id);
                    if rw.kind == "custom_button" {
                        let cmd = match button {
                            PointerButton::Left => rw.cfg.on_left_click.as_str(),
                            PointerButton::Right => rw.cfg.on_right_click.as_str(),
                            PointerButton::Middle => rw.cfg.on_middle_click.as_str(),
                        };
                        if !cmd.trim().is_empty() {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "sh".to_string(),
                                args: vec!["-c".to_string(), cmd.to_string()],
                            });
                            return DirtyFlags::NONE;
                        }
                    }
                    if *button == PointerButton::Middle {
                        ctx.push_action(ShellAction::SettingsOpen(format!("widget:{inst_id}")));
                    } else if *button == PointerButton::Left {
                        match rw.kind.as_str() {
                            "clock" if named_bar => ctx.push_action(ShellAction::InvokeCommand {
                                cmd: "cc-open".into(),
                                args: vec!["calendar".into(), output_name],
                            }),
                            "calendar" => ctx.push_action(ShellAction::ToggleControlCenter),
                            "weather" => ctx.push_action(ShellAction::WeatherRefresh),
                            "sysmon" => ctx.push_action(ShellAction::ToggleControlCenter),
                            "screen_time" => ctx.push_action(ShellAction::ToggleControlCenter),
                            _ => {}
                        }
                    }
                    return DirtyFlags::NONE;
                }

                if *button == PointerButton::Middle {
                    let target = if target_id == BAR_BACKGROUND {
                        "bar".into()
                    } else {
                        format!("widget:{target_id}")
                    };
                    ctx.push_action(ShellAction::SettingsOpen(target));
                    return DirtyFlags::NONE;
                }

                match target_id.as_str() {
                    "cc" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::ToggleControlCenter);
                        }
                    }
                    "launcher" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-shell".into(),
                                args: vec!["msg".into(), "launcher-toggle".into()],
                            });
                        }
                    }
                    "window_switcher_btn" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-shell".into(),
                                args: vec!["msg".into(), "switcher-open".into()],
                            });
                        }
                    }
                    "active_window" => {
                        if *button == PointerButton::Right {
                            if !has_win_menu_actions(&ctx.state.capabilities) {
                                if self.win_menu.take().is_some() {
                                    self.rebuild(ctx.state);
                                    return DirtyFlags::BAR;
                                }
                                return DirtyFlags::NONE;
                            }
                            if let Some(w) = ctx.state.active_window() {
                                if self.win_menu.is_some() {
                                    self.win_menu = None;
                                } else {
                                    let spec = self
                                        .cached_specs
                                        .iter()
                                        .find(|spec| spec.id == *surface_id);
                                    let pos = spec.map_or(ctx.state.config.bar.position, |spec| {
                                        bar_position(spec.anchor)
                                    });
                                    let bar_edge = spec.map_or_else(
                                        || {
                                            ctx.state.primary_bar_edge().unwrap_or(BarEdgeInfo {
                                                position: pos,
                                                exclusive: ctx.state.config.bar.exclusive,
                                                thickness: ctx.state.config.bar.thickness as i32,
                                                margin_edge: ctx.state.config.bar.margin_edge,
                                            })
                                        },
                                        |spec| {
                                            let margin_edge = match pos {
                                                BarPosition::Left => spec.margin.left,
                                                BarPosition::Right => spec.margin.right,
                                                BarPosition::Top => spec.margin.top,
                                                BarPosition::Bottom => spec.margin.bottom,
                                            };
                                            let thickness = if pos.is_vertical() {
                                                spec.width as i32
                                            } else {
                                                spec.height as i32
                                            };
                                            BarEdgeInfo {
                                                position: pos,
                                                exclusive: spec.exclusive_zone > 0,
                                                thickness,
                                                margin_edge,
                                            }
                                        },
                                    );
                                    let anchor_offset = spec.and_then(|spec| {
                                        let hit =
                                            spec.hit_targets.iter().find(|h| h.id == *target_id)?;
                                        Some(if pos.is_vertical() {
                                            spec.margin.top + hit.rect.y.round() as i32
                                        } else {
                                            spec.margin.left + hit.rect.x.round() as i32
                                        })
                                    });
                                    self.win_menu = Some(WinMenuState {
                                        output_name,
                                        bar_id: surface_id.clone(),
                                        bar_edge,
                                        anchor_offset,
                                        window_addr: w.address.clone(),
                                        floating: w.floating,
                                        fullscreen: w.fullscreen,
                                        pinned: w.pinned,
                                        nav: MenuNavState::default(),
                                    });
                                }
                                self.rebuild(ctx.state);
                                return DirtyFlags::BAR;
                            }
                        }
                    }
                    "display" => {
                        let cmd = match button {
                            PointerButton::Left => Some(&ctx.state.config.display.left_click_cmd),
                            PointerButton::Right => Some(&ctx.state.config.display.right_click_cmd),
                            PointerButton::Middle => None,
                        };
                        if let Some(parts) = cmd {
                            if let Some((program, args)) = parts.split_first() {
                                ctx.push_action(ShellAction::SpawnCommand {
                                    program: program.clone(),
                                    args: args.to_vec(),
                                });
                            }
                        }
                    }
                    "net" => match button {
                        PointerButton::Left => {
                            ctx.push_action(ShellAction::SpawnDetachedApp {
                                program: "kaze-tui".to_string(),
                                args: vec!["wifi".to_string()],
                            });
                        }
                        PointerButton::Right => ctx.push_action(ShellAction::WifiToggle),
                        PointerButton::Middle => {}
                    },
                    "bluetooth" | "battery_peripherals" => match button {
                        PointerButton::Left => ctx.push_action(ShellAction::ToggleControlCenter),
                        PointerButton::Right => ctx.push_action(ShellAction::BluetoothToggle),
                        PointerButton::Middle => {}
                    },
                    "vol" => match button {
                        PointerButton::Left => {
                            ctx.push_action(ShellAction::SpawnDetachedApp {
                                program: "kaze-tui".to_string(),
                                args: vec!["audio".to_string()],
                            });
                        }
                        PointerButton::Right => {
                            ctx.push_action(ShellAction::AudioToggleMute);
                        }
                        PointerButton::Middle => {}
                    },
                    "mic" => {
                        if *button == PointerButton::Left || *button == PointerButton::Right {
                            ctx.push_action(ShellAction::AudioToggleMicMute);
                        }
                    }
                    "media" => match button {
                        PointerButton::Left => {
                            ctx.push_action(ShellAction::MediaCommand("play-pause".into()));
                        }
                        PointerButton::Right => {
                            ctx.push_action(ShellAction::MediaCommand("next".into()));
                        }
                        PointerButton::Middle => {}
                    },
                    "notifications" => match button {
                        PointerButton::Left if !named_bar => {
                            ctx.push_action(ShellAction::SetDnd(!ctx.state.dnd));
                        }
                        PointerButton::Left => ctx.push_action(ShellAction::InvokeCommand {
                            cmd: "cc-open".into(),
                            args: vec!["notifications".into()],
                        }),
                        PointerButton::Right => {
                            ctx.push_action(ShellAction::ClearNotifications);
                        }
                        PointerButton::Middle => {}
                    },
                    "caffeine" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SetCaffeine(!ctx.state.caffeine_enabled));
                        }
                    }
                    "night_light" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SetNightLight {
                                enabled: !ctx.state.nightlight_enabled,
                                temp_k: ctx.state.nightlight_temp_k,
                            });
                        }
                    }
                    "power_profile" => {
                        if *button == PointerButton::Left {
                            let next = match ctx.state.power_profile.active.as_str() {
                                "power-saver" => "balanced",
                                "balanced" => "performance",
                                _ => "power-saver",
                            };
                            ctx.push_action(ShellAction::SetPowerProfile(next.to_string()));
                        }
                    }
                    "screenshot" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-shell".into(),
                                args: vec!["msg".into(), "capture".into(), "region".into()],
                            });
                        }
                    }
                    "color_picker" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-shell".into(),
                                args: vec!["msg".into(), "color-picker".into()],
                            });
                        }
                    }
                    "clipboard" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-shell".into(),
                                args: vec!["msg".into(), "clipboard-toggle".into()],
                            });
                        }
                    }
                    "record" => {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::SpawnCommand {
                                program: "kaze-screen".into(),
                                args: vec!["record-toggle".into()],
                            });
                        }
                    }
                    "session" if *button == PointerButton::Left => {
                        ctx.push_action(ShellAction::SpawnCommand {
                            program: "kaze-shell".into(),
                            args: vec!["msg".into(), "session-menu-toggle".into()],
                        });
                    }
                    _ => {}
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerScroll {
                surface_id,
                target_id,
                delta_y,
                modifiers,
            } => {
                if surface_id == "bar:winmenu" {
                    let Some((entries, out_h)) = self.win_menu.as_ref().map(|menu| {
                        let out_h = ctx
                            .state
                            .outputs
                            .get(&menu.output_name)
                            .map(|o| o.height.max(0) as u32)
                            .unwrap_or(1080);
                        (win_menu_entries(ctx.state, menu), out_h)
                    }) else {
                        return DirtyFlags::NONE;
                    };
                    let cap = visible_row_cap(ctx.state.design.as_ref(), out_h, false);
                    let changed = self
                        .win_menu
                        .as_mut()
                        .is_some_and(|menu| menu.nav.scroll_by(*delta_y, &entries, cap));
                    if changed {
                        self.rebuild(ctx.state);
                        return DirtyFlags::BAR;
                    }
                    return DirtyFlags::NONE;
                }
                if !surface_id.starts_with("bar:") {
                    return DirtyFlags::NONE;
                }
                let mag = if modifiers.shift { 1 } else { 5 };
                let step = if *delta_y < 0.0 { mag } else { -mag };
                if let Some(id) = target_id.strip_prefix("plugin:") {
                    ctx.push_action(ShellAction::PluginAction {
                        id: id.into(),
                        action: "bar_scroll".into(),
                        args: vec![delta_y.to_string()],
                    });
                } else if target_id == "vol" {
                    ctx.push_action(ShellAction::AudioStepVolume(step));
                } else if target_id == "brightness" {
                    ctx.push_action(ShellAction::BacklightStep(step));
                } else if target_id.starts_with("ws:") {
                    let output = surface_id
                        .rsplit(':')
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    ctx.push_action(ShellAction::Wm(WmAction::CycleWorkspace {
                        output,
                        forward: *delta_y > 0.0,
                    }));
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == "bar:winmenu" => {
                let Some((entries, out_h)) = self.win_menu.as_ref().map(|menu| {
                    let out_h = ctx
                        .state
                        .outputs
                        .get(&menu.output_name)
                        .map(|o| o.height.max(0) as u32)
                        .unwrap_or(1080);
                    (win_menu_entries(ctx.state, menu), out_h)
                }) else {
                    return DirtyFlags::NONE;
                };
                let cap = visible_row_cap(ctx.state.design.as_ref(), out_h, false);
                let outcome = self
                    .win_menu
                    .as_mut()
                    .map(|menu| menu.nav.handle_key(key, &entries, false, cap))
                    .unwrap_or(MenuOutcome::Ignored);
                self.apply_win_menu_outcome(outcome, ctx)
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == "bar:winmenu" && self.win_menu.is_some() =>
            {
                self.win_menu = None;
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            SystemEvent::SurfaceClosed { surface_id } if surface_id.starts_with("bar:") => {
                self.hovered_targets.remove(surface_id);
                if let Some(out) = surface_id.rsplit(':').next() {
                    self.peeked_outputs.remove(out);
                }
                self.sync_springs(ctx.state, true);
                self.rebuild(ctx.state);
                DirtyFlags::BAR
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "bar-hide" => match args {
                [] => {
                    ctx.state.hide_all_bars = true;
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: "hidden all bars".into(),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
                [monitor] => {
                    ctx.state.hidden_bars.insert(monitor.clone());
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: format!("hidden bar on {monitor}"),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
                [bar_name, monitor, ..] => {
                    ctx.state
                        .hidden_bars
                        .insert(format!("{bar_name}:{monitor}"));
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: format!("hidden bar {bar_name} on {monitor}"),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
            },
            "bar-show" => match args {
                [] => {
                    ctx.state.hide_all_bars = false;
                    ctx.state.hidden_bars.clear();
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: "shown all bars".into(),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
                [monitor] => {
                    ctx.state.hide_all_bars = false;
                    ctx.state.hidden_bars.remove(monitor);
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: format!("shown bar on {monitor}"),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
                [bar_name, monitor, ..] => {
                    ctx.state.hide_all_bars = false;
                    ctx.state
                        .hidden_bars
                        .remove(&format!("{bar_name}:{monitor}"));
                    self.rebuild(ctx.state);
                    self.sync_demand(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: format!("shown bar {bar_name} on {monitor}"),
                        dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                    }
                }
            },
            "bar-peek" => {
                if ctx.state.layout_preset != LayoutPreset::Ghost {
                    if !ctx.state.fullscreen_outputs.is_empty() {
                        let should_peek = match args.first().map(String::as_str) {
                            Some("on" | "show") => true,
                            Some("off" | "hide") => false,
                            _ => self.peeked_outputs.is_empty(),
                        };
                        if should_peek {
                            self.peeked_outputs = ctx.state.fullscreen_outputs.clone();
                            ctx.push_action(ShellAction::ScheduleTimer {
                                id: GHOST_PEEK_TIMER_ID.to_string(),
                                after_ms: GHOST_PEEK_MS,
                            });
                        } else {
                            self.peeked_outputs.clear();
                            ctx.push_action(ShellAction::CancelTimer {
                                id: GHOST_PEEK_TIMER_ID.to_string(),
                            });
                        }
                        self.rebuild(ctx.state);
                        return IpcResult::Handled {
                            ok: true,
                            message: if should_peek {
                                "peeking fullscreen".into()
                            } else {
                                "restored top layer".into()
                            },
                            dirty: DirtyFlags::BAR,
                        };
                    }
                    return IpcResult::Handled {
                        ok: true,
                        message: format!(
                            "bar visible in {} preset",
                            ctx.state.layout_preset.as_str()
                        ),
                        dirty: DirtyFlags::NONE,
                    };
                }
                let next = match args.first().map(String::as_str) {
                    Some("on" | "show") => true,
                    Some("off" | "hide") => false,
                    _ => !self.ghost_peeking,
                };
                self.ghost_peeking = next;
                if next {
                    ctx.push_action(ShellAction::ScheduleTimer {
                        id: GHOST_PEEK_TIMER_ID.to_string(),
                        after_ms: GHOST_PEEK_MS,
                    });
                } else {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: GHOST_PEEK_TIMER_ID.to_string(),
                    });
                }
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: if next {
                        "peeking".into()
                    } else {
                        "hidden".into()
                    },
                    dirty: DirtyFlags::BAR | DirtyFlags::LAYOUT,
                }
            }
            "display-status" => {
                let mode = args.first().map(String::as_str).unwrap_or("idle");
                let detail = args.get(1).cloned().unwrap_or_default();
                ctx.state.display_status = match mode {
                    "idle" | "off" | "none" | "clear" => DisplayStatus::Idle,
                    "present" | "live" => DisplayStatus::Present { detail },
                    "virtual-share" | "share" => DisplayStatus::VirtualShare { detail },
                    "virtual-control" | "control" => DisplayStatus::VirtualControl { detail },
                    "recording" | "rec" => DisplayStatus::Recording { detail },
                    other => {
                        return IpcResult::Handled {
                            ok: false,
                            message: format!(
                                "unknown display-status '{other}' (expected idle|present|virtual-share|virtual-control|recording)"
                            ),
                            dirty: DirtyFlags::NONE,
                        };
                    }
                };
                self.sync_springs(ctx.state, false);
                self.rebuild(ctx.state);
                self.sync_demand(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: format!("display-status={}", ctx.state.display_status.kind_name()),
                    dirty: DirtyFlags::BAR,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_specs.clone()
    }
}

fn bar_position(anchor: Anchor) -> BarPosition {
    if anchor.contains(Anchor::TOP) && !anchor.contains(Anchor::BOTTOM) {
        BarPosition::Top
    } else if anchor.contains(Anchor::BOTTOM) && !anchor.contains(Anchor::TOP) {
        BarPosition::Bottom
    } else if anchor.contains(Anchor::RIGHT) && !anchor.contains(Anchor::LEFT) {
        BarPosition::Right
    } else {
        BarPosition::Left
    }
}

fn implicit_bar_style(state: &AppState, has_monitor_override: bool) -> LayoutPreset {
    let bar = &state.config.bar;
    // Preset renderers supply their own composition only when using the stock slots.
    if matches!(
        state.layout_preset,
        LayoutPreset::Island | LayoutPreset::Swiss
    ) && (has_monitor_override
        || bar.island_mode
        || !bar.start_slots.is_empty()
        || !bar.center_slots.is_empty()
        || state.config.widget.contains_key("clock")
        || bar.end_slots.as_slice() != kaze_core::BarConfig::DEFAULT_END_SLOTS
        || bar
            .end_slots
            .iter()
            .any(|slot| state.config.widget.contains_key(slot)))
    {
        LayoutPreset::Zentui
    } else {
        state.layout_preset
    }
}

fn find_monitor_override<'a>(
    state: &'a AppState,
    output_name: &str,
) -> Option<&'a BarMonitorOverride> {
    let mid = state.monitor_id(output_name);
    state
        .config
        .bar
        .monitors
        .get(output_name)
        .or_else(|| state.config.bar.monitors.get(&mid))
        .or_else(|| state.config.bar.monitors.get("*"))
}

fn apply_monitor_override(eff: &mut EffectiveBar, ov: &BarMonitorOverride) {
    if let Some(v) = ov.enabled {
        eff.enabled = v;
    }
    if let Some(v) = ov.position {
        eff.position = v;
    }
    if let Some(v) = ov.thickness {
        eff.thickness = v;
    }
    if let Some(v) = ov.length {
        eff.length = v;
    }
    if let Some(v) = ov.margin_edge {
        eff.margin_edge = v;
    }
    if let Some(v) = ov.margin_ends {
        eff.margin_ends = v;
    }
    if let Some(v) = ov.corner_radius {
        eff.corner_radius = v;
    }
    if let Some(v) = ov.exclusive {
        eff.exclusive = v;
    }
    if let Some(v) = ov.layer {
        eff.layer = v;
    }
    if let Some(ref v) = ov.section_mode {
        eff.section_mode = v.clone();
    }
    if let Some(ref v) = ov.start_slots {
        eff.start_slots = v.clone();
    }
    if let Some(ref v) = ov.center_slots {
        eff.center_slots = v.clone();
    }
    if let Some(ref v) = ov.end_slots {
        eff.end_slots = v.clone();
    }
}

fn resolve_bar_layer(
    mode: BarLayerMode,
    ghost_peeking: bool,
    menu_open: bool,
    fullscreen_peeking: bool,
) -> Layer {
    match mode {
        BarLayerMode::Top => Layer::Top,
        BarLayerMode::Overlay => Layer::Overlay,
        BarLayerMode::Auto => {
            if ghost_peeking || menu_open || fullscreen_peeking {
                Layer::Overlay
            } else {
                Layer::Top
            }
        }
    }
}

fn collect_workspaces(state: &AppState, output_name: &str) -> Vec<(i32, bool, bool)> {
    let active_ws = state.active_workspace_for_output(output_name);
    if state.compositor != CompositorKind::Hyprland {
        return state
            .workspaces
            .iter()
            .filter(|ws| ws.monitor.is_empty() || ws.monitor == output_name)
            .map(|ws| (ws.id, ws.id == active_ws, ws.windows > 0 || ws.urgent))
            .collect();
    }
    let mut entries: BTreeMap<i32, bool> = BTreeMap::new();
    for id in 1..=(state.config.bar.persistent_workspaces as i32) {
        entries.insert(id, false);
    }
    for ws in &state.workspaces {
        if ws.id <= 0 {
            continue;
        }
        let on_this_output = ws.monitor.is_empty() || ws.monitor == output_name;
        if on_this_output || entries.contains_key(&ws.id) {
            let entry = entries.entry(ws.id).or_insert(false);
            if ws.windows > 0 {
                *entry = true;
            }
        }
    }
    if active_ws > 0 {
        entries.entry(active_ws).or_insert(false);
    }

    entries
        .into_iter()
        .map(|(id, occupied)| (id, id == active_ws, occupied))
        .collect()
}

fn workspace_label(state: &AppState, id: i32) -> String {
    if state.compositor != CompositorKind::Hyprland {
        if let Some(name) = state
            .workspaces
            .iter()
            .find(|ws| ws.id == id)
            .map(|ws| ws.name.as_str())
            .filter(|name| !name.is_empty())
        {
            return name.chars().take(4).collect();
        }
    }
    id.to_string()
}

fn collect_slot_visuals(
    state: &AppState,
    slot_names: &[String],
    output_name: &str,
) -> Vec<WidgetVisual> {
    let mut out = Vec::new();
    for name in slot_names {
        out.extend(build_widget_visuals(state, name, output_name));
    }
    out
}

fn collect_end_slots(state: &AppState, bar: &EffectiveBar, output: &str) -> Vec<WidgetVisual> {
    let mut slots = collect_slot_visuals(state, &bar.end_slots, output);
    for (id, _) in state
        .plugin_ui
        .iter()
        .filter(|(_, view)| view.bar.is_some())
        .take(8)
    {
        let slot = format!("plugin:{id}");
        if ![&bar.start_slots, &bar.center_slots, &bar.end_slots]
            .into_iter()
            .any(|slots| slots.contains(&slot))
        {
            slots.extend(build_widget_visuals(state, &slot, output));
        }
    }
    slots
}

fn bar_ink(tokens: &DesignTokens, foreground: ForegroundRole) -> Color {
    tokens.color(ColorRole::Foreground(foreground))
}

fn bar_mark(tokens: &DesignTokens, role: AccentRole) -> Color {
    tokens.color(ColorRole::Accent(role, AccentPart::Mark))
}

fn bar_background(tokens: &DesignTokens, opacity: f32) -> Color {
    let clear = panel_background(tokens, ElevationLevel::Level0, Some(opacity));
    let foreground = bar_ink(tokens, ForegroundRole::Muted);
    if tokens.foreground_meets_contrast(foreground, clear, TEXT_CONTRAST) {
        clear
    } else {
        panel_background(tokens, ElevationLevel::Level0, Some(1.0))
    }
}

fn bar_frame(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    radius: f32,
    fill: Color,
    border: bool,
) {
    draw_panel_frame(
        commands,
        tokens,
        rect,
        radius,
        ElevationLevel::Level0,
        fill,
        border,
    );
}

fn widget_frame(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    radius: f32,
    slot: &WidgetVisual,
) {
    if slot.fill.a == 0 && slot.stroke.is_none() {
        return;
    }
    let border = slot.stroke.or_else(|| {
        tokens
            .high_contrast
            .then(|| tokens.color(ColorRole::Border(BorderRole::Control)))
    });
    draw_frame(
        commands,
        rect,
        CornerRadii::uniform(radius),
        slot.fill,
        border.unwrap_or(Color::TRANSPARENT),
        if border.is_some() { HAIRLINE.0 } else { 0 },
        Color::TRANSPARENT,
    );
}

fn push_widget_visual(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    slot: &WidgetVisual,
    slot_rect: Rect,
    icon_rect: Rect,
    label_rect: Option<Rect>,
) {
    let fill = if slot.fill.a == 0 {
        tokens.color(ColorRole::Background(BackgroundRole::Bar))
    } else {
        slot.fill
    };
    let ensure_ink = |ink, threshold| {
        if tokens.foreground_meets_contrast(ink, fill, threshold) {
            ink
        } else {
            tokens.foreground_for(
                ColorRole::Foreground(ForegroundRole::Primary),
                fill,
                threshold,
            )
        }
    };
    let icon_color = ensure_ink(slot.icon_color, MARK_CONTRAST);
    if let Some((w, h, ref rgba)) = slot.image {
        let side = icon_rect.w.min(icon_rect.h);
        let img_rect = Rect::new(
            icon_rect.x + (icon_rect.w - side) * 0.5,
            icon_rect.y + (icon_rect.h - side) * 0.5,
            side,
            side,
        );
        commands.push(PaintCmd::Image {
            rect: img_rect,
            width: w,
            height: h,
            rgba_premul: std::sync::Arc::clone(rgba),
        });
    } else if let Some(kind) = slot.icon {
        draw_icon(commands, icon_rect, kind, icon_color, false, slot.level);
    } else if let Some(ref icon_name) = slot.theme_icon {
        commands.push(PaintCmd::theme_icon(
            icon_rect,
            icon_name.as_str(),
            icon_color,
            Some(IconKind::Windows),
        ));
    } else if let Some(ref mono) = slot.monogram {
        draw_text(
            commands,
            tokens,
            icon_rect,
            mono,
            ensure_ink(slot.icon_color, TEXT_CONTRAST),
            TypeRole::LabelSm,
            TextAlign::Center,
            1,
        );
    }

    if let (Some(lrect), Some(ref txt)) = (label_rect, &slot.label) {
        if lrect.w >= tokens.radius.xs.0 && !txt.is_empty() {
            let align = if slot.icon.is_none() && slot.image.is_none() && slot.monogram.is_none() {
                TextAlign::Center
            } else {
                TextAlign::Left
            };
            let role = if slot.kind == "clock" {
                TypeRole::Clock
            } else if slot.tabular {
                TypeRole::MonoTabular
            } else {
                TypeRole::LabelSm
            };
            draw_text(
                commands,
                tokens,
                lrect,
                txt,
                ensure_ink(slot.text_color, TEXT_CONTRAST),
                role,
                align,
                1,
            );
        }
    }

    if let Some(count) = slot.badge_count.filter(|&count| count > 0) {
        let side = 15.0;
        let badge_w = if count > 9 { 18.0 } else { side };
        let radius = side * 0.5;
        let rect = Rect::new(
            slot_rect.x + slot_rect.w - badge_w,
            slot_rect.y,
            badge_w,
            side,
        );
        let fill = tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Fill));
        let ink = tokens.foreground_for(
            ColorRole::Accent(AccentRole::Accent, AccentPart::OnFill),
            fill,
            TEXT_CONTRAST,
        );
        let text = if count > 9 {
            "9+".into()
        } else {
            count.to_string()
        };
        fill_rect(commands, rect, radius, fill);
        draw_text(
            commands,
            tokens,
            rect,
            text,
            ink,
            TypeRole::Micro,
            TextAlign::Center,
            1,
        );
        return;
    }
    let dot = STATUS_DOT.0;
    for (idx, mark) in slot
        .dots
        .iter()
        .copied()
        .chain(slot.dot)
        .take(3)
        .enumerate()
    {
        draw_status_dot(
            commands,
            tokens,
            Rect::new(
                slot_rect.x + slot_rect.w - dot * (1.5 + idx as f32 * 1.5),
                slot_rect.y + dot * 0.5,
                dot,
                dot,
            ),
            BackgroundRole::Card,
            mark,
        );
    }
}

fn workspace_target(focused: bool, occupied: bool) -> f32 {
    if focused {
        1.0
    } else if occupied {
        0.25
    } else {
        0.0
    }
}

fn workspace_morph(
    springs: Option<&HashMap<i32, Spring>>,
    id: i32,
    focused: bool,
    occupied: bool,
) -> f32 {
    springs.and_then(|springs| springs.get(&id)).map_or_else(
        || workspace_target(focused, occupied),
        |s| s.value.clamp(0.0, 1.0),
    )
}

fn workspace_pill(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    amount: f32,
    label: String,
) {
    let occupied = (amount * 4.0).min(1.0);
    let active = ((amount - 0.25) / 0.75).max(0.0);
    let bar = tokens.color(ColorRole::Background(BackgroundRole::Bar));
    let fill = bar
        .lerp(
            tokens.color(ColorRole::Background(BackgroundRole::Card)),
            occupied,
        )
        .lerp(
            tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Fill)),
            active,
        );
    let foreground = if active > 0.5 {
        ColorRole::Accent(AccentRole::Accent, AccentPart::OnFill)
    } else {
        ColorRole::Foreground(ForegroundRole::Primary)
    };
    let radius = if tokens.geometry.control_radius.0 > 0.0 {
        tokens.radius.pill(rect).0
    } else {
        0.0
    };
    fill_rect(commands, rect, radius, fill);
    draw_text(
        commands,
        tokens,
        rect,
        label,
        tokens.foreground_for(foreground, fill, TEXT_CONTRAST),
        TypeRole::MonoTabular,
        TextAlign::Center,
        1,
    );
}

fn widget_horizontal_width(
    slot: &WidgetVisual,
    cell_h: f32,
    peek_factor: f32,
    font_scale: f32,
) -> (f32, f32) {
    if slot.is_spacer {
        return (10.0, 0.0);
    }
    if slot.visualizer.is_some() {
        return ((cell_h * 1.6).max(40.0), 0.0);
    }
    let has_symbol = slot.icon.is_some() || slot.image.is_some() || slot.monogram.is_some();
    let base_w = if has_symbol { cell_h.max(26.0) } else { 8.0 };
    let full_label_w = slot.label.as_deref().map_or(0.0, |t| {
        let scale = font_scale.min(cell_h * 0.92 / 11.5);
        (t.chars().count() as f32 * 7.1 * scale + 8.0).clamp(18.0, 180.0)
    });
    let shown_label_w = if slot.peek {
        full_label_w * peek_factor.clamp(0.0, 1.0)
    } else {
        full_label_w
    };
    (
        (base_w + shown_label_w).max(cell_h.max(26.0)),
        shown_label_w,
    )
}

fn build_bar_surface(
    state: &AppState,
    output: &OutputInfo,
    bar: &EffectiveBar,
    ws_springs: Option<&HashMap<i32, Spring>>,
    ghost_spring: Option<&Spring>,
    peek_springs: &HashMap<String, Spring>,
    configured_length: Option<u32>,
) -> SurfaceSpec {
    let tokens = &state.design;
    let is_ghost = ghost_spring.is_some();
    let is_vertical = is_ghost || bar.position.is_vertical();
    let is_island_single = !is_ghost && (bar.island_mode || bar.length > 0);
    let click_through_sections = !is_ghost
        && !is_island_single
        && matches!(
            bar.section_mode.trim().to_ascii_lowercase().as_str(),
            "island" | "pills"
        );
    let shift_x = ghost_spring.map_or(0.0, |s| s.value);

    let (anchor, width, height, margin, logical_w, logical_h) = match bar.position {
        BarPosition::Left => {
            if is_island_single {
                let h = if bar.length > 0 {
                    bar.length
                } else {
                    (output.height - bar.margin_ends * 2).max(200) as u32
                };
                (
                    Anchor::LEFT,
                    bar.thickness,
                    h,
                    EdgeInsets {
                        left: bar.margin_edge,
                        ..EdgeInsets::default()
                    },
                    bar.thickness,
                    h,
                )
            } else {
                let lh = configured_length
                    .unwrap_or_else(|| (output.height - bar.margin_ends * 2).max(200) as u32);
                (
                    Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
                    bar.thickness,
                    0,
                    EdgeInsets {
                        top: bar.margin_ends,
                        bottom: bar.margin_ends,
                        left: bar.margin_edge,
                        right: 0,
                    },
                    bar.thickness,
                    lh,
                )
            }
        }
        BarPosition::Right => {
            if is_island_single {
                let h = if bar.length > 0 {
                    bar.length
                } else {
                    (output.height - bar.margin_ends * 2).max(200) as u32
                };
                (
                    Anchor::RIGHT,
                    bar.thickness,
                    h,
                    EdgeInsets {
                        right: bar.margin_edge,
                        ..EdgeInsets::default()
                    },
                    bar.thickness,
                    h,
                )
            } else {
                let lh = configured_length
                    .unwrap_or_else(|| (output.height - bar.margin_ends * 2).max(200) as u32);
                (
                    Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                    bar.thickness,
                    0,
                    EdgeInsets {
                        top: bar.margin_ends,
                        bottom: bar.margin_ends,
                        left: 0,
                        right: bar.margin_edge,
                    },
                    bar.thickness,
                    lh,
                )
            }
        }
        BarPosition::Top => {
            if is_island_single {
                let w = if bar.length > 0 { bar.length } else { 440 };
                (
                    Anchor::TOP,
                    w,
                    bar.thickness,
                    EdgeInsets {
                        top: bar.margin_edge,
                        ..EdgeInsets::default()
                    },
                    w,
                    bar.thickness,
                )
            } else {
                let lw = configured_length
                    .unwrap_or_else(|| (output.width - bar.margin_ends * 2).max(320) as u32);
                (
                    Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                    0,
                    bar.thickness,
                    EdgeInsets {
                        top: bar.margin_edge,
                        bottom: 0,
                        left: bar.margin_ends,
                        right: bar.margin_ends,
                    },
                    lw,
                    bar.thickness,
                )
            }
        }
        BarPosition::Bottom => {
            if is_island_single {
                let w = if bar.length > 0 { bar.length } else { 440 };
                (
                    Anchor::BOTTOM,
                    w,
                    bar.thickness,
                    EdgeInsets {
                        bottom: bar.margin_edge,
                        ..EdgeInsets::default()
                    },
                    w,
                    bar.thickness,
                )
            } else {
                let lw = configured_length
                    .unwrap_or_else(|| (output.width - bar.margin_ends * 2).max(320) as u32);
                (
                    Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                    0,
                    bar.thickness,
                    EdgeInsets {
                        top: 0,
                        bottom: bar.margin_edge,
                        left: bar.margin_ends,
                        right: bar.margin_ends,
                    },
                    lw,
                    bar.thickness,
                )
            }
        }
    };

    let exclusive_zone =
        if !is_ghost && !click_through_sections && bar.exclusive && !is_island_single {
            bar.thickness as i32
        } else {
            -1
        };

    let mut commands = Vec::new();
    let mut hit_targets = Vec::new();
    let mut input_regions = if click_through_sections {
        Some(Vec::new())
    } else {
        None
    };

    let workspaces = collect_workspaces(state, &output.name);
    let start_slots = collect_slot_visuals(state, &bar.start_slots, &output.name);
    let center_slots = collect_slot_visuals(state, &bar.center_slots, &output.name);
    let end_slots = collect_end_slots(state, bar, &output.name);
    let bg = bar_background(tokens, bar.background_opacity);
    let primary = bar_mark(tokens, AccentRole::Accent);
    let secondary = bar_mark(tokens, AccentRole::Success);
    let on_surface = bar_ink(tokens, ForegroundRole::Primary);
    let muted = bar_ink(tokens, ForegroundRole::Muted);

    let pad = tokens.space.scale[2].0;
    let spacing = tokens.geometry.item_gap.0;
    let inner_radius = tokens
        .radius
        .concentric(LogicalPx(bar.corner_radius), LogicalPx(pad))
        .0
        .min(tokens.geometry.control_radius.0);
    let pill_r = bar.corner_radius.min(tokens.geometry.panel_radius.0);
    let has_border = bar.border_width > 0.0;

    let render_slot_slice = |cmds: &mut Vec<PaintCmd>,
                             hits: &mut Vec<HitTarget>,
                             slot: &WidgetVisual,
                             slot_rect: Rect,
                             label_w: f32| {
        if slot.is_spacer {
            return;
        }
        widget_frame(cmds, tokens, slot_rect, inner_radius, slot);
        if let Some(vis_kind) = slot.visualizer {
            render_visualizer(
                cmds,
                slot_rect,
                vis_kind,
                &state.audio_spectrum,
                state.audio_spectrum_phase,
                primary,
                secondary,
            );
            hits.push(HitTarget {
                rect: slot_rect,
                id: slot.target_id.clone(),
            });
            return;
        }
        if let Some(label) = slot
            .label
            .as_deref()
            .filter(|_| is_vertical && slot.kind == "clock")
        {
            let rows: Vec<_> = label.split(':').collect();
            let line = tokens.typography.style(TypeRole::Clock).line_height.0;
            let row_h = (slot_rect.h / rows.len() as f32).min(line);
            let top = slot_rect.y + (slot_rect.h - rows.len() as f32 * row_h) * 0.5;
            for (i, text) in rows.into_iter().enumerate() {
                draw_text(
                    cmds,
                    tokens,
                    Rect::new(slot_rect.x, top + i as f32 * row_h, slot_rect.w, row_h),
                    text,
                    slot.text_color,
                    TypeRole::Clock,
                    TextAlign::Center,
                    1,
                );
            }
            hits.push(HitTarget {
                rect: slot_rect,
                id: slot.target_id.clone(),
            });
            return;
        }
        let icon_zone_w = if label_w > 0.0 {
            slot_rect.h.max(24.0).min(slot_rect.w)
        } else {
            slot_rect.w
        };
        let icon_w = (icon_zone_w * 0.56).clamp(12.0, 17.0);
        let icon_h = (slot_rect.h * 0.54).clamp(10.0, 15.0);
        let icon_rect = Rect::new(
            slot_rect.x + (icon_zone_w - icon_w) * 0.5,
            slot_rect.y + (slot_rect.h - icon_h) * 0.5,
            icon_w,
            icon_h,
        );
        let label_rect = if label_w > 4.0 {
            let lx = if slot.icon.is_some() || slot.image.is_some() || slot.monogram.is_some() {
                slot_rect.x + icon_zone_w
            } else {
                slot_rect.x + 4.0
            };
            Some(Rect::new(
                lx,
                slot_rect.y,
                (slot_rect.x + slot_rect.w - lx - 4.0).max(0.0),
                slot_rect.h,
            ))
        } else {
            None
        };
        push_widget_visual(cmds, tokens, slot, slot_rect, icon_rect, label_rect);
        hits.push(HitTarget {
            rect: slot_rect,
            id: slot.target_id.clone(),
        });
    };

    if is_vertical {
        let bw = logical_w as f32;
        let bh = logical_h as f32;
        let cell_w = (bw - pad * 2.0).max(16.0);
        let cell_h = cell_w.min(30.0);

        if is_ghost {
            bar_frame(
                &mut commands,
                tokens,
                Rect::new(shift_x, 0.0, bw, bh),
                0.0,
                bg,
                has_border,
            );
        }

        // Start cluster: Workspaces + start_slots
        let mut cur_y = pad + bar.border_width;
        for (ws_id, focused, occupied) in &workspaces {
            let morph = workspace_morph(ws_springs, *ws_id, *focused, *occupied);
            let slot_len = 36.0;
            let len = 20.0 + 16.0 * morph;
            let rect = Rect::new(
                pad + shift_x,
                cur_y + (slot_len - len) * 0.5,
                cell_w.min(26.0),
                len,
            );
            let rect = Rect::new(rect.x + (cell_w - rect.w) * 0.5, rect.y, rect.w, rect.h);
            workspace_pill(
                &mut commands,
                tokens,
                rect,
                morph,
                workspace_label(state, *ws_id),
            );
            hit_targets.push(HitTarget {
                rect,
                id: format!("ws:{ws_id}"),
            });
            cur_y += slot_len + spacing;
        }
        for slot in &start_slots {
            let slot_rect = Rect::new(pad + shift_x, cur_y, cell_w, cell_h);
            render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, 0.0);
            cur_y += cell_h + spacing;
        }
        if let Some(ref mut regs) = input_regions {
            let content_end = cur_y - spacing;
            let h =
                (content_end + pad + bar.border_width).max(cell_h + (pad + bar.border_width) * 2.0);
            let pill = Rect::new(0.0, 0.0, bw, h);
            let before = commands.len();
            bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
            let frame_count = commands.len() - before;
            commands.rotate_right(frame_count);
            regs.push(pill);
        }

        // Center cluster
        let center_y = bh * 0.5;
        if center_slots.is_empty() {
            let row_h = (16.0 * state.effective_font_scale).clamp(15.0, 20.0);
            let hh_rect = Rect::new(pad + shift_x, center_y - row_h, cell_w, row_h);
            let mm_rect = Rect::new(pad + shift_x, center_y, cell_w, row_h);
            if let Some(ref mut regs) = input_regions {
                let half_h = (row_h + pad + bar.border_width).max(24.0);
                let pill = Rect::new(0.0, center_y - half_h, bw, half_h * 2.0);
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
            draw_text(
                &mut commands,
                tokens,
                hh_rect,
                state.clock.format_hh(),
                on_surface,
                TypeRole::Clock,
                TextAlign::Center,
                1,
            );
            draw_text(
                &mut commands,
                tokens,
                mm_rect,
                state.clock.format_mm(),
                muted,
                TypeRole::Clock,
                TextAlign::Center,
                1,
            );
            hit_targets.push(HitTarget {
                rect: Rect::new(hh_rect.x, hh_rect.y, cell_w, row_h * 2.0),
                id: "widget:clock".into(),
            });
        } else {
            let total_ch = center_slots.len() as f32 * cell_h
                + center_slots.len().saturating_sub(1) as f32 * spacing;
            let pill_pad = pad + bar.border_width;
            let mut cy = (center_y - total_ch * 0.5).max(cur_y + spacing);
            if let Some(ref mut regs) = input_regions {
                let pill = Rect::new(0.0, (cy - pill_pad).max(0.0), bw, total_ch + pill_pad * 2.0);
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
            for slot in &center_slots {
                let slot_rect = Rect::new(pad + shift_x, cy, cell_w, cell_h);
                render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, 0.0);
                cy += cell_h + spacing;
            }
        }

        // End cluster
        let slot_h = cell_w.min(30.0);
        let total_slots_h =
            end_slots.len() as f32 * slot_h + (end_slots.len().saturating_sub(1)) as f32 * spacing;
        let mut slot_y = (bh - pad - bar.border_width - total_slots_h).max(center_y + 24.0);
        if let Some(ref mut regs) = input_regions {
            let pill_pad = pad + bar.border_width;
            if !end_slots.is_empty() {
                let pill = Rect::new(
                    0.0,
                    (slot_y - pill_pad).max(0.0),
                    bw,
                    total_slots_h + pill_pad * 2.0,
                );
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
        }
        for slot in &end_slots {
            let slot_rect = Rect::new(pad + shift_x, slot_y, cell_w, slot_h);
            render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, 0.0);
            slot_y += slot_h + spacing;
        }
    } else {
        // Horizontal bar
        let bw = logical_w as f32;
        let bh = logical_h as f32;
        let cell_h = (bh - pad * 2.0).max(16.0);
        let ws_len = |id, focused, occupied| {
            20.0 + 16.0 * workspace_morph(ws_springs, id, focused, occupied)
        };

        let metrics = |slot: &WidgetVisual| {
            let key = format!("{}|{}", bar.surface_id, slot.target_id);
            let peek = peek_springs.get(&key).map_or(0.0, |s| s.value);
            widget_horizontal_width(slot, cell_h, peek, state.effective_font_scale)
        };

        // Start cluster
        let start_metrics: Vec<_> = start_slots.iter().map(metrics).collect();
        let ws_total_w = workspaces
            .iter()
            .map(|&(id, focused, occupied)| ws_len(id, focused, occupied))
            .sum::<f32>()
            + workspaces.len().saturating_sub(1) as f32 * spacing;
        let start_extra_w: f32 = start_metrics.iter().map(|(w, _)| *w).sum::<f32>()
            + start_metrics.len().saturating_sub(1) as f32 * spacing
            + if !workspaces.is_empty() && !start_metrics.is_empty() {
                spacing
            } else {
                0.0
            };
        if let Some(ref mut regs) = input_regions {
            let pill_pad = pad + bar.border_width;
            let pill = Rect::new(
                0.0,
                0.0,
                (pill_pad * 2.0 + ws_total_w + start_extra_w).max(40.0),
                bh,
            );
            bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
            regs.push(pill);
        }

        let mut cur_x = pad + bar.border_width;
        for &(ws_id, focused, occupied) in &workspaces {
            let rect = Rect::new(cur_x, pad, ws_len(ws_id, focused, occupied), cell_h);
            let morph = workspace_morph(ws_springs, ws_id, focused, occupied);
            workspace_pill(
                &mut commands,
                tokens,
                rect,
                morph,
                workspace_label(state, ws_id),
            );
            hit_targets.push(HitTarget {
                rect,
                id: format!("ws:{ws_id}"),
            });
            cur_x += rect.w + spacing;
        }
        for (slot, &(w, label_w)) in start_slots.iter().zip(&start_metrics) {
            let slot_rect = Rect::new(cur_x, pad, w, cell_h);
            render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, label_w);
            cur_x += w + spacing;
        }

        // Center cluster
        let center_metrics: Vec<_> = center_slots.iter().map(metrics).collect();
        let center_right = if center_slots.is_empty() {
            let clock_w = 60.0 * state.effective_font_scale.min(cell_h * 0.92 / 12.0);
            let clock_rect = Rect::new((bw - clock_w) * 0.5, pad, clock_w, cell_h);
            let pill_pad = pad + bar.border_width;
            if let Some(ref mut regs) = input_regions {
                let pill = Rect::new(clock_rect.x - pill_pad, 0.0, clock_w + pill_pad * 2.0, bh);
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
            draw_text(
                &mut commands,
                tokens,
                clock_rect,
                state.clock.format_hh_mm(),
                on_surface,
                TypeRole::Clock,
                TextAlign::Center,
                1,
            );
            hit_targets.push(HitTarget {
                rect: clock_rect,
                id: "widget:clock".into(),
            });
            clock_rect.x + clock_rect.w
        } else {
            let total_cw: f32 = center_metrics.iter().map(|(w, _)| *w).sum::<f32>()
                + center_slots.len().saturating_sub(1) as f32 * spacing;
            let pill_pad = pad + bar.border_width;
            let mut cx = ((bw - total_cw) * 0.5).max(cur_x + 8.0);
            if let Some(ref mut regs) = input_regions {
                let pill = Rect::new(cx - pill_pad, 0.0, total_cw + pill_pad * 2.0, bh);
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
            for (slot, &(w, label_w)) in center_slots.iter().zip(&center_metrics) {
                let slot_rect = Rect::new(cx, pad, w, cell_h);
                render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, label_w);
                cx += w + spacing;
            }
            cx
        };

        // End cluster
        let end_metrics: Vec<_> = end_slots.iter().map(metrics).collect();
        let total_slots_w: f32 = end_metrics.iter().map(|(w, _)| *w).sum::<f32>()
            + (end_slots.len().saturating_sub(1)) as f32 * spacing;
        let mut slot_x = (bw - pad - bar.border_width - total_slots_w).max(center_right + 8.0);
        if let Some(ref mut regs) = input_regions {
            let pill_pad = pad + bar.border_width;
            if !end_slots.is_empty() {
                let pill = Rect::new(
                    (slot_x - pill_pad).max(0.0),
                    0.0,
                    (total_slots_w + pill_pad * 2.0).min(bw),
                    bh,
                );
                bar_frame(&mut commands, tokens, pill, pill_r, bg, has_border);
                regs.push(pill);
            }
        }
        for (slot, &(w, label_w)) in end_slots.iter().zip(&end_metrics) {
            let slot_rect = Rect::new(slot_x, pad, w, cell_h);
            render_slot_slice(&mut commands, &mut hit_targets, slot, slot_rect, label_w);
            slot_x += w + spacing;
        }
    }

    if !is_ghost && !click_through_sections {
        let before = commands.len();
        bar_frame(
            &mut commands,
            tokens,
            Rect::new(0.0, 0.0, logical_w as f32, logical_h as f32),
            bar.corner_radius,
            bg,
            has_border,
        );
        let frame_count = commands.len() - before;
        commands.rotate_right(frame_count);
    }

    let animating = ghost_spring.is_some_and(|s| !s.is_settled());

    SurfaceSpec {
        id: bar.surface_id.clone(),
        namespace: bar.namespace.clone(),
        output: Some(output.name.clone()),
        layer: Layer::Top,
        keyboard_interactivity: KeyboardMode::None,
        anchor,
        exclusive_zone,
        width,
        height,
        margin: if is_ghost {
            EdgeInsets {
                top: 8,
                bottom: 8,
                left: 0,
                right: 0,
            }
        } else {
            margin
        },
        corner_radius: if is_ghost || click_through_sections {
            0.0
        } else {
            bar.corner_radius
        },
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating,
        input_regions,
        ime_cursor_rect: None,
        track_pointer_motion: true,
    }
}

/// Minimal split-corner top bar paired with Dynamic Island in the `island` preset.
fn build_island_bar_surface(
    state: &AppState,
    output: &OutputInfo,
    bar: &EffectiveBar,
    ws_springs: Option<&HashMap<i32, Spring>>,
) -> SurfaceSpec {
    let tokens = &state.design;
    let is_notch = state.config.island.style == kaze_core::IslandStyle::Notch;
    let bg = bar_background(tokens, bar.background_opacity);

    let bar_h = if is_notch { 30u32 } else { 34u32 };
    let margin_x = if is_notch { 0i32 } else { 10i32 };
    let margin_top = if is_notch { 0i32 } else { 8i32 };
    let logical_w = (output.width - margin_x * 2).max(400) as f32;
    let bh = bar_h as f32;
    let pill_r = bh * 0.5;
    let pad = if is_notch { 10.0f32 } else { 6.0f32 };
    let spacing = 4.0f32;

    let workspaces = collect_workspaces(state, &output.name);
    let end_slots = collect_end_slots(state, bar, &output.name);

    let mut commands = Vec::new();
    let mut hit_targets = Vec::new();
    let mut input_regions = Vec::new();

    if is_notch {
        bar_frame(
            &mut commands,
            tokens,
            Rect::new(0.0, 0.0, logical_w, bh),
            tokens.radius.none.0,
            bg,
            true,
        );
    }

    let ws_size = if is_notch { 22.0f32 } else { 24.0f32 };
    let morph = |id, focused, occupied| workspace_morph(ws_springs, id, focused, occupied);
    let left_w = pad * 2.0
        + workspaces
            .iter()
            .map(|&(id, focused, occupied)| 20.0 + 16.0 * morph(id, focused, occupied))
            .sum::<f32>()
        + workspaces.len().saturating_sub(1) as f32 * spacing;
    let left_pill = Rect::new(0.0, 0.0, left_w, bh);
    if !is_notch {
        bar_frame(
            &mut commands,
            tokens,
            left_pill,
            pill_r.min(tokens.geometry.panel_radius.0),
            bg,
            true,
        );
    }
    input_regions.push(left_pill);

    let mut cur_x = pad;
    let cell_y = (bh - ws_size) * 0.5;
    for &(ws_id, focused, occupied) in &workspaces {
        let amount = morph(ws_id, focused, occupied);
        let rect = Rect::new(cur_x, cell_y, 20.0 + 16.0 * amount, ws_size);
        workspace_pill(
            &mut commands,
            tokens,
            rect,
            amount,
            workspace_label(state, ws_id),
        );
        hit_targets.push(HitTarget {
            rect,
            id: format!("ws:{ws_id}"),
        });
        cur_x += rect.w + spacing;
    }

    let slot_size = if is_notch { 22.0f32 } else { 24.0f32 };
    let right_w = pad * 2.0
        + end_slots.len().max(1) as f32 * slot_size
        + end_slots.len().saturating_sub(1) as f32 * spacing;
    let right_x = (logical_w - right_w).max(left_w + 160.0);
    let right_pill = Rect::new(right_x, 0.0, right_w, bh);
    if !is_notch {
        bar_frame(
            &mut commands,
            tokens,
            right_pill,
            pill_r.min(tokens.geometry.panel_radius.0),
            bg,
            true,
        );
    }
    input_regions.push(right_pill);

    let mut sx = right_x + pad;
    let sy = (bh - slot_size) * 0.5;
    for slot in &end_slots {
        let slot_rect = Rect::new(sx, sy, slot_size, slot_size);
        widget_frame(
            &mut commands,
            tokens,
            slot_rect,
            tokens.geometry.control_radius.0,
            slot,
        );
        let icon_w = 13.0f32;
        let icon_h = 12.0f32;
        let icon_rect = Rect::new(
            slot_rect.x + (slot_rect.w - icon_w) * 0.5,
            slot_rect.y + (slot_rect.h - icon_h) * 0.5,
            icon_w,
            icon_h,
        );
        push_widget_visual(&mut commands, tokens, slot, slot_rect, icon_rect, None);
        hit_targets.push(HitTarget {
            rect: slot_rect,
            id: slot.target_id.clone(),
        });
        sx += slot_size + spacing;
    }

    SurfaceSpec {
        id: bar.surface_id.clone(),
        namespace: bar.namespace.clone(),
        output: Some(output.name.clone()),
        layer: Layer::Top,
        keyboard_interactivity: KeyboardMode::None,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        exclusive_zone: if is_notch {
            bar_h as i32
        } else {
            (bar_h as i32) + 4
        },
        width: 0,
        height: bar_h,
        margin: EdgeInsets {
            top: margin_top,
            bottom: 0,
            left: margin_x,
            right: margin_x,
        },
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: Some(input_regions),
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

/// Slim 30px typographic bar with native tray icons (`swiss` preset).
fn build_swiss_bar_surface(
    state: &AppState,
    output: &OutputInfo,
    bar: &EffectiveBar,
) -> SurfaceSpec {
    let design = &state.design;
    let bg = bar_background(design, bar.background_opacity);
    let hairline = design.color(ColorRole::Border(BorderRole::Divider));
    let primary = bar_mark(design, AccentRole::Accent);
    let secondary = bar_mark(design, AccentRole::Success);
    let tertiary = bar_mark(design, AccentRole::Warning);
    let error_col = bar_mark(design, AccentRole::Danger);
    let on_surface = bar_ink(design, ForegroundRole::Primary);
    let muted = bar_ink(design, ForegroundRole::Muted);

    let bar_h = design.geometry.bar_thickness.0 as u32;
    let bh = bar_h as f32;
    let bw = output.width.max(480) as f32;
    let bottom_bar = bar.position == BarPosition::Bottom;
    let item_y = if bottom_bar { 1.0 } else { 0.0 };

    let mut commands = Vec::new();
    let mut hit_targets = Vec::new();

    bar_frame(
        &mut commands,
        design,
        Rect::new(0.0, 0.0, bw, bh),
        design.radius.none.0,
        bg,
        false,
    );
    let hairline_y = if bottom_bar { 0.0 } else { bh - 0.5 };
    draw_hairline(
        &mut commands,
        Rect::new(0.0, hairline_y, bw, 0.0),
        false,
        hairline,
    );

    let workspaces = collect_workspaces(state, &output.name);
    let mut cur_x = 14.0f32;
    for (idx, (ws_id, focused, occupied)) in workspaces.iter().enumerate() {
        if idx > 0 {
            let sep_rect = Rect::new(cur_x, item_y, 14.0, bh - 1.0);
            draw_text(
                &mut commands,
                design,
                sep_rect,
                "/".to_string(),
                muted,
                TypeRole::LabelSm,
                TextAlign::Center,
                1,
            );
            cur_x += 14.0;
        }
        let label = if state.compositor == CompositorKind::Hyprland {
            format!("{ws_id:02}")
        } else {
            workspace_label(state, *ws_id)
        };
        let cell_w = 24.0f32;
        let rect = Rect::new(cur_x, item_y, cell_w, bh - 1.0);
        let color = if *focused {
            primary
        } else if *occupied {
            on_surface
        } else {
            muted
        };
        draw_text(
            &mut commands,
            design,
            rect,
            label,
            color,
            TypeRole::MonoTabular,
            TextAlign::Center,
            1,
        );
        if *focused {
            let ind_y = if bottom_bar { 2.0 } else { bh - 2.0 };
            draw_hairline(
                &mut commands,
                Rect::new(cur_x + 2.0, ind_y, cell_w - 4.0, 0.0),
                false,
                primary,
            );
        }
        hit_targets.push(HitTarget {
            rect,
            id: format!("ws:{ws_id}"),
        });
        cur_x += cell_w;
    }

    let clock_w = 96.0f32;
    let clock_rect = Rect::new((bw - clock_w) * 0.5, item_y, clock_w, bh - 1.0);
    draw_text(
        &mut commands,
        design,
        clock_rect,
        state.clock.format_hh_mm(),
        on_surface,
        TypeRole::Clock,
        TextAlign::Center,
        1,
    );
    hit_targets.push(HitTarget {
        rect: clock_rect,
        id: "widget:clock".into(),
    });

    let mut tokens: Vec<(String, String, Color)> = Vec::new();
    if state.display_status.is_active() {
        let (txt, col) = match &state.display_status {
            DisplayStatus::Present { .. } => ("LIVE", primary),
            DisplayStatus::VirtualShare { .. } => ("SHARE", secondary),
            DisplayStatus::VirtualControl { .. } => ("CTRL", primary),
            DisplayStatus::Recording { .. } => ("REC", error_col),
            DisplayStatus::Idle => ("", muted),
        };
        if !txt.is_empty() {
            tokens.push(("display".into(), txt.into(), col));
        }
    }
    if state.network.available && state.network.connected {
        let txt = match state.network.kind {
            NetworkKind::Wifi => format!("WIFI {}%", state.network.strength),
            NetworkKind::Ethernet => "ETH".into(),
            NetworkKind::Disconnected => "OFFLINE".into(),
        };
        tokens.push(("net".into(), txt, on_surface));
    } else {
        tokens.push(("net".into(), "NET OFF".into(), muted));
    }
    if state.audio.muted {
        tokens.push(("vol".into(), "VOL MUTE".into(), error_col));
    } else {
        tokens.push((
            "vol".into(),
            format!("VOL {}%", state.audio.volume_pct),
            on_surface,
        ));
    }
    if state.battery.present {
        let col = if state.battery.charging {
            secondary
        } else if state.battery.low {
            error_col
        } else {
            on_surface
        };
        let chg = if state.battery.charging { "+" } else { "" };
        tokens.push((
            "bat".into(),
            format!("BAT {}%{chg}", state.battery.percentage),
            col,
        ));
    }
    if state.dnd {
        tokens.push(("notifications".into(), "DND".into(), tertiary));
    } else if state.unread_notifications > 0 {
        tokens.push((
            "notifications".into(),
            format!("MSG {}", state.unread_notifications),
            primary,
        ));
    }
    tokens.push((
        "cc".into(),
        "CC".into(),
        if state.cc_open { primary } else { muted },
    ));

    let mut right_edge = bw - 14.0;
    for (idx, (id, text, color)) in tokens.into_iter().rev().enumerate() {
        if idx > 0 {
            right_edge -= 8.0;
            draw_hairline(
                &mut commands,
                Rect::new(right_edge, 7.0, 0.0, bh - 15.0),
                true,
                hairline,
            );
            right_edge -= 8.0;
        }
        let token_w = (text.len() as f32 * 7.6 + 6.0).max(34.0);
        let x = (right_edge - token_w).max(clock_rect.x + clock_rect.w + 8.0);
        let rect = Rect::new(x, item_y, token_w, bh - 1.0);
        draw_text(
            &mut commands,
            design,
            rect,
            text,
            color,
            TypeRole::LabelSm,
            TextAlign::Center,
            1,
        );
        hit_targets.push(HitTarget { rect, id });
        right_edge = x;
    }
    for item in build_widget_visuals(state, "tray", &output.name) {
        let x = right_edge - 30.0;
        if x < clock_rect.x + clock_rect.w + 8.0 {
            break;
        }
        let rect = Rect::new(x, item_y, 26.0, bh - 1.0);
        push_widget_visual(&mut commands, design, &item, rect, rect, None);
        hit_targets.push(HitTarget {
            rect,
            id: item.target_id,
        });
        right_edge = x;
    }

    SurfaceSpec {
        id: bar.surface_id.clone(),
        namespace: bar.namespace.clone(),
        output: Some(output.name.clone()),
        layer: Layer::Top,
        keyboard_interactivity: KeyboardMode::None,
        anchor: if bottom_bar {
            Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT
        } else {
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT
        },
        exclusive_zone: if bar.exclusive { bar_h as i32 } else { -1 },
        width: 0,
        height: bar_h,
        margin: EdgeInsets::default(),
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

fn has_win_menu_actions(caps: &kaze_core::compositor::CompositorCapabilities) -> bool {
    caps.window_fullscreen || caps.window_float || caps.window_pin || caps.window_close
}

fn win_menu_entries(state: &AppState, menu: &WinMenuState) -> Vec<MenuEntry> {
    let caps = &state.capabilities;
    let mut entries = Vec::with_capacity(5);
    if caps.window_fullscreen {
        entries.push(MenuEntry::Action {
            id: "winmenu:fullscreen".into(),
            label: if menu.fullscreen {
                "Exit Fullscreen".into()
            } else {
                "Fullscreen".into()
            },
            icon: Some(IconKind::FitScreen),
            shortcut: None,
            toggle: MenuToggle::Check(menu.fullscreen),
            danger: false,
            enabled: true,
            has_submenu: false,
        });
    }
    if caps.window_float {
        entries.push(MenuEntry::Action {
            id: "winmenu:float".into(),
            label: if menu.floating {
                "Tile".into()
            } else {
                "Float".into()
            },
            icon: Some(IconKind::Windows),
            shortcut: None,
            toggle: MenuToggle::Check(menu.floating),
            danger: false,
            enabled: true,
            has_submenu: false,
        });
    }
    if caps.window_pin {
        entries.push(MenuEntry::Action {
            id: "winmenu:pin".into(),
            label: if menu.pinned {
                "Unpin".into()
            } else {
                "Pin".into()
            },
            icon: Some(IconKind::Pin),
            shortcut: None,
            toggle: MenuToggle::Check(menu.pinned),
            danger: false,
            enabled: true,
            has_submenu: false,
        });
    }
    if caps.window_close {
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Action {
            id: "winmenu:close".into(),
            label: "Close Window".into(),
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

fn build_win_menu_surface(
    state: &AppState,
    output: &OutputInfo,
    menu: &WinMenuState,
) -> Option<SurfaceSpec> {
    let entries = win_menu_entries(state, menu);
    if !entries
        .iter()
        .any(|entry| matches!(entry, MenuEntry::Action { .. }))
    {
        return None;
    }
    let output_span = if menu.bar_edge.position.is_vertical() {
        output.height
    } else {
        output.width
    };
    let align = match menu.anchor_offset {
        Some(pos) => MenuBarAlign::Pointer { pos, output_span },
        None => MenuBarAlign::Start,
    };
    Some(build_menu_surface(
        state,
        MenuBuildParams {
            id: "bar:winmenu",
            namespace: "kaze-bar-menu",
            output_name: Some(output.name.clone()),
            output_height: output.height.max(0) as u32,
            entries: &entries,
            header_back: None,
            nav: &menu.nav,
            anchor: MenuAnchor::Bar {
                bar: Some(menu.bar_edge),
                align,
            },
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::surface::DesignPaint;
    use kaze_core::{BarInstanceConfig, Config, OutputInfo, WidgetInstanceConfig, WindowGeometry};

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
    fn notch_style_switch_repaints_the_split_bar_as_a_flush_bezel() {
        let mut state = AppState::new(Config::default());
        state.layout_preset = LayoutPreset::Island;
        state.refresh_design();
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = BarExtension::new();
        ext.on_init(&mut ctx);
        assert!(ext.surfaces()[0].margin.top > 0);
        ctx.state.config.island.style = kaze_core::IslandStyle::Notch;
        ext.on_event(&SystemEvent::IslandStyleChanged, &mut ctx);
        assert_eq!(ext.surfaces()[0].margin.top, 0);
        assert!(ext.surfaces()[0].commands.iter().any(
            |cmd| matches!(cmd, PaintCmd::Design(DesignPaint::Frame { rect, radii, .. }) if rect.w == 1920.0 && *radii == CornerRadii::default())
        ));
    }

    #[test]
    fn focused_workspace_pill_uses_only_a_contrasting_fill_and_label() {
        for (preset, rect, expected_radius) in [
            (LayoutPreset::Zentui, Rect::new(0.0, 0.0, 26.0, 36.0), 13.0),
            (LayoutPreset::Island, Rect::new(0.0, 0.0, 36.0, 24.0), 12.0),
            (LayoutPreset::Swiss, Rect::new(0.0, 0.0, 36.0, 24.0), 0.0),
        ] {
            for mode in [kaze_core::ThemeMode::Dark, kaze_core::ThemeMode::Light] {
                let mut state = AppState::new(Config::default());
                state.layout_preset = preset;
                state.theme_mode = mode;
                state.refresh_design();
                let tokens = &state.design;
                let mut commands = Vec::new();
                workspace_pill(&mut commands, tokens, rect, 1.0, "1".into());
                let [PaintCmd::Design(DesignPaint::Frame { fill, radii, .. }), PaintCmd::Design(DesignPaint::Text { color, .. })] =
                    commands.as_slice()
                else {
                    panic!("expected only the workspace pill and label");
                };
                assert_eq!(*radii, CornerRadii::uniform(expected_radius));
                assert_eq!(
                    *fill,
                    tokens.color(ColorRole::Accent(AccentRole::Accent, AccentPart::Fill))
                );
                assert!(tokens.foreground_meets_contrast(*color, *fill, TEXT_CONTRAST));
            }
        }
    }

    #[test]
    fn workspace_geometry_and_hit_targets_morph_together_and_settle() {
        for (preset, position) in [
            (LayoutPreset::Island, BarPosition::Top),
            (LayoutPreset::Zentui, BarPosition::Left),
            (LayoutPreset::Zentui, BarPosition::Top),
        ] {
            let mut state = AppState::new(Config::default());
            state.compositor = CompositorKind::Hyprland;
            state.layout_preset = preset;
            state.config.bar.position = position;
            state
                .outputs
                .insert("Virtual-1".into(), virtual_out("Virtual-1"));
            let mut ctx = ShellContext::new(&mut state);
            let mut ext = BarExtension::new();
            ext.on_init(&mut ctx);
            let length = |ext: &BarExtension| {
                let spec = &ext.surfaces()[0];
                let r = spec
                    .hit_targets
                    .iter()
                    .find(|hit| hit.id == "ws:2")
                    .expect("workspace hit")
                    .rect;
                if position.is_vertical() {
                    r.h
                } else {
                    r.w
                }
            };
            assert_eq!(length(&ext), 20.0);
            ctx.state.active_workspace_id = 2;
            ext.on_event(
                &SystemEvent::WorkspaceChanged {
                    id: 2,
                    name: "2".into(),
                },
                &mut ctx,
            );
            assert!(ext.surfaces()[0].animating);
            let tick = SystemEvent::FrameTick {
                surface_id: "bar:Virtual-1".into(),
                dt_secs: 1.0 / 60.0,
            };
            ext.on_event(&tick, &mut ctx);
            assert!((20.0..36.0).contains(&length(&ext)));
            for _ in 0..60 {
                ext.on_event(&tick, &mut ctx);
            }
            assert_eq!(length(&ext), 36.0);
            assert!(!ext.surfaces()[0].animating);
            if position.is_vertical() {
                let ws_rect = |ext: &BarExtension, id: &str| {
                    ext.surfaces()[0]
                        .hit_targets
                        .iter()
                        .find(|hit| hit.id == id)
                        .expect("workspace hit")
                        .rect
                };
                let ws2_before = ws_rect(&ext, "ws:2");
                ctx.state.active_workspace_id = 3;
                ext.on_event(
                    &SystemEvent::WorkspaceChanged {
                        id: 3,
                        name: "3".into(),
                    },
                    &mut ctx,
                );
                for _ in 0..60 {
                    ext.on_event(&tick, &mut ctx);
                }
                let ws3_after = ws_rect(&ext, "ws:3");
                assert!(ws3_after.y - (ws2_before.y + ws2_before.h) >= 4.0);
            }
        }
    }

    #[test]
    fn share_bar_is_flush_to_the_edge_and_stays_hidden_only_by_output_request() {
        let mut state = AppState::new(Config::default());
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        state
            .outputs
            .insert("HDMI-A-1".into(), virtual_out("HDMI-A-1"));
        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        assert_eq!(ext.surfaces().len(), 2);
        let share = virtual_out("kaze-share");
        ctx.state.outputs.insert(share.name.clone(), share.clone());
        ext.on_event(&SystemEvent::OutputAdded(share.clone()), &mut ctx);
        assert_eq!(ext.surfaces().len(), 3);
        for preset in LayoutPreset::ALL {
            ctx.state.layout_preset = preset;
            ext.on_event(&SystemEvent::LayoutPresetChanged(preset), &mut ctx);
            let spec = ext
                .surfaces()
                .into_iter()
                .find(|s| s.namespace == "kaze-bar-kaze-share")
                .expect("share bar");
            assert_eq!(spec.output.as_deref(), Some("kaze-share"));
            assert_eq!(spec.margin, EdgeInsets::default());
            assert_eq!(spec.exclusive_zone, -1);
            assert!(spec.width == 0 || spec.height == 0);
        }
        ctx.state.layout_preset = LayoutPreset::Swiss;
        ext.on_event(
            &SystemEvent::LayoutPresetChanged(LayoutPreset::Swiss),
            &mut ctx,
        );
        ext.on_ipc("bar-hide", std::slice::from_ref(&share.name), &mut ctx);
        assert_eq!(ext.surfaces().len(), 2);
        ctx.state.outputs.remove(&share.name);
        ext.on_event(
            &SystemEvent::OutputRemoved {
                name: share.name.clone(),
            },
            &mut ctx,
        );
        ctx.state.outputs.insert(share.name.clone(), share.clone());
        ext.on_event(&SystemEvent::OutputAdded(share.clone()), &mut ctx);
        assert_eq!(ext.surfaces().len(), 2);
        ext.on_ipc("bar-show", &[share.name], &mut ctx);
        assert_eq!(ext.surfaces().len(), 3);
    }

    #[test]
    fn pointer_clicks_and_scroll_emit_expected_actions() {
        use kaze_core::KeyModifiers;
        let mut state = AppState::new(Config::default());
        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);

        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "bar:Virtual-1".into(),
                target_id: "ws:3".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert_eq!(ctx.actions, vec![ShellAction::Wm(WmAction::Workspace(3))]);

        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "bar:Virtual-1".into(),
                target_id: "net".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SpawnDetachedApp {
                program: "kaze-tui".into(),
                args: vec!["wifi".into()],
            }]
        );

        for (shift, delta_y, step) in [(false, -1.0, 5), (true, -1.0, 1), (true, 1.0, -1)] {
            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerScroll {
                    surface_id: "bar:Virtual-1".into(),
                    target_id: "vol".into(),
                    delta_y,
                    modifiers: KeyModifiers {
                        shift,
                        ..Default::default()
                    },
                },
                &mut ctx,
            );
            assert_eq!(ctx.actions, vec![ShellAction::AudioStepVolume(step)]);
        }

        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "bar:Virtual-1".into(),
                target_id: "vol".into(),
                button: PointerButton::Right,
            },
            &mut ctx,
        );
        assert_eq!(ctx.actions, vec![ShellAction::AudioToggleMute]);

        // Middle-click jumps to settings for widget instance
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "bar:Virtual-1".into(),
                target_id: "widget:clock-utc".into(),
                button: PointerButton::Middle,
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SettingsOpen("widget:clock-utc".into())]
        );
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: "bar:Virtual-1".into(),
                target_id: BAR_BACKGROUND.into(),
                button: PointerButton::Middle,
            },
            &mut ctx,
        );
        assert_eq!(ctx.actions, [ShellAction::SettingsOpen("bar".into())]);
    }

    #[test]
    fn right_clock_on_stretched_top_bar_opens_calendar() {
        let cfg = Config::parse_toml(
            r#"
            [[bar.bars]]
            id = "bar-top"
            monitor = "Virtual-1"
            position = "top"
            layer = "auto"
            widgets_right = ["clock-utc", "clock-local"]
            [[bar.bars]]
            id = "bar-bottom"
            monitor = "Virtual-1"
            position = "bottom"
            [[bar.bars]]
            id = "bar-left"
            monitor = "Virtual-1"
            position = "left"
            [[bar.bars]]
            id = "bar-right"
            monitor = "Virtual-1"
            position = "right"
            [[bar.bars]]
            id = "bar-v2"
            monitor = "Virtual-2"
            position = "top"
            [widgets.clock-utc]
            type = "clock"
            timezone = "UTC"
            [widgets.clock-local]
            type = "clock"
            "#,
        )
        .expect("bar config");
        let mut state = AppState::new(cfg);
        for name in ["Virtual-1", "Virtual-2"] {
            state.outputs.insert(name.into(), virtual_out(name));
        }
        let id = "bar:bar-top:Virtual-1";
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = BarExtension::new();
        ext.on_init(&mut ctx);
        ext.on_event(
            &SystemEvent::SurfaceResized {
                surface_id: id.into(),
                width: 1904,
                height: 42,
            },
            &mut ctx,
        );
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 5);
        assert!(specs.iter().all(|s| s.layer == Layer::Top));
        let top = specs.iter().find(|s| s.id == id).expect("top bar");
        assert_eq!(top.namespace, "kaze-bar-bar-top-Virtual-1");
        let hit = top
            .hit_targets
            .iter()
            .find(|hit| hit.rect.contains(1880.0, 21.0))
            .expect("right clock hit");
        assert_eq!(hit.id, "widget:clock-local");
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: id.into(),
                target_id: hit.id.clone(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.actions,
            [ShellAction::InvokeCommand {
                cmd: "cc-open".into(),
                args: vec!["calendar".into(), "Virtual-1".into()]
            }]
        );
        for (open, layer) in [(true, Layer::Overlay), (false, Layer::Top)] {
            ctx.state.cc_open = open;
            ext.on_event(&SystemEvent::ControlCenterChanged(open), &mut ctx);
            assert!(ext.surfaces().iter().all(|s| s.layer == layer));
        }
    }

    #[test]
    fn multi_bar_and_click_through_section_mode_and_layer_auto() {
        let mut cfg = Config::default();
        cfg.bar.bars = vec![
            BarInstanceConfig {
                id: "top-pills".into(),
                position: BarPosition::Top,
                section_mode: "pills".into(),
                start_slots: vec!["launcher".into()],
                center_slots: vec!["clock-utc".into()],
                end_slots: vec![
                    "keyboard_layout".into(),
                    "control-center".into(),
                    "clock-local".into(),
                ],
                ..BarInstanceConfig::default()
            },
            BarInstanceConfig {
                id: "bottom-bar".into(),
                position: BarPosition::Bottom,
                end_slots: vec!["notifications".into()],
                ..BarInstanceConfig::default()
            },
            BarInstanceConfig {
                id: "left".into(),
                position: BarPosition::Left,
                ..BarInstanceConfig::default()
            },
            BarInstanceConfig {
                id: "right".into(),
                position: BarPosition::Right,
                ..BarInstanceConfig::default()
            },
        ];
        cfg.layout.preset = LayoutPreset::Swiss;
        cfg.bar
            .keyboard_aliases
            .insert("bamboo".into(), "VI".into());
        cfg.widget.insert(
            "clock-utc".into(),
            WidgetInstanceConfig {
                widget_type: "clock".into(),
                timezone: "UTC".into(),
                ..WidgetInstanceConfig::default()
            },
        );

        cfg.widget.insert(
            "clock-local".into(),
            WidgetInstanceConfig {
                widget_type: "clock".into(),
                ..WidgetInstanceConfig::default()
            },
        );
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.keyboard.layout_raw = "bamboo".into();
        state.keyboard.layout_label = "VI".into();

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 4);
        assert_eq!(bar_position(specs[0].anchor), BarPosition::Top);
        assert_eq!(bar_position(specs[1].anchor), BarPosition::Bottom);
        for side in &specs[2..] {
            assert!(side.margin.top >= specs[0].margin.top + specs[0].height as i32);
        }
        assert!(specs
            .iter()
            .any(|s| bar_position(s.anchor) == BarPosition::Left));
        assert!(specs
            .iter()
            .any(|s| bar_position(s.anchor) == BarPosition::Right));
        let top = specs
            .iter()
            .find(|s| s.id == "bar:top-pills:DP-1")
            .expect("top bar");
        let regs = top
            .input_regions
            .as_ref()
            .expect("pills mode exposes click-through regions");
        assert_eq!(regs.len(), 3);
        assert!(!regs.iter().any(|r| r.contains(500.0, 20.0)));
        assert_eq!(top.layer, Layer::Top);
        let x = (state.outputs["DP-1"].width - top.margin.left - top.margin.right - 24) as f32;
        let y = top.height as f32 / 2.0;
        assert!(regs.iter().any(|r| r.contains(x, y)));
        assert_eq!(
            top.hit_targets
                .iter()
                .find(|hit| hit.rect.contains(x, y))
                .map(|hit| hit.id.as_str()),
            Some("widget:clock-local"),
        );
        let mut ctx = ShellContext::new(&mut state);
        let narrowed_width = x as u32 - 76;
        ext.on_event(
            &SystemEvent::SurfaceResized {
                surface_id: top.id.clone(),
                width: narrowed_width,
                height: top.height,
            },
            &mut ctx,
        );
        let resized = ext.surfaces();
        let top = resized
            .iter()
            .find(|spec| spec.id == top.id)
            .expect("resized top bar");
        let x = narrowed_width as f32 - 24.0;
        assert!(top
            .input_regions
            .as_ref()
            .expect("pills mode")
            .iter()
            .any(|r| r.contains(x, y)));
        assert_eq!(
            top.hit_targets
                .iter()
                .find(|hit| hit.rect.contains(x, y))
                .map(|hit| hit.id.as_str()),
            Some("widget:clock-local")
        );
        for (bar, target, expected) in [
            ("bar:top-pills:DP-1", "cc", ShellAction::ToggleControlCenter),
            (
                "bar:top-pills:DP-1",
                "widget:clock-local",
                ShellAction::InvokeCommand {
                    cmd: "cc-open".into(),
                    args: vec!["calendar".into(), "DP-1".into()],
                },
            ),
            (
                "bar:bottom-bar:DP-1",
                "notifications",
                ShellAction::InvokeCommand {
                    cmd: "cc-open".into(),
                    args: vec!["notifications".into()],
                },
            ),
        ] {
            let spec = specs.iter().find(|s| s.id == bar).expect("named bar");
            assert!(spec.hit_targets.iter().any(|hit| hit.id == target));
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: bar.into(),
                    target_id: target.into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert_eq!(std::mem::take(&mut ctx.actions), [expected]);
        }
        for (open, expected) in [(true, Layer::Overlay), (false, Layer::Top)] {
            ctx.state.cc_open = open;
            ext.on_event(&SystemEvent::ControlCenterChanged(open), &mut ctx);
            assert!(ext.surfaces().iter().all(|s| s.layer == expected));
        }
        for (open, expected) in [(true, Layer::Overlay), (false, Layer::Top)] {
            state.tray_menu_open = open;
            ext.on_event(
                &SystemEvent::TrayMenuVisibility(open),
                &mut ShellContext::new(&mut state),
            );
            assert_eq!(
                ext.surfaces()
                    .iter()
                    .find(|s| s.id == top.id)
                    .map(|s| s.layer),
                Some(expected)
            );
        }

        // TabularText used for clock widget
        assert!(top.commands.iter().any(
            |c| matches!(c, PaintCmd::Design(DesignPaint::Text { style, .. }) if style.tabular_nums)
        ));

        // Keyboard alias "VI" appears
        assert!(top.commands.iter().any(
            |c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "VI")
        ));

        // Fullscreen + pointer enter elevates layer = "auto" to Overlay
        state.fullscreen_outputs.insert("DP-1".into());
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerEnter {
                    surface_id: "bar:top-pills:DP-1".into(),
                    x: 10.0,
                    y: 10.0,
                },
                &mut ctx,
            );
        }
        let top_after = ext
            .surfaces()
            .into_iter()
            .find(|s| s.id == "bar:top-pills:DP-1")
            .expect("top bar overlay");
        assert_eq!(top_after.layer, Layer::Overlay);
    }

    #[test]
    fn seconds_clock_only_schedules_while_visible_and_paints_tabular_labels() {
        let mut state = AppState::new(Config::default());
        state.config.bar.position = BarPosition::Top;
        state.config.widget.insert(
            "clock".into(),
            WidgetInstanceConfig {
                widget_type: "clock".into(),
                format: "%H:%M:%S".into(),
                ..WidgetInstanceConfig::default()
            },
        );
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        assert!(ctx.actions.iter().any(|action| matches!(action, ShellAction::ScheduleTimer { id, after_ms } if id == SECONDS_TIMER_ID && *after_ms <= 1015)));
        assert!(ext.surfaces()[0].commands.iter().any(|cmd| matches!(cmd, PaintCmd::Design(DesignPaint::Text { text, style, .. }) if style.tabular_nums && text.matches(':').count() == 2)));
        ctx.actions.clear();
        ext.on_ipc("bar-hide", &["DP-1".into()], &mut ctx);
        assert!(ctx.actions.contains(&ShellAction::CancelTimer {
            id: SECONDS_TIMER_ID.into()
        }));
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::TimerFired {
                id: SECONDS_TIMER_ID.into(),
            },
            &mut ctx,
        );
        assert!(ctx.actions.is_empty());
        ctx.state
            .config
            .widget
            .get_mut("clock")
            .expect("clock")
            .format = "%R".into();
        ext.on_ipc("bar-show", &["DP-1".into()], &mut ctx);
        assert!(!ext.seconds_clock && ctx.actions.is_empty());
    }

    #[test]
    fn wayland_caps_lock_changes_repaint_without_rebuilding_for_plain_modifiers() {
        let mut state = AppState::new(Config::default());
        state.config.bar.position = BarPosition::Top;
        state.config.bar.end_slots = vec!["lock_keys".into()];
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        let caps = |caps_lock| SystemEvent::ModifiersChanged {
            surface_id: "launcher".into(),
            modifiers: Default::default(),
            caps_lock,
            num_lock: false,
            scroll_lock: false,
            layout_idx: 0,
        };
        for (on, label) in [(true, "C"), (false, "LK")] {
            ctx.state.keyboard.caps_lock = on;
            assert_eq!(ext.on_event(&caps(on), &mut ctx), DirtyFlags::BAR);
            assert!(ext.surfaces()[0].commands.iter().any(|cmd| matches!(cmd,
                PaintCmd::Design(DesignPaint::Text { text, .. }) if text == label)));
            assert_eq!(ext.on_event(&caps(on), &mut ctx), DirtyFlags::NONE);
        }
    }

    #[test]
    fn visualizer_and_sysmon_dormant_on_hide() {
        let mut state = AppState::new(Config::default());
        state.layout_preset = LayoutPreset::Swiss;
        state.refresh_design();
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));

        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        assert!(ctx.actions.is_empty());
        ctx.state.config.bar.center_slots = vec!["audio_visualizer".into()];
        ctx.state.config.bar.end_slots.push("sysmon".into());
        ext.on_event(&SystemEvent::ConfigReloaded, &mut ctx);
        let bar = &ext.surfaces()[0];
        assert_eq!(bar_position(bar.anchor), BarPosition::Top);
        assert_eq!(bar.height, 30);
        assert!(bar
            .hit_targets
            .iter()
            .any(|hit| hit.id == "widget:audio_visualizer"));
        assert!(ctx.actions.contains(&ShellAction::SetSpectrumSubscriber {
            owner: "bar".into(),
            active: true,
        }));
        assert!(ctx.actions.contains(&ShellAction::SetSysmonSubscriber {
            owner: "bar".into(),
            active: true,
        }));

        let mut spectrum = vec![0; 20];
        spectrum[1] = 55;
        let packet = SystemEvent::AudioSpectrum(spectrum.clone());
        ctx.state.audio_spectrum = spectrum;
        ext.on_event(&packet, &mut ctx);
        let first = ext.surfaces();
        ctx.state.audio_spectrum_phase += 0.52;
        assert_eq!(ext.on_event(&packet, &mut ctx), DirtyFlags::BAR);
        assert_ne!(ext.surfaces()[0].commands, first[0].commands);

        ctx.actions.clear();
        ext.on_ipc("bar-hide", &[], &mut ctx);
        assert_eq!(ext.on_event(&packet, &mut ctx), DirtyFlags::NONE);
        assert!(ctx.actions.contains(&ShellAction::SetSpectrumSubscriber {
            owner: "bar".into(),
            active: false,
        }));
        assert!(ctx.actions.contains(&ShellAction::SetSysmonSubscriber {
            owner: "bar".into(),
            active: false,
        }));
    }

    #[test]
    fn active_window_right_click_opens_window_menu() {
        let mut cfg = Config::default();
        cfg.bar.position = BarPosition::Top;
        cfg.bar.start_slots = vec!["active_window".into()];
        let mut state = AppState::new(cfg);
        state.capabilities.window_fullscreen = true;
        state.capabilities.window_float = true;
        state.capabilities.window_pin = true;
        state.capabilities.window_close = true;
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.windows.push(WindowGeometry {
            address: "0xdead".into(),
            title: "Editor".into(),
            class: "foot".into(),
            focused: true,
            ..WindowGeometry::default()
        });
        state.active_window_address = Some("0xdead".into());

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "bar:DP-1".into(),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
        }
        let menu = ext
            .surfaces()
            .into_iter()
            .find(|s| s.id == "bar:winmenu")
            .expect("winmenu surface");
        assert_eq!(menu.hit_targets.len(), 4);
        assert_eq!(
            ext.cached_specs
                .iter()
                .find(|s| s.id == "bar:DP-1")
                .expect("bar")
                .layer,
            Layer::Overlay
        );
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(
            &SystemEvent::KeyInput {
                surface_id: menu.id,
                key: kaze_core::KeyEvent {
                    keysym: 0xff1b,
                    utf8: None,
                    pressed: true,
                    modifiers: Default::default(),
                },
            },
            &mut ctx,
        );
        assert_eq!(ext.surfaces().len(), 1);
        assert_eq!(ext.surfaces()[0].layer, Layer::Top);
    }

    #[test]
    fn active_window_right_click_skips_empty_menu_and_hides_when_capabilities_drop() {
        let mut cfg = Config::default();
        cfg.bar.position = BarPosition::Top;
        cfg.bar.start_slots = vec!["active_window".into()];
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.windows.push(WindowGeometry {
            address: "0xdead".into(),
            title: "Editor".into(),
            class: "foot".into(),
            focused: true,
            ..WindowGeometry::default()
        });
        state.active_window_address = Some("0xdead".into());

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "bar:DP-1".into(),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
        }
        assert!(ext.win_menu.is_none());
        assert!(!ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));

        state.capabilities.window_close = true;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "bar:DP-1".into(),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
        }
        let menu = ext
            .surfaces()
            .into_iter()
            .find(|s| s.id == "bar:winmenu")
            .expect("winmenu opens when one capability is supported");
        assert_eq!(menu.hit_targets.len(), 1);
        assert_eq!(menu.hit_targets[0].id, "winmenu:close");

        // Runtime disconnect resets capabilities: bar:winmenu must not emit a 176x12 empty layer.
        state.capabilities = Default::default();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::CompositorConnectionChanged { connected: false },
                &mut ctx,
            );
        }
        assert!(ext.win_menu.is_none());
        assert!(!ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));
    }

    #[test]
    fn island_config_switches_geometry_and_namespace_without_code_changes() {
        let mut cfg = Config::default();
        cfg.bar.position = BarPosition::Top;
        cfg.bar.island_mode = true;
        cfg.bar.length = 460;
        cfg.bar.thickness = 36;
        cfg.bar.corner_radius = 18.0;

        let mut state = AppState::new(cfg);
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-island");
        assert_eq!(specs[0].anchor, Anchor::TOP);
        assert_eq!(specs[0].width, 460);
        assert_eq!(specs[0].height, 36);
        assert_eq!(specs[0].corner_radius, 18.0);
        assert_eq!(specs[0].exclusive_zone, -1);
    }

    #[test]
    fn hides_battery_slot_on_desktop_or_vm_without_battery() {
        let mut state = AppState::new(Config::default());
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let has_bat = ext.surfaces()[0].hit_targets.iter().any(|t| t.id == "bat");
        assert!(!has_bat);

        state.battery.present = true;
        state.battery.percentage = 82;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::BatteryChanged(ctx.state.battery.clone()),
                &mut ctx,
            );
        }
        let has_bat_after = ext.surfaces()[0].hit_targets.iter().any(|t| t.id == "bat");
        assert!(has_bat_after);
    }

    #[test]
    fn default_notification_slot_toggles_dnd_without_opening_a_popover() {
        let mut state = AppState::new(Config::default());
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.dnd = true;
        let mut ext = BarExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        let spec = &ext.surfaces()[0];
        assert!(spec.hit_targets.iter().any(|hit| hit.id == "notifications"));
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: spec.id.clone(),
                target_id: "notifications".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert_eq!(ctx.actions, [ShellAction::SetDnd(false)]);
    }

    #[test]
    fn stock_bars_paint_each_tray_pixmap_and_target_the_correct_item() {
        for preset in [
            LayoutPreset::Zentui,
            LayoutPreset::Swiss,
            LayoutPreset::Island,
        ] {
            let mut state = AppState::new(Config::default());
            state.layout_preset = preset;
            state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
            let mut ext = BarExtension::new();
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
            let items = (0..2)
                .map(|i| kaze_core::TrayItem {
                    id: format!("item-{i}"),
                    service: format!("org.example.Tray{i}"),
                    object_path: "/StatusNotifierItem".into(),
                    menu_path: "/Menu".into(),
                    icon_width: 1,
                    icon_height: 1,
                    icon_rgba: Some([25, 230, 25, 255].into()),
                    title: String::new(),
                    icon_name: String::new(),
                })
                .collect::<Vec<_>>();
            ctx.state.tray_items = items.clone();
            ext.on_event(&SystemEvent::TrayItemsChanged(items), &mut ctx);
            let specs = ext.surfaces();
            let spec = &specs[0];
            assert_eq!(
                spec.commands
                    .iter()
                    .filter(|cmd| matches!(cmd,
                PaintCmd::Image { rgba_premul, .. } if rgba_premul.as_ref() == [25, 230, 25, 255]))
                    .count(),
                2
            );
            let target = spec
                .hit_targets
                .iter()
                .find(|hit| hit.id == "tray:item:1")
                .expect("second tray slot");
            for button in [PointerButton::Left, PointerButton::Right] {
                ext.on_event(
                    &SystemEvent::PointerClick {
                        surface_id: spec.id.clone(),
                        target_id: target.id.clone(),
                        button,
                    },
                    &mut ctx,
                );
            }
            assert_eq!(
                ctx.actions,
                [
                    ShellAction::TrayActivate {
                        service: "org.example.Tray1".into(),
                        object_path: "/StatusNotifierItem".into(),
                        x: 0,
                        y: 0,
                        secondary: false,
                    },
                    ShellAction::TrayOpenMenu {
                        service: "org.example.Tray1".into(),
                        menu_path: "/Menu".into(),
                    }
                ]
            );
            ctx.state.tray_items.clear();
            ext.on_event(&SystemEvent::TrayItemsChanged(Vec::new()), &mut ctx);
            assert!(!ext.surfaces()[0]
                .hit_targets
                .iter()
                .any(|hit| hit.id.starts_with("tray:item:")));
        }
    }

    #[test]
    fn swiss_preset_renders_30px_stock_text_bar() {
        let mut state = AppState::new(Config::default());
        state.layout_preset = LayoutPreset::Swiss;
        state.refresh_design();
        state.battery.present = true;
        state.battery.percentage = 84;
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].height, 30);
        assert_eq!(specs[0].exclusive_zone, 30);
        assert_eq!(specs[0].corner_radius, 0.0);
        assert!(
            !specs[0]
                .commands
                .iter()
                .any(|c| matches!(c, PaintCmd::Design(DesignPaint::Icon { .. }))),
            "stock non-tray Swiss widgets use text"
        );
        assert!(specs[0].commands.iter().any(
            |c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "BAT 84%")
        ));
    }

    #[test]
    fn island_preset_leaves_center_click_through_with_two_corner_pills() {
        let mut state = AppState::new(Config::default());
        state.layout_preset = LayoutPreset::Island;
        state.refresh_design();
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        let regions = specs[0]
            .input_regions
            .as_ref()
            .expect("island bar splits input regions");
        assert_eq!(regions.len(), 2);
        assert!(!regions.iter().any(|r| r.contains(960.0, 17.0)));
    }

    #[test]
    fn ghost_preset_hides_bar_at_idle_and_peeks_with_converging_spring() {
        let mut state = AppState::new(Config::default());
        state.layout_preset = LayoutPreset::Ghost;
        state.refresh_design();
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        assert!(ext.surfaces().is_empty(), "ghost idle must have 0 surfaces");

        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc("bar-peek", &[], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
        }
        assert_eq!(ext.surfaces().len(), 1);
        assert_eq!(ext.surfaces()[0].exclusive_zone, -1);
        assert!(ext.surfaces()[0].animating);

        for _ in 0..120 {
            if !ext.surfaces()[0].animating {
                break;
            }
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::FrameTick {
                    surface_id: "bar:Virtual-1".into(),
                    dt_secs: 1.0 / 60.0,
                },
                &mut ctx,
            );
        }
        assert!(!ext.surfaces()[0].animating, "peek reveal must converge");

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::TimerFired {
                    id: GHOST_PEEK_TIMER_ID.into(),
                },
                &mut ctx,
            );
        }
        for _ in 0..120 {
            if ext.surfaces().is_empty() {
                break;
            }
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::FrameTick {
                    surface_id: "bar:Virtual-1".into(),
                    dt_secs: 1.0 / 60.0,
                },
                &mut ctx,
            );
        }
        assert!(
            ext.surfaces().is_empty(),
            "ghost bar must destroy surface once hide spring settles"
        );
    }

    #[test]
    fn peek_widget_expands_on_pointer_motion_and_collapses_on_leave() {
        let mut cfg = Config::default();
        cfg.bar.position = BarPosition::Top;
        cfg.bar.end_slots = vec!["clock-peek".into()];
        cfg.widget.insert(
            "clock-peek".into(),
            WidgetInstanceConfig {
                widget_type: "clock".into(),
                peek: true,
                ..WidgetInstanceConfig::default()
            },
        );
        let mut state = AppState::new(cfg);
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let initial_spec = ext.surfaces()[0].clone();
        assert!(initial_spec.track_pointer_motion);
        let target = initial_spec
            .hit_targets
            .iter()
            .find(|t| t.id == "widget:clock-peek")
            .expect("peek clock target");
        let collapsed_w = target.rect.w;
        let cx = target.rect.x + target.rect.w * 0.5;
        let cy = target.rect.y + target.rect.h * 0.5;

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerMotion {
                    surface_id: "bar:DP-1".into(),
                    x: cx,
                    y: cy,
                },
                &mut ctx,
            );
            for _ in 0..90 {
                if !ext.surfaces()[0].animating {
                    break;
                }
                ext.on_event(
                    &SystemEvent::FrameTick {
                        surface_id: "bar:DP-1".into(),
                        dt_secs: 1.0 / 60.0,
                    },
                    &mut ctx,
                );
            }
        }
        let expanded_w = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|t| t.id == "widget:clock-peek")
            .expect("peek target after expand")
            .rect
            .w;
        assert!(
            expanded_w > collapsed_w + 8.0,
            "peek widget must widen on hover ({collapsed_w} -> {expanded_w})"
        );

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerLeave {
                    surface_id: "bar:DP-1".into(),
                },
                &mut ctx,
            );
            for _ in 0..90 {
                if !ext.surfaces()[0].animating {
                    break;
                }
                ext.on_event(
                    &SystemEvent::FrameTick {
                        surface_id: "bar:DP-1".into(),
                        dt_secs: 1.0 / 60.0,
                    },
                    &mut ctx,
                );
            }
        }
        let final_w = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|t| t.id == "widget:clock-peek")
            .expect("peek target after leave")
            .rect
            .w;
        assert!((final_w - collapsed_w).abs() < 1.0);
    }

    #[test]
    fn plugins_changed_skips_redraw_when_bar_cards_are_unchanged() {
        use kaze_core::plugin::{PluginCard, PluginUi};

        let mut state = AppState::new(Config::default());
        state
            .outputs
            .insert("Virtual-1".into(), virtual_out("Virtual-1"));
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }

        state.plugin_ui.insert(
            "sample".into(),
            PluginUi {
                desktop: Some(PluginCard {
                    text: "desktop-only".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        {
            let mut ctx = ShellContext::new(&mut state);
            assert_eq!(
                ext.on_event(&SystemEvent::PluginsChanged, &mut ctx),
                DirtyFlags::NONE
            );
        }

        state.plugin_ui.insert(
            "sample".into(),
            PluginUi {
                bar: Some(PluginCard {
                    text: "bar-v1".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        {
            let mut ctx = ShellContext::new(&mut state);
            assert_eq!(
                ext.on_event(&SystemEvent::PluginsChanged, &mut ctx),
                DirtyFlags::BAR
            );
            assert_eq!(
                ext.on_event(&SystemEvent::PluginsChanged, &mut ctx),
                DirtyFlags::NONE
            );
        }

        state.plugin_ui.clear();
        {
            let mut ctx = ShellContext::new(&mut state);
            assert_eq!(
                ext.on_event(&SystemEvent::PluginsChanged, &mut ctx),
                DirtyFlags::BAR
            );
            assert_eq!(
                ext.on_event(&SystemEvent::PluginsChanged, &mut ctx),
                DirtyFlags::NONE
            );
        }
    }

    #[test]
    fn swiss_honors_bottom_bar_notch_is_flush_and_tray_keyboard_uses_vector_icon() {
        let mut state = AppState::new(Config::default());
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.layout_preset = LayoutPreset::Swiss;
        state.refresh_design();
        state.config.bar.position = BarPosition::Bottom;
        state.tray_items.push(kaze_core::TrayItem {
            id: "Fcitx".into(),
            service: "org.fcitx.Fcitx5".into(),
            object_path: "/StatusNotifierItem".into(),
            title: "Input Method".into(),
            icon_name: "input-keyboard".into(),
            menu_path: String::new(),
            icon_width: 0,
            icon_height: 0,
            icon_rgba: None,
        });
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        let swiss_spec = &ext.surfaces()[0];
        assert!(swiss_spec.anchor.contains(Anchor::BOTTOM));
        assert!(!swiss_spec.anchor.contains(Anchor::TOP));
        assert!(swiss_spec.commands.iter().any(|c| matches!(
            c,
            PaintCmd::Design(DesignPaint::Icon {
                kind: kaze_core::IconKind::Keyboard,
                ..
            })
        )));
        assert!(!swiss_spec
            .commands
            .iter()
            .any(|c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "I")));

        state.layout_preset = LayoutPreset::Island;
        state.refresh_design();
        state.config.island.style = kaze_core::IslandStyle::Notch;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::LayoutPresetChanged(LayoutPreset::Island),
                &mut ctx,
            );
        }
        let notch_bar = &ext.surfaces()[0];
        assert_eq!(notch_bar.margin.top, 0);
        assert_eq!(notch_bar.margin.left, 0);
        assert_eq!(notch_bar.height, 30);
    }

    #[test]
    fn bar_window_menu_uses_popover_and_stays_close_to_bar_on_all_presets() {
        use kaze_core::design::POPOVER_GAP;

        for preset in [
            LayoutPreset::Island,
            LayoutPreset::Zentui,
            LayoutPreset::Swiss,
            LayoutPreset::Ghost,
        ] {
            let mut cfg = Config::default();
            cfg.layout.preset = preset;
            let mut state = AppState::new(cfg);
            state.capabilities.window_close = true;
            state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
            let bar_edge = state.primary_bar_edge().unwrap_or(BarEdgeInfo {
                position: BarPosition::Left,
                exclusive: false,
                thickness: state.config.bar.thickness as i32,
                margin_edge: state.config.bar.margin_edge,
            });
            let menu = WinMenuState {
                bar_id: "bar:DP-1".into(),
                output_name: "DP-1".into(),
                window_addr: "0x1".into(),
                floating: false,
                fullscreen: false,
                pinned: false,
                bar_edge,
                anchor_offset: Some(120),
                nav: MenuNavState::default(),
            };
            let spec = build_win_menu_surface(&state, &virtual_out("DP-1"), &menu)
                .expect("window menu spec");
            assert_eq!(spec.namespace, "kaze-bar-menu");
            assert_eq!(spec.exclusive_zone, 0);
            assert!(spec.track_pointer_motion);
            let perp = match bar_edge.position {
                BarPosition::Left => spec.margin.left,
                BarPosition::Right => spec.margin.right,
                BarPosition::Bottom => spec.margin.bottom,
                BarPosition::Top => spec.margin.top,
            };
            let expected_gap = if bar_edge.exclusive {
                POPOVER_GAP
            } else {
                bar_edge.thickness + bar_edge.margin_edge + POPOVER_GAP
            };
            assert_eq!(perp, expected_gap);
            assert_eq!(
                perp - if bar_edge.exclusive {
                    0
                } else {
                    bar_edge.thickness + bar_edge.margin_edge
                },
                POPOVER_GAP
            );
            assert_eq!(
                spec.corner_radius,
                state
                    .design
                    .components
                    .metrics(kaze_core::design::ComponentId::ContextMenu)
                    .radius
                    .0
            );
        }
    }

    #[test]
    fn bar_winmenu_supports_keyboard_activation_and_closes_on_lock() {
        let mut state = AppState::new(Config::default());
        state.capabilities.window_fullscreen = true;
        state.capabilities.window_float = true;
        state.capabilities.window_pin = true;
        state.capabilities.window_close = true;
        state.outputs.insert("DP-1".into(), virtual_out("DP-1"));
        state.windows.push(WindowGeometry {
            address: "0xbeef".into(),
            title: "Foot".into(),
            class: "foot".into(),
            focused: true,
            pinned: true,
            ..WindowGeometry::default()
        });
        state.active_window_address = Some("0xbeef".into());

        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "bar:DP-1".into(),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
        }
        assert!(ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "bar:winmenu".into(),
                    key: kaze_core::KeyEvent {
                        keysym: 0xff57,
                        utf8: None,
                        modifiers: kaze_core::KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "bar:winmenu".into(),
                    key: kaze_core::KeyEvent {
                        keysym: 0xff0d,
                        utf8: None,
                        modifiers: kaze_core::KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            assert!(ctx
                .actions
                .contains(&ShellAction::Wm(WmAction::Close("0xbeef".into()))));
        }
        assert!(!ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "bar:DP-1".into(),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
            assert!(ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));
            ext.on_event(&SystemEvent::LockWorkerCommitted, &mut ctx);
        }
        assert!(!ext.surfaces().iter().any(|s| s.id == "bar:winmenu"));
    }
}
