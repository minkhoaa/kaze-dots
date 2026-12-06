use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kaze_render::animation::{Easing, SpringAnimation};
use kaze_render::{FramePixmap, Scene, SoftwareRenderer, SurfaceTransition};
use kaze_shell_bar::parity_bar::BarMotion;
use kaze_shell_panels::control_center::ControlCenterTab;
use kaze_shell_panels::panel_manager::PanelId;
use kaze_shell_wayland::layer_spec::{Anchor, KeyboardMode, SurfaceSpec};
use kaze_ui::geometry::Rect;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PanelPhase {
    Idle,
    Opening,
    Open,
    Closing,
}

#[derive(Clone)]
pub enum CachedTransitionSource {
    Pixmap(FramePixmap),
    Scene(Arc<Scene>),
}

fn strip_transition(scene: &Scene) -> Arc<Scene> {
    let mut copy = scene.clone();
    copy.transition = None;
    Arc::new(copy)
}

fn build_transition_scene(
    source: &CachedTransitionSource,
    width: u32,
    height: u32,
    mut transition: SurfaceTransition,
) -> Scene {
    match source {
        CachedTransitionSource::Pixmap(frame) => {
            transition.cached_frame = Some(frame.clone());
            Scene::new(width, height).with_transition(transition)
        }
        CachedTransitionSource::Scene(scene) => {
            let mut out = (**scene).clone();
            out.transition = Some(transition);
            out
        }
    }
}

#[derive(Clone)]
pub struct ClosingPanelSnapshot {
    pub spec: SurfaceSpec,
    pub source: CachedTransitionSource,
    pub base_margins: (i32, i32, i32, i32),
}

#[derive(Clone)]
struct ToastTrack {
    slide: SpringAnimation,
    top: SpringAnimation,
    exiting: bool,
    last_spec: Option<SurfaceSpec>,
    last_frame: Option<CachedTransitionSource>,
}

pub struct ShellMotion {
    live: bool,
    enabled: bool,
    gpu_transitions: bool,
    speed: f32,
    scale: f32,
    last_tick: Instant,

    panel_id: Option<PanelId>,
    panel_phase: PanelPhase,
    panel_started: Instant,
    panel_progress: f32,
    panel_cached: Option<(PanelId, u32, u32, CachedTransitionSource)>,
    panel_cached_spec: Option<(PanelId, SurfaceSpec)>,
    closing_panel: Option<ClosingPanelSnapshot>,

    ws_prev: Option<i32>,
    ws_active: i32,
    ws_spring: SpringAnimation,

    hover_active: bool,
    hover_x: SpringAnimation,
    hover_y: SpringAnimation,
    hover_w: SpringAnimation,
    hover_h: SpringAnimation,
    hover_alpha: SpringAnimation,

    osd_presence: SpringAnimation,
    osd_level: SpringAnimation,
    osd_active_last: bool,
    osd_last_spec: Option<SurfaceSpec>,
    osd_last_frame: Option<CachedTransitionSource>,

    toasts: HashMap<u32, ToastTrack>,

    launcher_sel: SpringAnimation,
    launcher_sel_init: bool,
    launcher_scroll: SpringAnimation,
    clipboard_scroll: SpringAnimation,
    settings_scroll: SpringAnimation,
    wallpaper_scroll: SpringAnimation,

    cc_tab: Option<ControlCenterTab>,
    cc_tab_index: SpringAnimation,
    cc_tab_init: bool,
    cc_tab_started: Instant,
    cc_tab_dir: f32,
    cc_tab_animating: bool,
    cc_vol: SpringAnimation,
    cc_mic: SpringAnimation,
    cc_bright: SpringAnimation,
    cc_sliders_init: bool,

    wp_prev: Option<CachedTransitionSource>,
    wp_next: Option<CachedTransitionSource>,
    wp_started: Instant,
    wp_animating: bool,
    wp_duration_ms: f32,
    wp_last_path: Option<String>,

    toast_countdown_active: bool,

    lock_started: Instant,
    lock_animating: bool,
    lock_was_locked: bool,

    idle_grace: Option<(u64, Instant, Duration)>,
    idle_grace_progress: f32,
}

impl Default for ShellMotion {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellMotion {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            live: false,
            enabled: true,
            gpu_transitions: false,
            speed: 1.0,
            scale: 1.0,
            last_tick: now,
            panel_id: None,
            panel_phase: PanelPhase::Idle,
            panel_started: now,
            panel_progress: 1.0,
            panel_cached: None,
            panel_cached_spec: None,
            closing_panel: None,
            ws_prev: None,
            ws_active: 1,
            ws_spring: SpringAnimation::expressive_spatial(1.0),
            hover_active: false,
            hover_x: SpringAnimation::expressive_fast(0.0),
            hover_y: SpringAnimation::expressive_fast(0.0),
            hover_w: SpringAnimation::expressive_fast(0.0),
            hover_h: SpringAnimation::expressive_fast(0.0),
            hover_alpha: SpringAnimation::critically_damped(0.0),
            osd_presence: SpringAnimation::expressive_spatial(0.0),
            osd_level: SpringAnimation::expressive_fast(0.0),
            osd_active_last: false,
            osd_last_spec: None,
            osd_last_frame: None,
            toasts: HashMap::new(),
            launcher_sel: SpringAnimation::expressive_fast(0.0),
            launcher_sel_init: false,
            launcher_scroll: SpringAnimation::critically_damped(0.0),
            clipboard_scroll: SpringAnimation::critically_damped(0.0),
            settings_scroll: SpringAnimation::critically_damped(0.0),
            wallpaper_scroll: SpringAnimation::critically_damped(0.0),
            cc_tab: None,
            cc_tab_index: SpringAnimation::expressive_spatial(0.0),
            cc_tab_init: false,
            cc_tab_started: now,
            cc_tab_dir: 1.0,
            cc_tab_animating: false,
            cc_vol: SpringAnimation::expressive_fast(0.5),
            cc_mic: SpringAnimation::expressive_fast(0.5),
            cc_bright: SpringAnimation::expressive_fast(0.7),
            cc_sliders_init: false,
            wp_prev: None,
            wp_next: None,
            wp_started: now,
            wp_animating: false,
            wp_duration_ms: 600.0,
            wp_last_path: None,
            toast_countdown_active: false,
            lock_started: now,
            lock_animating: false,
            lock_was_locked: false,
            idle_grace: None,
            idle_grace_progress: 0.0,
        }
    }

    pub fn enable_live(&mut self, scale: f32) {
        self.live = true;
        self.scale = scale.clamp(1.0, 4.0);
        self.last_tick = Instant::now();
    }

    pub fn set_scale(&mut self, scale: f32) {
        let clamped = scale.clamp(1.0, 4.0);
        if (self.scale - clamped).abs() > 0.01 {
            self.scale = clamped;
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.wp_prev = None;
            self.wp_next = None;
            self.wp_animating = false;
        }
    }

    pub fn set_gpu_transitions(&mut self, enabled: bool) {
        if self.gpu_transitions != enabled {
            self.gpu_transitions = enabled;
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.closing_panel = None;
            self.osd_last_frame = None;
            for track in self.toasts.values_mut() {
                track.last_frame = None;
            }
            self.wp_prev = None;
            self.wp_next = None;
            self.wp_animating = false;
        }
    }

    fn capture_source(&self, scene: &Scene) -> Option<CachedTransitionSource> {
        if self.gpu_transitions {
            Some(CachedTransitionSource::Scene(strip_transition(scene)))
        } else {
            SoftwareRenderer::new(self.scale)
                .render_frame(scene)
                .ok()
                .map(CachedTransitionSource::Pixmap)
        }
    }

    pub fn is_active_mode(&self) -> bool {
        self.live && self.enabled
    }

    pub fn sync_config(&mut self, enabled: bool, speed: f32, reduced_motion: bool) {
        self.enabled = enabled && !reduced_motion;
        self.speed = if speed.is_finite() {
            speed.clamp(0.25, 3.0)
        } else {
            1.0
        };
        let scale_k = self.speed.clamp(0.6, 2.2);
        let spatial_k = 360.0 * scale_k;
        let spatial_c = 25.5 * scale_k.sqrt();
        let fast_k = 540.0 * scale_k;
        let fast_c = 33.5 * scale_k.sqrt();
        let crit_k = 440.0 * scale_k;
        let crit_c = 2.0 * crit_k.sqrt();
        self.ws_spring.set_params(spatial_k, spatial_c);
        self.osd_presence.set_params(spatial_k, spatial_c);
        self.cc_tab_index.set_params(spatial_k, spatial_c);
        self.hover_x.set_params(fast_k, fast_c);
        self.hover_y.set_params(fast_k, fast_c);
        self.hover_w.set_params(fast_k, fast_c);
        self.hover_h.set_params(fast_k, fast_c);
        self.osd_level.set_params(fast_k, fast_c);
        self.launcher_sel.set_params(fast_k, fast_c);
        self.cc_vol.set_params(fast_k, fast_c);
        self.cc_mic.set_params(fast_k, fast_c);
        self.cc_bright.set_params(fast_k, fast_c);
        self.hover_alpha.set_params(crit_k, crit_c);
        self.launcher_scroll.set_params(crit_k, crit_c);
        self.clipboard_scroll.set_params(crit_k, crit_c);
        self.settings_scroll.set_params(crit_k, crit_c);
        self.wallpaper_scroll.set_params(crit_k, crit_c);
        if !self.enabled {
            self.snap_all();
        }
    }

    pub fn snap_all(&mut self) {
        self.panel_phase = if self.panel_id.is_some() {
            PanelPhase::Open
        } else {
            PanelPhase::Idle
        };
        self.panel_progress = 1.0;
        self.panel_cached = None;
        self.panel_cached_spec = None;
        self.closing_panel = None;
        self.ws_prev = None;
        self.ws_spring.snap(1.0);
        self.hover_alpha
            .snap(if self.hover_active { 1.0 } else { 0.0 });
        self.osd_presence
            .snap(if self.osd_active_last { 1.0 } else { 0.0 });
        self.osd_level.snap(self.osd_level.target());
        self.osd_last_frame = None;
        self.osd_last_spec = None;
        self.toasts.retain(|_, track| !track.exiting);
        for track in self.toasts.values_mut() {
            track.slide.snap(1.0);
            track.top.snap(track.top.target());
            track.last_frame = None;
        }
        self.launcher_sel.snap(self.launcher_sel.target());
        self.launcher_scroll.snap(self.launcher_scroll.target());
        self.clipboard_scroll.snap(self.clipboard_scroll.target());
        self.settings_scroll.snap(self.settings_scroll.target());
        self.wallpaper_scroll.snap(self.wallpaper_scroll.target());
        self.cc_tab_index.snap(self.cc_tab_index.target());
        self.cc_tab_animating = false;
        self.cc_vol.snap(self.cc_vol.target());
        self.cc_mic.snap(self.cc_mic.target());
        self.cc_bright.snap(self.cc_bright.target());
        self.wp_prev = None;
        self.wp_next = None;
        self.wp_animating = false;
        self.lock_animating = false;
        if self.idle_grace.is_some() {
            self.idle_grace_progress = 1.0;
        }
    }

    pub fn invalidate_panel_cache(&mut self) {
        self.panel_cached = None;
        self.panel_cached_spec = None;
    }

    pub fn opening_panel_surface(&self, panel_id: &PanelId) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode()
            || self.panel_phase != PanelPhase::Opening
            || self.panel_progress >= 0.999
        {
            return None;
        }
        let (cached_id, w, h, source) = self.panel_cached.as_ref()?;
        let (spec_id, spec) = self.panel_cached_spec.as_ref()?;
        if cached_id != panel_id || spec_id != panel_id || spec.width != *w || spec.height != *h {
            return None;
        }
        let t = self.panel_progress.clamp(0.0, 1.0);
        let spatial = Easing::ExpressiveDefaultSpatial.sample(t);
        let alpha = Easing::ExpressiveFastEffects.sample(t);
        let is_top = spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM);
        let is_bottom = spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP);
        let spatial_unit = spatial.clamp(0.0, 1.0);
        let (pivot_x, pivot_y, sx, sy, ty) = if is_top {
            (
                spec.width as f32 * 0.5,
                0.0,
                0.93 + 0.07 * spatial_unit,
                0.86 + 0.14 * spatial_unit,
                -14.0 * (1.0 - spatial),
            )
        } else if is_bottom {
            (
                spec.width as f32 * 0.5,
                spec.height as f32,
                0.93 + 0.07 * spatial_unit,
                0.86 + 0.14 * spatial_unit,
                14.0 * (1.0 - spatial),
            )
        } else {
            (
                spec.width as f32 * 0.5,
                spec.height as f32 * 0.5,
                0.90 + 0.10 * spatial_unit,
                0.90 + 0.10 * spatial_unit,
                18.0 * (1.0 - spatial),
            )
        };
        let scene = build_transition_scene(
            source,
            spec.width,
            spec.height,
            SurfaceTransition {
                translate_x: 0.0,
                translate_y: ty,
                scale_x: sx,
                scale_y: sy,
                pivot_x,
                pivot_y,
                opacity: alpha.clamp(0.0, 1.0),
                ..SurfaceTransition::default()
            },
        );
        Some((spec.clone(), scene))
    }

    pub fn is_panel_opening(&self) -> bool {
        self.is_active_mode()
            && self.panel_phase == PanelPhase::Opening
            && self.panel_progress < 0.999
    }

    pub fn cached_panel_size(&self, panel_id: &PanelId) -> Option<(u32, u32)> {
        self.panel_cached
            .as_ref()
            .and_then(|(id, w, h, _)| (id == panel_id).then_some((*w, *h)))
    }

    pub fn set_wallpaper_transition_duration_ms(&mut self, duration_ms: f32) {
        self.wp_duration_ms = if duration_ms.is_finite() {
            duration_ms.clamp(0.0, 5000.0)
        } else {
            600.0
        };
    }

    pub fn sync_toast_countdown(&mut self, active: bool) {
        self.toast_countdown_active = active;
    }

    pub fn notify_workspace(&mut self, active_id: i32) {
        if self.ws_active == active_id {
            return;
        }
        if !self.is_active_mode() {
            self.ws_active = active_id;
            self.ws_prev = None;
            self.ws_spring.snap(1.0);
            return;
        }
        self.ws_prev = Some(self.ws_active);
        self.ws_active = active_id;
        self.ws_spring.snap(0.0);
        self.ws_spring.set_target(1.0);
        self.ws_spring
            .set_velocity(1.6 * self.speed.clamp(0.6, 2.0));
        self.last_tick = Instant::now();
    }

    pub fn notify_bar_hover(&mut self, rect: Option<Rect>) {
        if !self.is_active_mode() {
            self.hover_active = rect.is_some();
            if let Some(r) = rect {
                self.hover_x.snap(r.x);
                self.hover_y.snap(r.y);
                self.hover_w.snap(r.width);
                self.hover_h.snap(r.height);
                self.hover_alpha.snap(1.0);
            } else {
                self.hover_alpha.snap(0.0);
            }
            return;
        }
        match rect {
            Some(target) => {
                let was_visible = self.hover_alpha.value() > 0.05;
                let dist = (target.x - self.hover_x.value()).abs()
                    + (target.y - self.hover_y.value()).abs();
                if !was_visible || dist > 420.0 {
                    self.hover_x.snap(target.x);
                    self.hover_y.snap(target.y);
                    self.hover_w.snap(target.width);
                    self.hover_h.snap(target.height);
                } else {
                    self.hover_x.set_target(target.x);
                    self.hover_y.set_target(target.y);
                    self.hover_w.set_target(target.width);
                    self.hover_h.set_target(target.height);
                }
                self.hover_active = true;
                self.hover_alpha.set_target(1.0);
                self.last_tick = Instant::now();
            }
            None => {
                self.hover_active = false;
                self.hover_alpha.set_target(0.0);
                self.last_tick = Instant::now();
            }
        }
    }

    pub fn bar_motion(&self) -> BarMotion {
        if !self.is_active_mode() {
            return BarMotion::default();
        }
        let hover_alpha = self.hover_alpha.value().clamp(0.0, 1.0);
        let hover_pill =
            (hover_alpha > 0.005 && self.hover_w.value() > 1.0 && self.hover_h.value() > 1.0)
                .then_some((
                    Rect {
                        x: self.hover_x.value(),
                        y: self.hover_y.value(),
                        width: self.hover_w.value(),
                        height: self.hover_h.value(),
                    },
                    hover_alpha,
                ));
        BarMotion {
            prev_workspace: self.ws_prev,
            workspace_progress: self.ws_spring.value(),
            hover_alpha,
            hover_pill,
        }
    }

    pub fn notify_panel_change(
        &mut self,
        active: Option<&PanelId>,
        last_open_spec: Option<SurfaceSpec>,
        last_open_scene: Option<&Scene>,
    ) {
        if self.panel_id.as_ref() == active {
            return;
        }
        let now = Instant::now();
        if !self.is_active_mode() {
            self.panel_id = active.cloned();
            self.panel_phase = if active.is_some() {
                PanelPhase::Open
            } else {
                PanelPhase::Idle
            };
            self.panel_progress = 1.0;
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.closing_panel = None;
            return;
        }
        match active {
            Some(next) => {
                self.panel_id = Some(next.clone());
                self.panel_phase = PanelPhase::Opening;
                self.panel_started = now;
                self.panel_progress = 0.0;
                self.panel_cached = None;
                self.panel_cached_spec = None;
                self.closing_panel = None;
                self.launcher_sel_init = false;
                self.cc_tab_init = false;
                self.cc_tab_animating = false;
                self.last_tick = now;
            }
            None => {
                if let Some(spec) = last_open_spec {
                    let cached_source = self
                        .panel_cached
                        .take()
                        .map(|(_, _, _, src)| src)
                        .or_else(|| last_open_scene.and_then(|scene| self.capture_source(scene)));
                    if let Some(source) = cached_source {
                        let base_margins = spec.margins;
                        self.closing_panel = Some(ClosingPanelSnapshot {
                            spec: SurfaceSpec {
                                keyboard_mode: KeyboardMode::None,
                                input_rect: Some((0, 0, 0, 0)),
                                ..spec
                            },
                            source,
                            base_margins,
                        });
                        self.panel_id = None;
                        self.panel_phase = PanelPhase::Closing;
                        self.panel_started = now;
                        self.panel_progress = 0.0;
                        self.last_tick = now;
                        return;
                    }
                }
                self.panel_id = None;
                self.panel_phase = PanelPhase::Idle;
                self.panel_progress = 1.0;
                self.panel_cached = None;
                self.panel_cached_spec = None;
                self.closing_panel = None;
            }
        }
    }

    pub fn apply_panel_transition(
        &mut self,
        panel_id: &PanelId,
        spec: &mut SurfaceSpec,
        scene: &mut Scene,
    ) {
        if !self.is_active_mode() || self.panel_phase != PanelPhase::Opening {
            return;
        }
        let t = self.panel_progress.clamp(0.0, 1.0);
        if t >= 0.999 {
            return;
        }
        let spatial = Easing::ExpressiveDefaultSpatial.sample(t);
        let alpha = Easing::ExpressiveFastEffects.sample(t);
        let source = match &self.panel_cached {
            Some((id, w, h, src)) if id == panel_id && *w == spec.width && *h == spec.height => {
                Some(src.clone())
            }
            _ => {
                let captured = self.capture_source(scene);
                if let Some(src) = &captured {
                    self.panel_cached =
                        Some((panel_id.clone(), spec.width, spec.height, src.clone()));
                    self.panel_cached_spec = Some((panel_id.clone(), spec.clone()));
                }
                captured
            }
        };
        let frame = match source {
            Some(CachedTransitionSource::Pixmap(f)) => Some(f),
            _ => None,
        };
        let is_top = spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM);
        let is_bottom = spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP);
        let spatial_unit = spatial.clamp(0.0, 1.0);
        let (pivot_x, pivot_y, sx, sy, ty) = if is_top {
            (
                spec.width as f32 * 0.5,
                0.0,
                0.93 + 0.07 * spatial_unit,
                0.86 + 0.14 * spatial_unit,
                -14.0 * (1.0 - spatial),
            )
        } else if is_bottom {
            (
                spec.width as f32 * 0.5,
                spec.height as f32,
                0.93 + 0.07 * spatial_unit,
                0.86 + 0.14 * spatial_unit,
                14.0 * (1.0 - spatial),
            )
        } else {
            (
                spec.width as f32 * 0.5,
                spec.height as f32 * 0.5,
                0.90 + 0.10 * spatial_unit,
                0.90 + 0.10 * spatial_unit,
                18.0 * (1.0 - spatial),
            )
        };
        scene.transition = Some(SurfaceTransition {
            translate_x: 0.0,
            translate_y: ty,
            scale_x: sx,
            scale_y: sy,
            pivot_x,
            pivot_y,
            opacity: alpha.clamp(0.0, 1.0),
            cached_frame: frame,
            ..SurfaceTransition::default()
        });
    }

    pub fn closing_panel_surface(&self) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() || self.panel_phase != PanelPhase::Closing {
            return None;
        }
        let snap = self.closing_panel.as_ref()?;
        let t = self.panel_progress.clamp(0.0, 1.0);
        if t >= 0.999 {
            return None;
        }
        let e = Easing::EmphasizedAccel.sample(t);
        let mut spec = snap.spec.clone();
        spec.margins = snap.base_margins;
        let is_top = spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM);
        let is_bottom = spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP);
        let (pivot_x, pivot_y, sx, sy, ty) = if is_top {
            (
                spec.width as f32 * 0.5,
                0.0,
                1.0 - 0.04 * e,
                1.0 - 0.08 * e,
                -14.0 * e,
            )
        } else if is_bottom {
            (
                spec.width as f32 * 0.5,
                spec.height as f32,
                1.0 - 0.04 * e,
                1.0 - 0.08 * e,
                14.0 * e,
            )
        } else {
            (
                spec.width as f32 * 0.5,
                spec.height as f32 * 0.5,
                1.0 - 0.06 * e,
                1.0 - 0.06 * e,
                10.0 * e,
            )
        };
        let scene = build_transition_scene(
            &snap.source,
            spec.width,
            spec.height,
            SurfaceTransition {
                translate_x: 0.0,
                translate_y: ty,
                scale_x: sx,
                scale_y: sy,
                pivot_x,
                pivot_y,
                opacity: (1.0 - e).clamp(0.0, 1.0),
                ..SurfaceTransition::default()
            },
        );
        Some((spec, scene))
    }

    pub fn sync_osd(&mut self, active: bool, target_value: f32) -> (bool, f32) {
        if !self.is_active_mode() {
            self.osd_active_last = active;
            self.osd_presence.snap(if active { 1.0 } else { 0.0 });
            self.osd_level.snap(target_value);
            return (active, target_value);
        }
        if active && !self.osd_active_last {
            self.osd_presence.set_target(1.0);
            self.osd_level.snap(target_value);
            self.last_tick = Instant::now();
        } else if !active && self.osd_active_last {
            self.osd_presence.set_target(0.0);
            self.last_tick = Instant::now();
        } else if active {
            self.osd_level.set_target(target_value);
            if !self.osd_level.is_idle() {
                self.last_tick = Instant::now();
            }
        }
        self.osd_active_last = active;
        let visible = active || self.osd_presence.value() > 0.015;
        if !visible {
            self.osd_last_frame = None;
            self.osd_last_spec = None;
        }
        (visible, self.osd_level.value().clamp(0.0, 1.0))
    }

    pub fn apply_osd_transition(
        &mut self,
        active: bool,
        spec: &mut SurfaceSpec,
        scene: &mut Scene,
    ) {
        if !self.is_active_mode() {
            return;
        }
        if active {
            self.osd_last_spec = Some(spec.clone());
        }
        let p = self.osd_presence.value();
        let p_unit = p.clamp(0.0, 1.0);
        if (p - 1.0).abs() < 0.002 && self.osd_presence.is_idle() {
            if active {
                if let Some(captured) = self.capture_source(scene) {
                    self.osd_last_frame = Some(captured);
                }
            }
            return;
        }
        let ty = if spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM) {
            -26.0 * (1.0 - p_unit)
        } else if spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP) {
            26.0 * (1.0 - p_unit)
        } else {
            0.0
        };
        let cached_source = if !active {
            self.osd_last_frame.clone()
        } else {
            let captured = self.capture_source(scene);
            self.osd_last_frame = captured.clone();
            captured
        };
        let cached = match cached_source {
            Some(CachedTransitionSource::Pixmap(f)) => Some(f),
            _ => None,
        };
        scene.transition = Some(SurfaceTransition {
            translate_x: 0.0,
            translate_y: ty,
            scale_x: 0.90 + 0.10 * p_unit,
            scale_y: 0.88 + 0.12 * p_unit,
            pivot_x: spec.width as f32 * 0.5,
            pivot_y: spec.height as f32 * 0.5,
            opacity: p_unit,
            cached_frame: cached,
            ..SurfaceTransition::default()
        });
    }

    pub fn exiting_osd_surface(&self) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() || self.osd_active_last {
            return None;
        }
        let p = self.osd_presence.value();
        if p <= 0.015 {
            return None;
        }
        let spec = self.osd_last_spec.clone()?;
        let source = self.osd_last_frame.clone()?;
        let p_unit = p.clamp(0.0, 1.0);
        let ty = if spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM) {
            -26.0 * (1.0 - p_unit)
        } else if spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP) {
            26.0 * (1.0 - p_unit)
        } else {
            0.0
        };
        let scene = build_transition_scene(
            &source,
            spec.width,
            spec.height,
            SurfaceTransition {
                translate_x: 0.0,
                translate_y: ty,
                scale_x: 0.90 + 0.10 * p_unit,
                scale_y: 0.88 + 0.12 * p_unit,
                pivot_x: spec.width as f32 * 0.5,
                pivot_y: spec.height as f32 * 0.5,
                opacity: p_unit,
                ..SurfaceTransition::default()
            },
        );
        Some((spec, scene))
    }

    pub fn animate_toast(
        &mut self,
        id: u32,
        target_top: i32,
        spec: &mut SurfaceSpec,
        scene: &mut Scene,
    ) {
        if !self.is_active_mode() {
            return;
        }
        let gpu_transitions = self.gpu_transitions;
        let scale = self.scale;
        let capture = |s: &Scene| {
            if gpu_transitions {
                Some(CachedTransitionSource::Scene(strip_transition(s)))
            } else {
                SoftwareRenderer::new(scale)
                    .render_frame(s)
                    .ok()
                    .map(CachedTransitionSource::Pixmap)
            }
        };
        let track = self.toasts.entry(id).or_insert_with(|| {
            let mut slide = SpringAnimation::expressive_spatial(0.0);
            slide.set_target(1.0);
            let top = SpringAnimation::expressive_fast(target_top as f32);
            ToastTrack {
                slide,
                top,
                exiting: false,
                last_spec: None,
                last_frame: None,
            }
        });
        track.exiting = false;
        track.slide.set_target(1.0);
        track.top.set_target(target_top as f32);
        let p = track.slide.value();
        let p_unit = p.clamp(0.0, 1.0);
        let slide_x = 36.0 * (1.0 - p);
        let offset_y = (track.top.value() - target_top as f32).clamp(-64.0, 64.0);
        track.last_spec = Some(spec.clone());
        if (p - 1.0).abs() > 0.002
            || !track.slide.is_idle()
            || offset_y.abs() > 0.5
            || !track.top.is_idle()
        {
            let captured = capture(scene);
            track.last_frame = captured.clone();
            let cached = match captured {
                Some(CachedTransitionSource::Pixmap(f)) => Some(f),
                _ => None,
            };
            scene.transition = Some(SurfaceTransition {
                translate_x: slide_x,
                translate_y: offset_y,
                scale_x: 0.94 + 0.06 * p_unit,
                scale_y: 0.94 + 0.06 * p_unit,
                pivot_x: spec.width as f32,
                pivot_y: spec.height as f32 * 0.5,
                opacity: p_unit,
                cached_frame: cached,
                ..SurfaceTransition::default()
            });
        } else if track.last_frame.is_none() {
            track.last_frame = capture(scene);
        }
    }

    pub fn begin_toast_exit(&mut self, id: u32) {
        if !self.is_active_mode() {
            self.toasts.remove(&id);
            return;
        }
        if let Some(track) = self.toasts.get_mut(&id) {
            track.exiting = true;
            track.slide.set_target(0.0);
        }
    }

    pub fn toast_in_surface_progress(&self, id: u32) -> (f32, f32, bool) {
        if let Some(track) = self.toasts.get(&id) {
            let p = track.slide.value();
            (p.clamp(0.0, 1.0), 36.0 * (1.0 - p), track.exiting)
        } else {
            (1.0, 0.0, false)
        }
    }

    pub fn toast_vertical_offset(&self, id: u32, target_top: i32) -> f32 {
        if let Some(track) = self.toasts.get(&id) {
            (track.top.value() - target_top as f32).clamp(-64.0, 64.0)
        } else {
            0.0
        }
    }

    pub fn exiting_toast_ids(&self) -> Vec<u32> {
        self.toasts
            .iter()
            .filter_map(|(&id, track)| track.exiting.then_some(id))
            .collect()
    }

    pub fn exiting_toast_transition(&self, id: u32) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() {
            return None;
        }
        let track = self.toasts.get(&id)?;
        if !track.exiting {
            return None;
        }
        let p = track.slide.value();
        if p <= 0.015 {
            return None;
        }
        let mut spec = track.last_spec.clone()?;
        let source = track.last_frame.clone()?;
        let p_unit = p.clamp(0.0, 1.0);
        spec.keyboard_mode = KeyboardMode::None;
        spec.input_rect = Some((0, 0, 0, 0));
        let scene = build_transition_scene(
            &source,
            spec.width,
            spec.height,
            SurfaceTransition {
                translate_x: 36.0 * (1.0 - p),
                translate_y: 0.0,
                scale_x: 0.94 + 0.06 * p_unit,
                scale_y: 0.94 + 0.06 * p_unit,
                pivot_x: spec.width as f32,
                pivot_y: spec.height as f32 * 0.5,
                opacity: p_unit,
                ..SurfaceTransition::default()
            },
        );
        Some((spec, scene))
    }

    pub fn collect_exiting_toasts(
        &mut self,
        active_toast_ids: &HashSet<u32>,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        if !self.is_active_mode() {
            self.toasts.retain(|id, _| active_toast_ids.contains(id));
            return;
        }
        let mut dead = Vec::new();
        for (&id, track) in &mut self.toasts {
            if !active_toast_ids.contains(&id) {
                if !track.exiting {
                    track.exiting = true;
                    track.slide.set_target(0.0);
                }
                let p = track.slide.value();
                if p <= 0.015 {
                    dead.push(id);
                } else if let (Some(mut spec), Some(source)) =
                    (track.last_spec.clone(), track.last_frame.clone())
                {
                    if !surfaces.iter().any(|(existing, _)| existing.id == spec.id) {
                        let p_unit = p.clamp(0.0, 1.0);
                        spec.keyboard_mode = KeyboardMode::None;
                        spec.input_rect = Some((0, 0, 0, 0));
                        let scene = build_transition_scene(
                            &source,
                            spec.width,
                            spec.height,
                            SurfaceTransition {
                                translate_x: 36.0 * (1.0 - p),
                                translate_y: 0.0,
                                scale_x: 0.94 + 0.06 * p_unit,
                                scale_y: 0.94 + 0.06 * p_unit,
                                pivot_x: spec.width as f32,
                                pivot_y: spec.height as f32 * 0.5,
                                opacity: p_unit,
                                ..SurfaceTransition::default()
                            },
                        );
                        surfaces.push((spec, scene));
                    }
                }
            }
        }
        for id in dead {
            self.toasts.remove(&id);
        }
    }

    pub fn sync_launcher(
        &mut self,
        selected: Option<usize>,
        target_scroll: f32,
    ) -> (Option<f32>, f32) {
        if !self.is_active_mode() {
            self.launcher_scroll.snap(target_scroll);
            if let Some(idx) = selected {
                self.launcher_sel.snap(idx as f32);
            }
            return (None, target_scroll);
        }
        if !self.launcher_sel_init {
            self.launcher_scroll.snap(target_scroll);
            if let Some(idx) = selected {
                self.launcher_sel.snap(idx as f32);
                self.launcher_sel_init = true;
            }
        } else {
            self.launcher_scroll.set_target(target_scroll);
            if let Some(idx) = selected {
                let t = idx as f32;
                if (self.launcher_sel.target() - t).abs() > 0.001 {
                    self.launcher_sel.set_target(t);
                    self.last_tick = Instant::now();
                }
            }
        }
        let glide = selected
            .and_then(|_| (!self.launcher_sel.is_idle()).then_some(self.launcher_sel.value()));
        (glide, self.launcher_scroll.value())
    }

    pub fn sync_clipboard_scroll(&mut self, target_scroll: f32) -> f32 {
        if !self.is_active_mode() {
            self.clipboard_scroll.snap(target_scroll);
            return target_scroll;
        }
        if (self.clipboard_scroll.target() - target_scroll).abs() > 0.1 {
            self.clipboard_scroll.set_target(target_scroll);
            self.last_tick = Instant::now();
        }
        self.clipboard_scroll.value()
    }

    pub fn sync_settings_scroll(&mut self, target_scroll: f32) -> f32 {
        if !self.is_active_mode() {
            self.settings_scroll.snap(target_scroll);
            return target_scroll;
        }
        if (self.settings_scroll.target() - target_scroll).abs() > 0.1 {
            self.settings_scroll.set_target(target_scroll);
            self.last_tick = Instant::now();
        }
        self.settings_scroll.value()
    }

    pub fn sync_wallpaper_scroll(&mut self, target_scroll: f32) -> f32 {
        if !self.is_active_mode() {
            self.wallpaper_scroll.snap(target_scroll);
            return target_scroll;
        }
        if (self.wallpaper_scroll.target() - target_scroll).abs() > 0.1 {
            self.wallpaper_scroll.set_target(target_scroll);
            self.last_tick = Instant::now();
        }
        self.wallpaper_scroll.value()
    }

    pub fn sync_control_center(
        &mut self,
        active_tab: ControlCenterTab,
        tab_index: Option<usize>,
        volume: f32,
        mic_volume: f32,
        brightness: f32,
        dragging_slider: bool,
    ) -> (Option<f32>, f32, f32, f32, f32, f32) {
        if !self.is_active_mode() {
            self.cc_tab = Some(active_tab);
            if let Some(index) = tab_index {
                self.cc_tab_index.snap(index as f32);
            }
            self.cc_tab_animating = false;
            self.cc_vol.snap(volume);
            self.cc_mic.snap(mic_volume);
            self.cc_bright.snap(brightness);
            return (None, 0.0, 0.0, volume, mic_volume, brightness);
        }
        if !self.cc_tab_init {
            self.cc_tab = Some(active_tab);
            if let Some(index) = tab_index {
                self.cc_tab_index.snap(index as f32);
            }
            self.cc_tab_init = true;
        } else if self.cc_tab != Some(active_tab) {
            let prev_idx = self.cc_tab_index.target();
            self.cc_tab_dir = if let Some(index) = tab_index {
                if (index as f32) >= prev_idx {
                    1.0
                } else {
                    -1.0
                }
            } else {
                1.0
            };
            self.cc_tab = Some(active_tab);
            if let Some(index) = tab_index {
                self.cc_tab_index.set_target(index as f32);
            }
            self.cc_tab_started = Instant::now();
            self.cc_tab_animating = true;
            self.last_tick = self.cc_tab_started;
        }
        if !self.cc_sliders_init || dragging_slider {
            self.cc_vol.snap(volume);
            self.cc_mic.snap(mic_volume);
            self.cc_bright.snap(brightness);
            self.cc_sliders_init = true;
        } else {
            if (self.cc_vol.target() - volume).abs() > 0.001 {
                self.cc_vol.set_target(volume);
                self.last_tick = Instant::now();
            }
            if (self.cc_mic.target() - mic_volume).abs() > 0.001 {
                self.cc_mic.set_target(mic_volume);
                self.last_tick = Instant::now();
            }
            if (self.cc_bright.target() - brightness).abs() > 0.001 {
                self.cc_bright.set_target(brightness);
                self.last_tick = Instant::now();
            }
        }
        let (tab_offset_y, tab_fade) = if self.cc_tab_animating {
            let dur = 340.0 / self.speed;
            let raw = (Instant::now()
                .duration_since(self.cc_tab_started)
                .as_secs_f32()
                * 1000.0
                / dur)
                .clamp(0.0, 1.0);
            let spatial = Easing::ExpressiveDefaultSpatial.sample(raw);
            let alpha = Easing::ExpressiveFastEffects.sample(raw);
            (
                self.cc_tab_dir * 24.0 * (1.0 - spatial),
                (1.0 - alpha) * 0.7,
            )
        } else {
            (0.0, 0.0)
        };
        let sidebar_indicator = tab_index
            .is_some()
            .then(|| (!self.cc_tab_index.is_idle()).then_some(self.cc_tab_index.value()))
            .flatten();
        (
            sidebar_indicator,
            tab_offset_y,
            tab_fade,
            self.cc_vol.value().clamp(0.0, 1.0),
            self.cc_mic.value().clamp(0.0, 1.0),
            self.cc_bright.value().clamp(0.0, 1.0),
        )
    }

    pub fn begin_wallpaper_transition(
        &mut self,
        new_path: Option<&str>,
        prev_scene: Option<&Scene>,
        next_scene: &Scene,
    ) {
        let next_owned = new_path.map(str::to_owned);
        if self.wp_last_path == next_owned {
            return;
        }
        let had_previous = self.wp_last_path.is_some();
        self.wp_last_path = next_owned;
        if !self.is_active_mode() || !had_previous || self.wp_duration_ms <= 0.0 {
            self.wp_prev = None;
            self.wp_next = None;
            self.wp_animating = false;
            return;
        }
        let prev = prev_scene.and_then(|s| self.capture_source(s));
        let next = self.capture_source(next_scene);
        if let (Some(prev), Some(next)) = (prev, next) {
            self.wp_prev = Some(prev);
            self.wp_next = Some(next);
            self.wp_started = Instant::now();
            self.wp_animating = true;
            self.last_tick = self.wp_started;
        }
    }

    pub fn wallpaper_transition_scene(&self, width: u32, height: u32) -> Option<Scene> {
        if !self.is_active_mode() || !self.wp_animating {
            return None;
        }
        let prev = self.wp_prev.as_ref()?;
        let next = self.wp_next.as_ref()?;
        let dur = (self.wp_duration_ms / self.speed).max(1.0);
        let raw = (Instant::now().duration_since(self.wp_started).as_secs_f32() * 1000.0 / dur)
            .clamp(0.0, 1.0);
        let fade = Easing::ExpressiveDefaultEffects.sample(raw);
        let zoom = Easing::EmphasizedDecel.sample(raw);
        let scale = 1.032 - 0.032 * zoom;
        let mut tr = SurfaceTransition {
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: scale,
            scale_y: scale,
            pivot_x: width as f32 * 0.5,
            pivot_y: height as f32 * 0.5,
            opacity: fade,
            crossfade_alpha: 1.0,
            ..SurfaceTransition::default()
        };
        match prev {
            CachedTransitionSource::Pixmap(f) => tr.crossfade_from = Some(f.clone()),
            CachedTransitionSource::Scene(s) => tr.crossfade_from_scene = Some(s.clone()),
        }
        Some(build_transition_scene(next, width, height, tr))
    }

    pub fn is_wallpaper_animating(&self) -> bool {
        self.is_active_mode() && self.wp_animating
    }

    pub fn notify_locked(&mut self, locked: bool) {
        if locked == self.lock_was_locked {
            return;
        }
        self.lock_was_locked = locked;
        if locked && self.is_active_mode() {
            self.lock_started = Instant::now();
            self.lock_animating = true;
            self.last_tick = self.lock_started;
        } else {
            self.lock_animating = false;
        }
    }

    pub fn apply_lock_transition(&self, width: u32, height: u32, scene: &mut Scene) {
        if !self.is_active_mode() || !self.lock_animating {
            return;
        }
        let dur = 420.0 / self.speed;
        let raw = (Instant::now()
            .duration_since(self.lock_started)
            .as_secs_f32()
            * 1000.0
            / dur)
            .clamp(0.0, 1.0);
        let spatial = Easing::ExpressiveDefaultSpatial.sample(raw).clamp(0.0, 1.0);
        let alpha = Easing::ExpressiveFastEffects.sample(raw);
        scene.transition = Some(SurfaceTransition {
            translate_x: 0.0,
            translate_y: 16.0 * (1.0 - spatial),
            scale_x: 0.95 + 0.05 * spatial,
            scale_y: 0.95 + 0.05 * spatial,
            pivot_x: width as f32 * 0.5,
            pivot_y: height as f32 * 0.5,
            opacity: alpha,
            ..SurfaceTransition::default()
        });
    }

    pub fn has_bar_animations(&self) -> bool {
        self.is_active_mode()
            && (!self.ws_spring.is_idle()
                || !self.hover_x.is_idle()
                || !self.hover_y.is_idle()
                || !self.hover_w.is_idle()
                || !self.hover_h.is_idle()
                || !self.hover_alpha.is_idle())
    }

    pub fn has_panel_animations(&self) -> bool {
        self.is_active_mode()
            && (matches!(self.panel_phase, PanelPhase::Opening | PanelPhase::Closing)
                || !self.launcher_sel.is_idle()
                || !self.launcher_scroll.is_idle()
                || !self.clipboard_scroll.is_idle()
                || !self.settings_scroll.is_idle()
                || !self.wallpaper_scroll.is_idle()
                || !self.cc_tab_index.is_idle()
                || self.cc_tab_animating
                || !self.cc_vol.is_idle()
                || !self.cc_mic.is_idle()
                || !self.cc_bright.is_idle())
    }

    pub fn has_osd_animations(&self) -> bool {
        self.is_active_mode() && (!self.osd_presence.is_idle() || !self.osd_level.is_idle())
    }

    pub fn has_toast_animations(&self) -> bool {
        (self.is_active_mode()
            && self
                .toasts
                .values()
                .any(|t| !t.slide.is_idle() || !t.top.is_idle()))
            || self.toast_countdown_active
    }

    pub fn has_wallpaper_animations(&self) -> bool {
        self.is_active_mode() && self.wp_animating
    }

    pub fn begin_idle_grace(&mut self, generation: u64, started: Instant, fade: Duration) {
        self.idle_grace = Some((generation, started, fade));
        self.idle_grace_progress = if self.is_active_mode() { 0.0 } else { 1.0 };
        self.last_tick = started;
    }

    pub fn end_idle_grace(&mut self, generation: u64) -> bool {
        if self.idle_grace.is_some_and(|(gen, _, _)| gen == generation) {
            self.idle_grace = None;
            self.idle_grace_progress = 0.0;
            true
        } else {
            false
        }
    }

    pub fn clear_idle_grace(&mut self) {
        self.idle_grace = None;
        self.idle_grace_progress = 0.0;
    }

    pub fn idle_grace_progress(&self) -> Option<f32> {
        self.idle_grace.map(|_| self.idle_grace_progress)
    }

    pub fn has_idle_grace_animations(&self) -> bool {
        self.is_active_mode() && self.idle_grace.is_some() && self.idle_grace_progress < 1.0
    }

    pub fn tick_idle_grace(&mut self, now: Instant) -> bool {
        let Some((_, started, fade)) = self.idle_grace else {
            return false;
        };
        let next = if !self.is_active_mode() {
            1.0
        } else {
            (now.saturating_duration_since(started).as_secs_f32() / fade.as_secs_f32().max(0.05))
                .clamp(0.0, 1.0)
        };
        let changed = (next - self.idle_grace_progress).abs() > 0.0005 || next < 1.0;
        self.idle_grace_progress = next;
        changed
    }

    pub fn has_lock_animations(&self) -> bool {
        self.is_active_mode() && self.lock_animating
    }

    pub fn has_active_animations(&self) -> bool {
        self.has_bar_animations()
            || self.has_panel_animations()
            || self.has_osd_animations()
            || self.has_toast_animations()
            || self.has_wallpaper_animations()
            || self.has_lock_animations()
            || self.has_idle_grace_animations()
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.has_active_animations() {
            self.last_tick = now;
            return false;
        }
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_tick = now;

        match self.panel_phase {
            PanelPhase::Opening => {
                let dur = 200.0 / self.speed;
                let p = (now
                    .saturating_duration_since(self.panel_started)
                    .as_secs_f32()
                    * 1000.0
                    / dur)
                    .clamp(0.0, 1.0);
                self.panel_progress = p;
                if p >= 1.0 {
                    self.panel_phase = PanelPhase::Open;
                    self.panel_cached = None;
                    self.panel_cached_spec = None;
                }
            }
            PanelPhase::Closing => {
                let dur = 150.0 / self.speed;
                let p = (now
                    .saturating_duration_since(self.panel_started)
                    .as_secs_f32()
                    * 1000.0
                    / dur)
                    .clamp(0.0, 1.0);
                self.panel_progress = p;
                if p >= 1.0 {
                    self.panel_phase = PanelPhase::Idle;
                    self.closing_panel = None;
                }
            }
            PanelPhase::Idle | PanelPhase::Open => {}
        }

        self.ws_spring.advance(dt);
        if self.ws_spring.is_idle() {
            self.ws_prev = None;
        }

        self.hover_x.advance(dt);
        self.hover_y.advance(dt);
        self.hover_w.advance(dt);
        self.hover_h.advance(dt);
        self.hover_alpha.advance(dt);

        self.osd_presence.advance(dt);
        self.osd_level.advance(dt);
        if !self.osd_active_last && self.osd_presence.value() <= 0.015 {
            self.osd_presence.snap(0.0);
            self.osd_last_frame = None;
            self.osd_last_spec = None;
        }

        for track in self.toasts.values_mut() {
            track.slide.advance(dt);
            track.top.advance(dt);
        }
        self.toasts
            .retain(|_, track| !(track.exiting && track.slide.value() <= 0.015));

        self.launcher_sel.advance(dt);
        self.launcher_scroll.advance(dt);
        self.clipboard_scroll.advance(dt);
        self.settings_scroll.advance(dt);
        self.wallpaper_scroll.advance(dt);

        self.cc_tab_index.advance(dt);
        if self.cc_tab_animating {
            let dur = 340.0 / self.speed;
            if now
                .saturating_duration_since(self.cc_tab_started)
                .as_secs_f32()
                * 1000.0
                >= dur
            {
                self.cc_tab_animating = false;
            }
        }
        self.cc_vol.advance(dt);
        self.cc_mic.advance(dt);
        self.cc_bright.advance(dt);

        if self.wp_animating {
            let dur = (self.wp_duration_ms / self.speed).max(1.0);
            if now.saturating_duration_since(self.wp_started).as_secs_f32() * 1000.0 >= dur {
                self.wp_animating = false;
                self.wp_prev = None;
                self.wp_next = None;
            }
        }

        if self.lock_animating {
            let dur = 420.0 / self.speed;
            if now
                .saturating_duration_since(self.lock_started)
                .as_secs_f32()
                * 1000.0
                >= dur
            {
                self.lock_animating = false;
            }
        }

        let _ = self.tick_idle_grace(now);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressive_curves_produce_overshoot_and_settle() {
        let fast_peak = (0..=100)
            .map(|i| Easing::ExpressiveFastSpatial.sample(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        let default_peak = (0..=100)
            .map(|i| Easing::ExpressiveDefaultSpatial.sample(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(
            fast_peak > 1.05,
            "fast spatial should overshoot: {fast_peak}"
        );
        assert!(
            default_peak > 1.01,
            "default spatial should gently overshoot: {default_peak}"
        );
        assert!((Easing::ExpressiveDefaultSpatial.sample(1.0) - 1.0).abs() < 0.001);
        assert!((Easing::ExpressiveFastEffects.sample(1.0) - 1.0).abs() < 0.001);
    }

    #[test]
    fn liquid_workspace_spring_transitions_and_settles_to_zero_idle_cost() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.0, false);
        assert!(!motion.has_active_animations());
        motion.notify_workspace(3);
        assert!(motion.has_active_animations());
        assert_eq!(motion.bar_motion().prev_workspace, Some(1));
        let mut t = Instant::now();
        for _ in 0..120 {
            t += std::time::Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_active_animations());
        assert_eq!(motion.bar_motion().prev_workspace, None);
        assert!((motion.bar_motion().workspace_progress - 1.0).abs() < 0.01);
    }

    #[test]
    fn reduced_motion_disables_all_active_animations() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.0, true);
        motion.notify_workspace(4);
        assert!(!motion.has_active_animations());
        assert_eq!(motion.bar_motion().prev_workspace, None);
    }

    #[test]
    fn gpu_transitions_keep_scene_sources_without_cpu_pixmap_capture() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.0, false);
        motion.set_gpu_transitions(true);

        let mut prev = Scene::new(100, 60);
        prev.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, 100.0, 60.0),
            color: kaze_render::Color::rgba(10, 20, 30, 255),
        });
        let mut next = Scene::new(100, 60);
        next.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, 100.0, 60.0),
            color: kaze_render::Color::rgba(40, 50, 60, 255),
        });
        motion.begin_wallpaper_transition(Some("/a.png"), None, &prev);
        motion.begin_wallpaper_transition(Some("/b.png"), Some(&prev), &next);
        let scene = motion
            .wallpaper_transition_scene(100, 60)
            .expect("gpu wallpaper transition");
        let tr = scene.transition.as_ref().expect("transition");
        assert!(tr.cached_frame.is_none());
        assert!(tr.crossfade_from.is_none());
        assert!(tr.crossfade_from_scene.is_some());
        assert!(!scene.commands.is_empty());
    }
}
