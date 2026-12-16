use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kaze_config::config_types::{WallpaperConfig, WallpaperTransition};
use kaze_render::animation::{Easing, SpringAnimation};
use kaze_render::core::styles::ColorF;
use kaze_render::core::Rect as RenderRect;
use kaze_render::{FramePixmap, Scene, SoftwareRenderer, SurfaceTransition};
use kaze_shell_bar::parity_bar::BarMotion;
use kaze_shell_panels::control_center::ControlCenterTab;
use kaze_shell_panels::panel_manager::PanelId;
use kaze_shell_wayland::layer_spec::{Anchor, KeyboardMode, SurfaceSpec};
use kaze_ui::geometry::{Point, Rect};

pub(crate) fn panel_buttons_only(panel: &PanelId) -> bool {
    matches!(
        panel,
        PanelId::Clipboard | PanelId::Notifications | PanelId::Overview | PanelId::Switcher
    ) || matches!(panel, PanelId::Custom(name) if matches!(name.as_str(), "wallpaper" | "theme-hub" | "keybinds" | "setup-wizard" | "color-picker"))
}

pub fn is_instant_overlay_panel(panel: &PanelId) -> bool {
    matches!(
        panel,
        PanelId::Custom(name)
            if matches!(name.as_str(), "region-capture" | "eyedropper" | "annotate")
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PanelPhase {
    Idle,
    Opening,
    Open,
    Closing,
}

#[derive(Clone)]
pub enum CachedTransitionSource {
    Pixmap(FramePixmap, Arc<Scene>),
    Scene(Arc<Scene>),
}

#[derive(Clone)]
pub struct TooltipSnapshot {
    pub text: String,
    pub anchor_rect: Rect,
    pub edge: String,
    pub from_dock: bool,
    pub output: Option<String>,
}

fn px_spring(value: f32, stiffness: f32, damping: f32) -> SpringAnimation {
    let mut spring = SpringAnimation::new(value, stiffness, damping);
    spring.set_rest_threshold(0.05);
    spring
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
        CachedTransitionSource::Pixmap(frame, logical) => {
            transition.cached_frame = Some(frame.clone());
            transition.cached_frame_scene = Some(logical.clone());
            Scene::new(width, height).with_transition(transition)
        }
        CachedTransitionSource::Scene(scene) => {
            let mut out = (**scene).clone();
            out.transition = Some(transition);
            out
        }
    }
}

fn sync_scroll_spring(
    live_active: bool,
    spring: &mut SpringAnimation,
    last_tick: &mut Instant,
    target_scroll: f32,
) -> f32 {
    if !live_active {
        spring.snap(target_scroll);
        return target_scroll;
    }
    if (spring.target() - target_scroll).abs() > 0.1 {
        spring.set_target(target_scroll);
        *last_tick = Instant::now();
    }
    spring.value()
}

#[allow(clippy::too_many_arguments)]
fn droplet_mask_for_edge(
    edge: &str,
    dest_x: f32,
    dest_y: f32,
    dest_w: f32,
    dest_h: f32,
    anchor_x: f32,
    anchor_y: f32,
    p: f32,
    rest_radius: f32,
    outline: ColorF,
    accent: ColorF,
) -> (Option<RenderRect>, [f32; 4], Option<ColorF>, f32) {
    let p = p.clamp(0.0, 1.0);
    let safe_w = dest_w.max(1.0);
    let safe_h = dest_h.max(1.0);
    let rest_r = rest_radius.clamp(2.0, safe_w.min(safe_h) * 0.5);
    if p >= 0.996 {
        return (None, [rest_r; 4], None, 0.0);
    }
    let s = p * p * (3.0 - 2.0 * p);
    let p_lead = (0.35 * s + 0.65 * p).clamp(0.0, 1.0);
    let p_cross = p.powf(1.55).clamp(0.0, 1.0);
    let min_lead = 22.0_f32.min(safe_w.min(safe_h));
    let min_cross = 32.0_f32.min(safe_w.min(safe_h));
    let (cur_w, cur_h, mx, my) = match edge {
        "left" => {
            let cw = (min_lead + (safe_w - min_lead) * p_lead).clamp(min_lead, safe_w);
            let ch = (min_cross + (safe_h - min_cross) * p_cross).clamp(min_cross, safe_h);
            let ratio = ((anchor_y - dest_y) / safe_h).clamp(0.08, 0.92);
            let y = (anchor_y - ch * ratio).clamp(dest_y, (dest_y + safe_h - ch).max(dest_y));
            (cw, ch, dest_x, y)
        }
        "right" => {
            let cw = (min_lead + (safe_w - min_lead) * p_lead).clamp(min_lead, safe_w);
            let ch = (min_cross + (safe_h - min_cross) * p_cross).clamp(min_cross, safe_h);
            let ratio = ((anchor_y - dest_y) / safe_h).clamp(0.08, 0.92);
            let x = (dest_x + safe_w - cw).max(dest_x);
            let y = (anchor_y - ch * ratio).clamp(dest_y, (dest_y + safe_h - ch).max(dest_y));
            (cw, ch, x, y)
        }
        "bottom" => {
            let cw = (min_cross + (safe_w - min_cross) * p_cross).clamp(min_cross, safe_w);
            let ch = (min_lead + (safe_h - min_lead) * p_lead).clamp(min_lead, safe_h);
            let ratio = ((anchor_x - dest_x) / safe_w).clamp(0.08, 0.92);
            let x = (anchor_x - cw * ratio).clamp(dest_x, (dest_x + safe_w - cw).max(dest_x));
            let y = (dest_y + safe_h - ch).max(dest_y);
            (cw, ch, x, y)
        }
        "center" => {
            let cw = (min_cross + (safe_w - min_cross) * p_lead).clamp(min_cross, safe_w);
            let ch = (min_cross + (safe_h - min_cross) * p_lead).clamp(min_cross, safe_h);
            let x = dest_x + (safe_w - cw) * 0.5;
            let y = dest_y + (safe_h - ch) * 0.5;
            (cw, ch, x, y)
        }
        _ => {
            let cw = (min_cross + (safe_w - min_cross) * p_cross).clamp(min_cross, safe_w);
            let ch = (min_lead + (safe_h - min_lead) * p_lead).clamp(min_lead, safe_h);
            let ratio = ((anchor_x - dest_x) / safe_w).clamp(0.08, 0.92);
            let x = (anchor_x - cw * ratio).clamp(dest_x, (dest_x + safe_w - cw).max(dest_x));
            (cw, ch, x, dest_y)
        }
    };
    let max_r = (cur_w.min(cur_h) * 0.5).max(rest_r);
    let lead_r = (rest_r + (max_r - rest_r) * (1.0 - p).powf(1.25)).min(max_r);
    let base_r = (rest_r + (max_r * 0.7 - rest_r).max(0.0) * (1.0 - p).powf(1.55)).min(max_r);
    let radii = match edge {
        "left" => [base_r, lead_r, lead_r, base_r],
        "right" => [lead_r, base_r, base_r, lead_r],
        "bottom" => [lead_r, lead_r, base_r, base_r],
        "center" => [lead_r; 4],
        _ => [base_r, base_r, lead_r, lead_r],
    };
    let mix = 0.38 * (1.0 - p);
    let border_a = (outline.a.max(0.45) + 0.35 * (1.0 - p)).min(0.95);
    let border_color = ColorF::rgba(
        outline.r + (accent.r - outline.r) * mix,
        outline.g + (accent.g - outline.g) * mix,
        outline.b + (accent.b - outline.b) * mix,
        border_a,
    );
    (
        Some(RenderRect::new(mx, my, cur_w, cur_h)),
        radii,
        Some(border_color),
        1.5,
    )
}

#[allow(clippy::too_many_arguments)]
fn panel_surface_transform(
    spec: &SurfaceSpec,
    anchor_xy: (Option<f32>, Option<f32>),
    progress: f32,
    closing: bool,
    handoff_offset: (f32, f32),
    bar_edge: &str,
    rest_radius: f32,
    outline: ColorF,
    accent: ColorF,
) -> SurfaceTransition {
    let p = progress.clamp(0.0, 1.0);
    let w = spec.width.max(1) as f32;
    let h = spec.height.max(1) as f32;
    let (content_x, content_y, content_w, content_h) = match spec.input_rect {
        Some((ix, iy, iw, ih)) if iw > 0 && ih > 0 => (ix as f32, iy as f32, iw as f32, ih as f32),
        _ => (0.0, 0.0, w, h),
    };
    let edge = if spec.anchor.is_empty() {
        "center"
    } else if matches!(bar_edge, "left" | "right" | "top" | "bottom") {
        bar_edge
    } else if spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP) {
        "bottom"
    } else if spec.anchor.contains(Anchor::LEFT) && !spec.anchor.contains(Anchor::RIGHT) {
        "left"
    } else if spec.anchor.contains(Anchor::RIGHT) && !spec.anchor.contains(Anchor::LEFT) {
        "right"
    } else {
        "top"
    };
    let s = p * p * (3.0 - 2.0 * p);
    let p_lead = (0.35 * s + 0.65 * p).clamp(0.0, 1.0);
    let p_cross = p.powf(1.55).clamp(0.0, 1.0);
    let (pivot_x, pivot_y, sx, sy, tx, ty) = match edge {
        "left" => {
            let py = anchor_xy.1.map_or(content_y + content_h * 0.5, |ay| {
                (ay - spec.margins.0 as f32).clamp(
                    content_y + 24.0_f32.min(content_h * 0.4),
                    content_y + content_h - 24.0_f32.min(content_h * 0.4),
                )
            });
            (
                content_x,
                py,
                0.94 + 0.06 * p_lead,
                0.94 + 0.06 * p_cross,
                0.0,
                handoff_offset.1 * (1.0 - p),
            )
        }
        "right" => {
            let py = anchor_xy.1.map_or(content_y + content_h * 0.5, |ay| {
                (ay - spec.margins.0 as f32).clamp(
                    content_y + 24.0_f32.min(content_h * 0.4),
                    content_y + content_h - 24.0_f32.min(content_h * 0.4),
                )
            });
            (
                content_x + content_w,
                py,
                0.94 + 0.06 * p_lead,
                0.94 + 0.06 * p_cross,
                0.0,
                handoff_offset.1 * (1.0 - p),
            )
        }
        "bottom" => {
            let px = anchor_xy.0.map_or(content_x + content_w * 0.5, |ax| {
                (ax - spec.margins.3 as f32).clamp(
                    content_x + 24.0_f32.min(content_w * 0.4),
                    content_x + content_w - 24.0_f32.min(content_w * 0.4),
                )
            });
            (
                px,
                content_y + content_h,
                0.94 + 0.06 * p_cross,
                0.94 + 0.06 * p_lead,
                handoff_offset.0 * (1.0 - p),
                0.0,
            )
        }
        "center" => {
            let slide = if closing { 8.0 } else { 14.0 };
            (
                content_x + content_w * 0.5,
                content_y + content_h * 0.5,
                0.94 + 0.06 * p_lead,
                0.94 + 0.06 * p_lead,
                handoff_offset.0 * (1.0 - p),
                (handoff_offset.1 + slide) * (1.0 - p),
            )
        }
        _ => {
            let px = anchor_xy.0.map_or(content_x + content_w * 0.5, |ax| {
                (ax - spec.margins.3 as f32).clamp(
                    content_x + 24.0_f32.min(content_w * 0.4),
                    content_x + content_w - 24.0_f32.min(content_w * 0.4),
                )
            });
            (
                px,
                content_y,
                0.94 + 0.06 * p_cross,
                0.94 + 0.06 * p_lead,
                handoff_offset.0 * (1.0 - p),
                0.0,
            )
        }
    };
    let sx = sx.min(1.0);
    let sy = sy.min(1.0);
    let dest_x = tx + pivot_x * (1.0 - sx) + content_x * sx;
    let dest_y = ty + pivot_y * (1.0 - sy) + content_y * sy;
    let dest_w = content_w * sx;
    let dest_h = content_h * sy;
    let (clip_rect, clip_radii, clip_border_color, clip_border_width) = droplet_mask_for_edge(
        edge,
        dest_x,
        dest_y,
        dest_w,
        dest_h,
        tx + pivot_x,
        ty + pivot_y,
        p,
        rest_radius,
        outline,
        accent,
    );
    let opacity = if closing {
        (p * 1.4).clamp(0.0, 1.0).powf(0.85).clamp(0.0, 1.0)
    } else {
        Easing::EmphasizedDecel
            .sample((p * 1.8).clamp(0.0, 1.0))
            .clamp(0.0, 1.0)
    };
    SurfaceTransition {
        translate_x: tx,
        translate_y: ty,
        scale_x: sx,
        scale_y: sy,
        pivot_x,
        pivot_y,
        opacity,
        clip_rect,
        clip_radii,
        clip_border_color,
        clip_border_width,
        ..SurfaceTransition::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn directional_popup_transition(
    edge: &str,
    p: f32,
    travel: f32,
    min_scale: f32,
    w: u32,
    h: u32,
    exiting: bool,
    rest_radius: f32,
    outline: ColorF,
    accent: ColorF,
) -> SurfaceTransition {
    let p = p.clamp(0.0, 1.0);
    let fw = w.max(1) as f32;
    let fh = h.max(1) as f32;
    let (tx, ty, px, py) = match edge {
        "bottom" => (0.0, travel * (1.0 - p), fw * 0.5, fh),
        "left" => (-travel * (1.0 - p), 0.0, 0.0, fh * 0.5),
        "right" => (travel * (1.0 - p), 0.0, fw, fh * 0.5),
        _ => (0.0, -travel * (1.0 - p), fw * 0.5, 0.0),
    };
    let scale = (min_scale + (1.0 - min_scale) * p).min(1.0);
    let dest_x = tx + px * (1.0 - scale);
    let dest_y = ty + py * (1.0 - scale);
    let dest_w = fw * scale;
    let dest_h = fh * scale;
    let (clip_rect, clip_radii, clip_border_color, clip_border_width) = droplet_mask_for_edge(
        edge,
        dest_x,
        dest_y,
        dest_w,
        dest_h,
        tx + px,
        ty + py,
        p,
        rest_radius,
        outline,
        accent,
    );
    let opacity = if exiting {
        (p * 1.4).clamp(0.0, 1.0).powf(0.85).clamp(0.0, 1.0)
    } else {
        Easing::EmphasizedDecel
            .sample((p * 1.75).clamp(0.0, 1.0))
            .clamp(0.0, 1.0)
    };
    SurfaceTransition {
        translate_x: tx,
        translate_y: ty,
        scale_x: scale,
        scale_y: scale,
        pivot_x: px,
        pivot_y: py,
        opacity,
        clip_rect,
        clip_radii,
        clip_border_color,
        clip_border_width,
        ..SurfaceTransition::default()
    }
}

fn anchor_toast_transform(
    spec: &SurfaceSpec,
    p: f32,
    offset_y: f32,
    swipe_x: f32,
    exit_dir_x: f32,
    exit_start_x: f32,
    exiting: bool,
) -> SurfaceTransition {
    let p = p.clamp(0.0, 1.0);
    let w = spec.width.max(1) as f32;
    let h = spec.height.max(1) as f32;
    let is_left = spec.anchor.contains(Anchor::LEFT) && !spec.anchor.contains(Anchor::RIGHT);
    let is_right = spec.anchor.contains(Anchor::RIGHT) && !spec.anchor.contains(Anchor::LEFT);
    let is_bottom = spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP);
    if exiting && exit_dir_x.abs() > 0.5 {
        let dir = if exit_dir_x < 0.0 { -1.0 } else { 1.0 };
        let end_x = dir * (w + 48.0);
        let t = Easing::ExpressiveFastEffects
            .sample(1.0 - p)
            .clamp(0.0, 1.0);
        let tx = exit_start_x + (end_x - exit_start_x) * t;
        let drag_ratio = (tx.abs() / (w * 1.15)).clamp(0.0, 1.0);
        let opacity = (p.powf(0.8) * (1.0 - drag_ratio * 0.72)).clamp(0.0, 1.0);
        let scale = (0.95 + 0.05 * p).clamp(0.92, 1.0);
        return SurfaceTransition {
            translate_x: tx,
            translate_y: offset_y,
            scale_x: scale,
            scale_y: scale,
            pivot_x: w * 0.5,
            pivot_y: h * 0.5,
            opacity,
            ..SurfaceTransition::default()
        };
    }
    let (base_tx, ty, px, py) = if is_left {
        (-36.0 * (1.0 - p), offset_y, 0.0, h * 0.5)
    } else if is_right {
        (36.0 * (1.0 - p), offset_y, w, h * 0.5)
    } else if is_bottom {
        (0.0, offset_y + 24.0 * (1.0 - p), w * 0.5, h)
    } else {
        (0.0, offset_y - 24.0 * (1.0 - p), w * 0.5, 0.0)
    };
    let swipe_clamped = if swipe_x.is_finite() {
        swipe_x.clamp(-(w + 48.0), w + 48.0)
    } else {
        0.0
    };
    let drag_ratio = (swipe_clamped.abs() / w).clamp(0.0, 1.0);
    let tx = base_tx + swipe_clamped;
    let base_scale = (0.94 + 0.06 * p).min(1.0);
    let scale = (base_scale * (1.0 - drag_ratio * 0.025)).clamp(0.90, 1.0);
    let base_opacity = if exiting {
        p.powf(0.85).clamp(0.0, 1.0)
    } else {
        Easing::ExpressiveFastEffects.sample(p).clamp(0.0, 1.0)
    };
    let drag_alpha = (1.0 - drag_ratio * 0.62).clamp(0.25, 1.0);
    let opacity = (base_opacity * drag_alpha).clamp(0.0, 1.0);
    let (pivot_x, pivot_y) = if swipe_clamped.abs() > 0.5 {
        (w * 0.5, h * 0.5)
    } else {
        (px, py)
    };
    SurfaceTransition {
        translate_x: tx,
        translate_y: ty,
        scale_x: scale,
        scale_y: scale,
        pivot_x,
        pivot_y,
        opacity,
        ..SurfaceTransition::default()
    }
}

fn osd_phase_opacity(p: f32, exiting: bool) -> f32 {
    if exiting {
        p.powf(0.85).clamp(0.0, 1.0)
    } else {
        Easing::ExpressiveFastEffects.sample(p).clamp(0.0, 1.0)
    }
}

fn anchor_osd_transform(spec: &SurfaceSpec, p: f32, opacity: f32) -> SurfaceTransition {
    let p = p.clamp(0.0, 1.0);
    let w = spec.width.max(1) as f32;
    let h = spec.height.max(1) as f32;
    let is_top = spec.anchor.contains(Anchor::TOP) && !spec.anchor.contains(Anchor::BOTTOM);
    let is_bottom = spec.anchor.contains(Anchor::BOTTOM) && !spec.anchor.contains(Anchor::TOP);
    let is_left = spec.anchor.contains(Anchor::LEFT) && !spec.anchor.contains(Anchor::RIGHT);
    let is_right = spec.anchor.contains(Anchor::RIGHT) && !spec.anchor.contains(Anchor::LEFT);
    let (tx, ty, px, py) = if is_top {
        (0.0, -20.0 * (1.0 - p), w * 0.5, 0.0)
    } else if is_bottom {
        (0.0, 20.0 * (1.0 - p), w * 0.5, h)
    } else if is_left {
        (-20.0 * (1.0 - p), 0.0, 0.0, h * 0.5)
    } else if is_right {
        (20.0 * (1.0 - p), 0.0, w, h * 0.5)
    } else {
        (0.0, 0.0, w * 0.5, h * 0.5)
    };
    let sx = (0.92 + 0.08 * p).min(1.0);
    let sy = (0.92 + 0.08 * p).min(1.0);
    SurfaceTransition {
        translate_x: tx,
        translate_y: ty,
        scale_x: sx,
        scale_y: sy,
        pivot_x: px,
        pivot_y: py,
        opacity,
        ..SurfaceTransition::default()
    }
}

#[derive(Clone)]
pub struct ClosingPanelSnapshot {
    pub spec: SurfaceSpec,
    pub source: CachedTransitionSource,
    pub base_margins: (i32, i32, i32, i32),
}

struct HandoffClosingPanel {
    snapshot: ClosingPanelSnapshot,
    spring: SpringAnimation,
    anchor_xy: (Option<f32>, Option<f32>),
    handoff_offset: (f32, f32),
    bar_edge: String,
}

#[derive(Clone)]
struct SurfacePose {
    size: Point,
    offset: Point,
    scale: Point,
    clip: RenderRect,
    radii: kaze_render::core::styles::Radii,
}

impl SurfacePose {
    fn from_scene(scene: &Scene) -> Option<Self> {
        let tr = scene.transition.as_ref()?;
        let bounds = RenderRect::new(0.0, 0.0, scene.width as f32, scene.height as f32);
        let clip = if tr.opacity <= 0.001 {
            RenderRect::default()
        } else {
            tr.clip_rect.unwrap_or(bounds)
        };
        let [tl, tr_radius, br, bl] = tr.clip_radii;
        Some(Self {
            size: Point {
                x: bounds.width,
                y: bounds.height,
            },
            offset: Point {
                x: tr.translate_x + tr.pivot_x * (1.0 - tr.scale_x),
                y: tr.translate_y + tr.pivot_y * (1.0 - tr.scale_y),
            },
            scale: Point {
                x: tr.scale_x,
                y: tr.scale_y,
            },
            clip,
            radii: kaze_render::core::styles::Radii {
                tl,
                tr: tr_radius,
                br,
                bl,
            },
        })
    }

    fn source_point(&self, p: Point) -> Option<Point> {
        let r = self.clip;
        if !(0.0..self.size.x).contains(&p.x)
            || !(0.0..self.size.y).contains(&p.y)
            || !(r.x..r.right()).contains(&p.x)
            || !(r.y..r.bottom()).contains(&p.y)
            || kaze_render::backend::analytic::rounded_box_sdf(
                p.x - r.x,
                p.y - r.y,
                r,
                self.radii,
                Default::default(),
                Default::default(),
            ) > 0.0
        {
            return None;
        }
        Some(self.unclipped_source_point(p))
    }

    fn unclipped_source_point(&self, p: Point) -> Point {
        Point {
            x: (p.x - self.offset.x) / self.scale.x,
            y: (p.y - self.offset.y) / self.scale.y,
        }
    }
}

struct TrayScrollTrack {
    pose: Option<SurfacePose>,
    rendered_width: Option<u32>,
    spring: SpringAnimation,
    rendered: f32,
}

struct TrayHoverTrack {
    y: SpringAnimation,
    h: SpringAnimation,
    alpha: SpringAnimation,
    active: bool,
}

#[derive(Clone)]
struct ToastTrack {
    slide: SpringAnimation,
    views: Vec<ToastView>,
    swipe_surface: Option<String>,
    swipe_x: SpringAnimation,
    dragging: bool,
    exit_dir_x: f32,
    exit_start_x: f32,
    exiting: bool,
}

#[derive(Clone)]
struct ToastView {
    output: Option<String>,
    top: SpringAnimation,
    pose: Option<SurfacePose>,
    spec: SurfaceSpec,
    last_frame: Option<CachedTransitionSource>,
    seen: bool,
}

impl ToastView {
    fn exit(
        &self,
        p: f32,
        owner: Option<&str>,
        direction: f32,
        start: f32,
    ) -> Option<(SurfaceSpec, Scene)> {
        let source = self.last_frame.as_ref()?;
        let mut spec = self.spec.clone();
        spec.keyboard_mode = KeyboardMode::None;
        spec.input_rect = Some((0, 0, 0, 0));
        let dir = if owner.is_none_or(|name| name == spec.id) {
            direction
        } else {
            0.0
        };
        let tr = anchor_toast_transform(&spec, p, 0.0, 0.0, dir, start, true);
        let scene = build_transition_scene(source, spec.width, spec.height, tr);
        Some((spec, scene))
    }

    fn prepare_exit(&mut self, gpu_transitions: bool, scale: f32) {
        if let Some(CachedTransitionSource::Scene(scene)) =
            self.last_frame.as_ref().filter(|_| !gpu_transitions)
        {
            if let Ok(frame) = SoftwareRenderer::new(scale).render_frame(scene) {
                self.last_frame = Some(CachedTransitionSource::Pixmap(frame, scene.clone()));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WallpaperPick {
    kind: WallpaperTransition,
    seed: u64,
    start: Instant,
}

impl WallpaperPick {
    fn sample(pool: &[WallpaperTransition]) -> Self {
        use std::hash::{BuildHasher, RandomState};
        let seed = RandomState::new().hash_one(pool.len());
        Self {
            kind: pool[seed as usize % pool.len()],
            seed,
            start: Instant::now(),
        }
    }

    fn thresholds(self, width: u32, height: u32) -> Option<kaze_render::core::Texture> {
        use WallpaperTransition::*;
        if matches!(self.kind, Fade | Zoom) {
            return None;
        }
        let random = |bits: u32| ((self.seed >> bits) & 0xfff) as f32 / 4095.0;
        let angle = random(12) * std::f32::consts::TAU;
        let (sin, cos) = angle.sin_cos();
        let cx = 0.2 + 0.6 * random(24);
        let cy = 0.2 + 0.6 * random(36);
        let aspect = width as f32 / height.max(1) as f32;
        let max_radius = (cx.max(1.0 - cx) * aspect).hypot(cy.max(1.0 - cy));
        let cell = match self.kind {
            Diamond => 0.0345 * (1.0 + random(48)),
            Pixel => 0.02 + 0.03 * random(48),
            _ => 0.02 + 0.04 * random(48),
        };
        let stripes = (4.0 + 20.0 * random(48)).round();
        let w = width.clamp(1, 512);
        let h = height.clamp(1, 512);
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for j in 0..h {
            for i in 0..w {
                let x = (i as f32 + 0.5) / w as f32;
                let y = (j as f32 + 0.5) / h as f32;
                let dx = (x - cx) * aspect;
                let dy = y - cy;
                let radius = dx.hypot(dy) / max_radius;
                let along = dx * cos + dy * sin;
                let rank = match self.kind {
                    Wipe => [x, 1.0 - x, y, 1.0 - y][(self.seed >> 62) as usize],
                    Disc => radius,
                    Stripes => (along * stripes).rem_euclid(1.0),
                    Honeycomb => {
                        let row = (dy / (cell * 0.866)).round();
                        let offset = row.rem_euclid(2.0) * 0.5;
                        let q = (dx / cell - offset).round() + offset;
                        let a = (dx / cell - q).abs();
                        let b = (dy / cell - row * 0.866).abs();
                        0.7 * radius + 0.5 * a.max(0.5 * a + 0.866 * b)
                    }
                    Vortex => {
                        (dy.atan2(dx) / std::f32::consts::TAU + 1.8 * radius).rem_euclid(1.0) * 0.35
                            + 0.65 * radius
                    }
                    Pixel => {
                        let noise =
                            ((dx / cell).floor() * 12.9898 + (dy / cell).floor() * 78.233).sin();
                        0.5 * (noise * 43758.547).rem_euclid(1.0)
                            + 0.5
                                * ((dx / cell).floor().hypot((dy / cell).floor()) * cell
                                    / max_radius)
                    }
                    Diamond => {
                        0.5 * radius
                            + 0.5 * ((dx / cell).rem_euclid(1.0) - 0.5).abs()
                            + 0.5 * ((dy / cell).rem_euclid(1.0) - 0.5).abs()
                    }
                    Golden => {
                        0.6 * radius
                            + 0.4
                                * ((dy.atan2(dx) + angle) * 2.0 + 8.0 * (radius + 0.01).ln())
                                    .cos()
                                    .abs()
                    }
                    Melt => {
                        0.75 * y
                            + 0.125
                            + 0.08 * (x * 38.0 + angle).sin()
                            + 0.045 * (x * 95.0).cos()
                    }
                    Crt => (2.0 * y - 1.0).abs() * 0.8 + (2.0 * x - 1.0).abs() * 0.2,
                    Fade | Zoom => unreachable!(),
                };
                let value = (rank.clamp(0.0, 1.0) * 255.0).round() as u8;
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
        }
        kaze_render::core::Texture::new(w, h, pixels)
    }
}

struct WallpaperAnimation {
    last_shm: Option<Arc<kaze_render::scene::ShmHandoff>>,
    pick: WallpaperPick,
    duration_ms: f32,
    softness: f32,
    thresholds: Option<kaze_render::core::Texture>,
    previous: Option<CachedTransitionSource>,
    previous_path: Option<String>,
    next: CachedTransitionSource,
}

impl CachedTransitionSource {
    fn size(&self) -> (u32, u32) {
        let (Self::Pixmap(_, scene) | Self::Scene(scene)) = self;
        (scene.width, scene.height)
    }
}

impl WallpaperAnimation {
    fn matches_size(&self, size: (u32, u32)) -> bool {
        self.next.size() == size
            && self
                .previous
                .as_ref()
                .is_none_or(|prev| prev.size() == size)
    }

    fn handoff(self, width: u32, height: u32) -> Option<CachedTransitionSource> {
        let CachedTransitionSource::Pixmap(_, source) = self.next else {
            return None;
        };
        if (width, height) != (source.width, source.height) {
            return None;
        }
        match self.last_shm?.take_rgba() {
            Some(frame) => Some(CachedTransitionSource::Pixmap(frame, source)),
            None => self.previous,
        }
    }

    fn progress(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.pick.start).as_secs_f32() * 1000.0 / self.duration_ms)
            .clamp(0.0, 1.0)
    }
}

struct DockTrack {
    output: Option<String>,
    strength: SpringAnimation,
    pointer: SpringAnimation,
}

pub struct ShellMotion {
    live: bool,
    enabled: bool,
    gpu_transitions: bool,
    speed: f32,
    scale: f32,
    last_tick: Instant,
    frame_origin: Option<Instant>,

    panel_id: Option<PanelId>,
    polkit_spinner_started: Option<Instant>,
    panel_phase: PanelPhase,
    panel_presence: SpringAnimation,
    panel_anchor_xy: (Option<f32>, Option<f32>),
    panel_bar_edge: String,
    panel_corner_radius: f32,
    panel_outline_color: ColorF,
    panel_accent_color: ColorF,
    panel_center_xy: Option<(f32, f32)>,
    panel_next_center_xy: Option<(f32, f32)>,
    panel_enter_offset: (f32, f32),
    panel_hover_id: Option<String>,
    panel_hover_x: SpringAnimation,
    panel_hover_y: SpringAnimation,
    panel_hover_w: SpringAnimation,
    panel_hover_h: SpringAnimation,
    panel_hover_alpha: SpringAnimation,
    panel_press: SpringAnimation,
    panel_cached: Option<(PanelId, u32, u32, CachedTransitionSource)>,
    panel_pose: Option<SurfacePose>,
    panel_cached_spec: Option<(PanelId, SurfaceSpec)>,
    closing_panel: Option<ClosingPanelSnapshot>,
    closing_panel_id: Option<PanelId>,
    closing_anchor_xy: (Option<f32>, Option<f32>),
    closing_bar_edge: String,
    handoff_closing: Option<HandoffClosingPanel>,

    ws_prev: Option<i32>,
    ws_active: i32,
    ws_spring: SpringAnimation,

    hover_active: bool,
    hover_x: SpringAnimation,
    hover_y: SpringAnimation,
    hover_w: SpringAnimation,
    hover_h: SpringAnimation,
    hover_alpha: SpringAnimation,
    bar_press: SpringAnimation,
    bar_accordion: SpringAnimation,
    bar_groups: HashMap<String, Vec<(usize, SpringAnimation)>>,

    dock_tracks: Vec<DockTrack>,

    tooltip_presence: SpringAnimation,
    tooltip_active: bool,
    tooltip_meta: Option<TooltipSnapshot>,
    tooltip_ax: SpringAnimation,
    tooltip_ay: SpringAnimation,
    tooltip_aw: SpringAnimation,
    tooltip_ah: SpringAnimation,

    tray_presence: SpringAnimation,
    tray_active_key: Option<String>,
    tray_edge: String,
    tray_exiting: bool,
    tray_last_spec: Option<SurfaceSpec>,
    tray_last_frame: Option<CachedTransitionSource>,
    tray_submenu_springs: Vec<SpringAnimation>,
    tray_hovers: Vec<TrayHoverTrack>,
    tray_scrolls: Vec<TrayScrollTrack>,

    osd_presence: SpringAnimation,
    osd_level: SpringAnimation,
    osd_active_last: bool,
    osd_opacity_anchor: Option<(f32, f32)>,
    osd_last_spec: Option<SurfaceSpec>,
    osd_last_frame: Option<CachedTransitionSource>,

    toasts: HashMap<u32, ToastTrack>,

    launcher_sel: SpringAnimation,
    launcher_sel_init: bool,
    launcher_scroll: SpringAnimation,
    launcher_ctx_presence: SpringAnimation,
    launcher_ctx_active: bool,
    clipboard_scroll: SpringAnimation,
    settings_scroll: SpringAnimation,
    settings_sidebar_scroll: SpringAnimation,
    wallpaper_scroll: SpringAnimation,
    wp_menu_presence: SpringAnimation,
    wp_menu_active: bool,
    cc_scroll: SpringAnimation,
    cc_sidebar_scroll: SpringAnimation,
    vm_hub_scroll: SpringAnimation,
    theme_hub_scroll: SpringAnimation,
    keybinds_scroll: SpringAnimation,
    calendar_scroll: SpringAnimation,

    settings_tab_last: Option<usize>,
    settings_subtab_last: usize,
    settings_subview_last: u8,
    settings_tab_y: SpringAnimation,
    settings_tab_y_init: bool,
    settings_view_progress: SpringAnimation,
    settings_view_dir: (f32, f32),
    settings_menu_presence: SpringAnimation,
    settings_menu_active: bool,

    vm_hub_tab_last: Option<u8>,
    vm_hub_view: SpringAnimation,
    vm_hub_dir: f32,

    theme_hub_tab_last: Option<u8>,
    theme_hub_view: SpringAnimation,
    theme_hub_dir: f32,

    cal_ym_last: Option<(i32, u8)>,
    cal_month_view: SpringAnimation,
    cal_month_dir: f32,

    switcher_sel: SpringAnimation,
    switcher_sel_init: bool,
    switcher_strip_len: Option<usize>,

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
    cc_popup_presence: SpringAnimation,
    cc_popup_active: bool,

    wp_pick: Option<WallpaperPick>,
    wp_paths: HashMap<String, String>,
    wp_tracks: HashMap<String, WallpaperAnimation>,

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
        let glide_k = 640.0_f32;
        let glide_c = 1.72 * glide_k.sqrt();
        let spatial_k = 520.0_f32;
        let spatial_c = 1.66 * spatial_k.sqrt();
        let hover_alpha_k = 620.0_f32;
        let hover_alpha_c = 2.0 * hover_alpha_k.sqrt();
        let press_k = 860.0_f32;
        let press_c = 1.56 * press_k.sqrt();
        let popup_k = 540.0_f32;
        let popup_c = 1.92 * popup_k.sqrt();
        let view_k = 540.0_f32;
        let view_c = 1.88 * view_k.sqrt();
        let osd_k = 560.0_f32;
        let osd_c = 1.90 * osd_k.sqrt();
        let crit_k = 720.0_f32;
        let crit_c = 2.0 * crit_k.sqrt();
        Self {
            live: false,
            enabled: true,
            gpu_transitions: false,
            speed: 1.0,
            scale: 1.0,
            last_tick: now,
            frame_origin: None,
            panel_id: None,
            polkit_spinner_started: None,
            panel_phase: PanelPhase::Idle,
            panel_presence: SpringAnimation::new(1.0, 280.0, 1.94 * 280.0_f32.sqrt()),
            panel_anchor_xy: (None, None),
            panel_bar_edge: "top".to_owned(),
            panel_corner_radius: 16.0,
            panel_outline_color: ColorF::rgba(0.6, 0.6, 0.65, 0.45),
            panel_accent_color: ColorF::rgba(0.5, 0.65, 0.95, 0.85),
            panel_center_xy: None,
            panel_next_center_xy: None,
            panel_enter_offset: (0.0, 0.0),
            panel_hover_id: None,
            panel_hover_x: px_spring(0.0, glide_k, glide_c),
            panel_hover_y: px_spring(0.0, glide_k, glide_c),
            panel_hover_w: px_spring(0.0, glide_k, glide_c),
            panel_hover_h: px_spring(0.0, glide_k, glide_c),
            panel_hover_alpha: SpringAnimation::new(0.0, hover_alpha_k, hover_alpha_c),
            panel_press: SpringAnimation::new(0.0, press_k, press_c),
            panel_cached: None,
            panel_pose: None,
            panel_cached_spec: None,
            closing_panel: None,
            closing_panel_id: None,
            closing_anchor_xy: (None, None),
            closing_bar_edge: "top".to_owned(),
            handoff_closing: None,
            ws_prev: None,
            ws_active: 1,
            ws_spring: SpringAnimation::new(1.0, crit_k, crit_c),
            hover_active: false,
            hover_x: px_spring(0.0, glide_k, glide_c),
            hover_y: px_spring(0.0, glide_k, glide_c),
            hover_w: px_spring(0.0, glide_k, glide_c),
            hover_h: px_spring(0.0, glide_k, glide_c),
            hover_alpha: SpringAnimation::new(0.0, hover_alpha_k, hover_alpha_c),
            bar_press: SpringAnimation::new(0.0, press_k, press_c),
            bar_accordion: SpringAnimation::new(0.0, crit_k, crit_c),
            bar_groups: HashMap::new(),
            dock_tracks: Vec::new(),
            tooltip_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            tooltip_active: false,
            tooltip_meta: None,
            tooltip_ax: px_spring(0.0, glide_k, glide_c),
            tooltip_ay: px_spring(0.0, glide_k, glide_c),
            tooltip_aw: px_spring(0.0, glide_k, glide_c),
            tooltip_ah: px_spring(0.0, glide_k, glide_c),
            tray_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            tray_active_key: None,
            tray_edge: "top".to_owned(),
            tray_exiting: false,
            tray_last_spec: None,
            tray_last_frame: None,
            tray_submenu_springs: Vec::new(),
            tray_hovers: Vec::new(),
            tray_scrolls: Vec::new(),
            osd_presence: SpringAnimation::new(0.0, osd_k, osd_c),
            osd_level: SpringAnimation::new(0.0, glide_k, glide_c),
            osd_active_last: false,
            osd_opacity_anchor: None,
            osd_last_spec: None,
            osd_last_frame: None,
            toasts: HashMap::new(),
            launcher_sel: SpringAnimation::new(0.0, glide_k, glide_c),
            launcher_sel_init: false,
            launcher_scroll: px_spring(0.0, crit_k, crit_c),
            launcher_ctx_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            launcher_ctx_active: false,
            clipboard_scroll: px_spring(0.0, crit_k, crit_c),
            settings_scroll: px_spring(0.0, crit_k, crit_c),
            settings_sidebar_scroll: px_spring(0.0, crit_k, crit_c),
            wallpaper_scroll: px_spring(0.0, crit_k, crit_c),
            wp_menu_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            wp_menu_active: false,
            cc_scroll: px_spring(0.0, crit_k, crit_c),
            cc_sidebar_scroll: px_spring(0.0, crit_k, crit_c),
            vm_hub_scroll: px_spring(0.0, crit_k, crit_c),
            theme_hub_scroll: px_spring(0.0, crit_k, crit_c),
            keybinds_scroll: px_spring(0.0, crit_k, crit_c),
            calendar_scroll: px_spring(0.0, crit_k, crit_c),
            settings_tab_last: None,
            settings_subtab_last: 0,
            settings_subview_last: 0,
            settings_tab_y: SpringAnimation::new(0.0, spatial_k, spatial_c),
            settings_tab_y_init: false,
            settings_view_progress: SpringAnimation::new(1.0, view_k, view_c),
            settings_view_dir: (0.0, 0.0),
            settings_menu_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            settings_menu_active: false,
            vm_hub_tab_last: None,
            vm_hub_view: SpringAnimation::new(1.0, view_k, view_c),
            vm_hub_dir: 0.0,
            theme_hub_tab_last: None,
            theme_hub_view: SpringAnimation::new(1.0, view_k, view_c),
            theme_hub_dir: 0.0,
            cal_ym_last: None,
            cal_month_view: SpringAnimation::new(1.0, view_k, view_c),
            cal_month_dir: 0.0,
            switcher_sel: SpringAnimation::new(0.0, glide_k, glide_c),
            switcher_sel_init: false,
            switcher_strip_len: None,
            cc_tab: None,
            cc_tab_index: SpringAnimation::new(0.0, spatial_k, spatial_c),
            cc_tab_init: false,
            cc_tab_started: now,
            cc_tab_dir: 1.0,
            cc_tab_animating: false,
            cc_vol: SpringAnimation::new(0.5, glide_k, glide_c),
            cc_mic: SpringAnimation::new(0.5, glide_k, glide_c),
            cc_bright: SpringAnimation::new(0.7, glide_k, glide_c),
            cc_sliders_init: false,
            cc_popup_presence: SpringAnimation::new(0.0, popup_k, popup_c),
            cc_popup_active: false,
            wp_pick: None,
            wp_paths: HashMap::new(),
            wp_tracks: HashMap::new(),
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
        self.frame_origin = None;
        self.scale = scale.clamp(1.0, 4.0);
        self.last_tick = Instant::now();
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_scale(&mut self, scale: f32) {
        let clamped = scale.clamp(1.0, 4.0);
        if (self.scale - clamped).abs() > 0.01 {
            self.scale = clamped;
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.invalidate_tray_cache();
            self.wp_tracks.clear();
        }
    }

    pub fn set_gpu_transitions(&mut self, enabled: bool) {
        if self.gpu_transitions != enabled {
            self.gpu_transitions = enabled;
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.closing_panel = None;
            self.handoff_closing = None;
            self.invalidate_tray_cache();
            self.osd_last_frame = None;
            for track in self.toasts.values_mut() {
                for view in &mut track.views {
                    view.last_frame = None;
                }
            }
            self.wp_tracks.clear();
        }
    }

    pub(crate) fn invalidate_tray_cache(&mut self) {
        self.tray_last_frame = None;
        self.tray_last_spec = None;
        if self.tray_exiting {
            self.tray_exiting = false;
            self.tray_presence.snap(0.0);
        }
    }

    fn capture_source(&self, scene: &Scene) -> Option<CachedTransitionSource> {
        if self.gpu_transitions {
            Some(CachedTransitionSource::Scene(strip_transition(scene)))
        } else {
            SoftwareRenderer::new(self.scale)
                .render_frame(scene)
                .ok()
                .map(|frame| CachedTransitionSource::Pixmap(frame, strip_transition(scene)))
        }
    }

    pub fn is_active_mode(&self) -> bool {
        self.live && self.enabled
    }

    pub fn set_panel_anchor_xy(&mut self, anchor_x: Option<f32>, anchor_y: Option<f32>) {
        self.panel_anchor_xy = (anchor_x, anchor_y);
    }

    pub fn set_panel_target_center(&mut self, center: Option<(f32, f32)>) {
        self.panel_next_center_xy = center;
    }

    pub fn set_panel_bar_theme(
        &mut self,
        bar_edge: &str,
        corner_radius: f32,
        outline: ColorF,
        accent: ColorF,
    ) {
        self.panel_bar_edge = bar_edge.to_owned();
        if corner_radius.is_finite() {
            self.panel_corner_radius = corner_radius.clamp(2.0, 32.0);
        }
        self.panel_outline_color = outline;
        self.panel_accent_color = accent;
    }

    pub fn sync_config(&mut self, enabled: bool, speed: f32, reduced_motion: bool) {
        self.enabled = enabled && !reduced_motion;
        self.speed = if speed.is_finite() {
            {
                let range = kaze_config::schema::ranges::ANIMATION_SPEED;
                speed.clamp(
                    range.min.unwrap_or_default() as f32,
                    range.max.unwrap_or_default() as f32,
                )
            }
        } else {
            1.0
        };
        let scale_k = self.speed;
        let spatial_k = 520.0 * scale_k;
        let spatial_c = 1.66 * spatial_k.sqrt();
        let glide_k = 640.0 * scale_k;
        let glide_c = 1.72 * glide_k.sqrt();
        let hover_alpha_k = 620.0 * scale_k;
        let hover_alpha_c = 2.0 * hover_alpha_k.sqrt();
        let press_k = 860.0 * scale_k;
        let press_c = 1.56 * press_k.sqrt();
        let crit_k = 720.0 * scale_k;
        let crit_c = 2.0 * crit_k.sqrt();
        let (panel_k, panel_c) = if self.panel_phase == PanelPhase::Closing {
            let k = 495.0 * scale_k;
            (k, 2.0 * k.sqrt())
        } else {
            let k = 280.0 * scale_k;
            (k, 1.94 * k.sqrt())
        };
        let popup_k = 540.0 * scale_k;
        let popup_c = 1.92 * popup_k.sqrt();
        let view_k = 540.0 * scale_k;
        let view_c = 1.88 * view_k.sqrt();
        let osd_k = 560.0 * scale_k;
        let osd_c = 1.90 * osd_k.sqrt();

        self.panel_presence.set_params(panel_k, panel_c);
        self.panel_hover_x.set_params(glide_k, glide_c);
        self.panel_hover_y.set_params(glide_k, glide_c);
        self.panel_hover_w.set_params(glide_k, glide_c);
        self.panel_hover_h.set_params(glide_k, glide_c);
        self.panel_hover_alpha
            .set_params(hover_alpha_k, hover_alpha_c);
        self.panel_press.set_params(press_k, press_c);
        if let Some(ref mut handoff) = self.handoff_closing {
            let hk = 495.0 * scale_k;
            handoff.spring.set_params(hk, 2.0 * hk.sqrt());
        }
        self.ws_spring.set_params(crit_k, crit_c);
        self.cc_tab_index.set_params(spatial_k, spatial_c);
        self.settings_tab_y.set_params(spatial_k, spatial_c);
        self.hover_x.set_params(glide_k, glide_c);
        self.hover_y.set_params(glide_k, glide_c);
        self.hover_w.set_params(glide_k, glide_c);
        self.hover_h.set_params(glide_k, glide_c);
        self.bar_press.set_params(press_k, press_c);
        self.bar_accordion.set_params(crit_k, crit_c);
        for (_, spring) in self.bar_groups.values_mut().flatten() {
            spring.set_params(crit_k, crit_c);
        }
        self.osd_level.set_params(glide_k, glide_c);
        self.launcher_sel.set_params(glide_k, glide_c);
        self.switcher_sel.set_params(glide_k, glide_c);
        self.cc_vol.set_params(glide_k, glide_c);
        self.cc_mic.set_params(glide_k, glide_c);
        self.cc_bright.set_params(glide_k, glide_c);
        self.hover_alpha.set_params(hover_alpha_k, hover_alpha_c);
        for dock in &mut self.dock_tracks {
            dock.pointer.set_params(glide_k, glide_c);
            dock.strength.set_params(hover_alpha_k, hover_alpha_c);
        }
        self.tooltip_presence.set_params(popup_k, popup_c);
        self.tooltip_ax.set_params(glide_k, glide_c);
        self.tooltip_ay.set_params(glide_k, glide_c);
        self.tooltip_aw.set_params(glide_k, glide_c);
        self.tooltip_ah.set_params(glide_k, glide_c);
        self.tray_presence.set_params(popup_k, popup_c);
        for sub in &mut self.tray_submenu_springs {
            sub.set_params(popup_k, popup_c);
        }
        for track in &mut self.tray_hovers {
            track.y.set_params(glide_k, glide_c);
            track.h.set_params(glide_k, glide_c);
            track.alpha.set_params(hover_alpha_k, hover_alpha_c);
        }
        for track in &mut self.tray_scrolls {
            track.spring.set_params(crit_k, crit_c);
        }
        self.launcher_ctx_presence.set_params(popup_k, popup_c);
        self.wp_menu_presence.set_params(popup_k, popup_c);
        self.cc_popup_presence.set_params(popup_k, popup_c);
        self.settings_menu_presence.set_params(popup_k, popup_c);
        self.osd_presence.set_params(osd_k, osd_c);
        for track in self.toasts.values_mut() {
            track.slide.set_params(osd_k, osd_c);
            for view in &mut track.views {
                view.top.set_params(glide_k, glide_c);
            }
            track.swipe_x.set_params(glide_k, glide_c);
        }
        self.launcher_scroll.set_params(crit_k, crit_c);
        self.clipboard_scroll.set_params(crit_k, crit_c);
        self.settings_scroll.set_params(crit_k, crit_c);
        self.settings_sidebar_scroll.set_params(crit_k, crit_c);
        self.wallpaper_scroll.set_params(crit_k, crit_c);
        self.cc_scroll.set_params(crit_k, crit_c);
        self.cc_sidebar_scroll.set_params(crit_k, crit_c);
        self.vm_hub_scroll.set_params(crit_k, crit_c);
        self.theme_hub_scroll.set_params(crit_k, crit_c);
        self.keybinds_scroll.set_params(crit_k, crit_c);
        self.calendar_scroll.set_params(crit_k, crit_c);
        self.settings_view_progress.set_params(view_k, view_c);
        self.vm_hub_view.set_params(view_k, view_c);
        self.theme_hub_view.set_params(view_k, view_c);
        self.cal_month_view.set_params(view_k, view_c);
        if !self.enabled {
            self.snap_all();
        }
    }

    pub fn snap_all(&mut self) {
        self.frame_origin = None;
        self.polkit_spinner_started = None;
        self.panel_phase = if self.panel_id.is_some() {
            PanelPhase::Open
        } else {
            PanelPhase::Idle
        };
        self.panel_presence
            .snap(if self.panel_id.is_some() { 1.0 } else { 0.0 });
        self.panel_enter_offset = (0.0, 0.0);
        if self.panel_id.is_none() {
            self.panel_center_xy = None;
        }
        self.panel_hover_id = None;
        self.panel_hover_x.snap(self.panel_hover_x.target());
        self.panel_hover_y.snap(self.panel_hover_y.target());
        self.panel_hover_w.snap(self.panel_hover_w.target());
        self.panel_hover_h.snap(self.panel_hover_h.target());
        self.panel_hover_alpha.snap(0.0);
        self.panel_press.snap(0.0);
        self.panel_pose = None;
        self.panel_cached = None;
        self.panel_cached_spec = None;
        self.closing_panel = None;
        self.closing_panel_id = None;
        self.handoff_closing = None;
        self.ws_prev = None;
        self.ws_spring.snap(1.0);
        self.hover_alpha
            .snap(if self.hover_active { 1.0 } else { 0.0 });
        self.bar_press.snap(0.0);
        self.bar_accordion.snap(self.bar_accordion.target());
        self.bar_groups.clear();
        self.dock_tracks.retain_mut(|dock| {
            dock.strength.snap(dock.strength.target());
            dock.pointer.snap(dock.pointer.target());
            dock.strength.target() > 0.0
        });
        self.tooltip_presence
            .snap(if self.tooltip_active { 1.0 } else { 0.0 });
        if let Some(ref meta) = self.tooltip_meta {
            self.tooltip_ax.snap(meta.anchor_rect.x);
            self.tooltip_ay.snap(meta.anchor_rect.y);
            self.tooltip_aw.snap(meta.anchor_rect.width);
            self.tooltip_ah.snap(meta.anchor_rect.height);
        }
        if !self.tooltip_active {
            self.tooltip_meta = None;
        }
        self.tray_exiting = false;
        self.tray_presence.snap(if self.tray_active_key.is_some() {
            1.0
        } else {
            0.0
        });
        self.tray_last_spec = None;
        self.tray_last_frame = None;
        if self.tray_active_key.is_none() {
            self.tray_hovers.clear();
            self.tray_scrolls.clear();
        } else {
            for track in &mut self.tray_hovers {
                track.y.snap(track.y.target());
                track.h.snap(track.h.target());
                track.alpha.snap(if track.active { 1.0 } else { 0.0 });
            }
            for track in &mut self.tray_scrolls {
                track.pose = None;
                track.spring.snap(track.spring.target());
            }
        }
        for sub in &mut self.tray_submenu_springs {
            sub.snap(1.0);
        }
        self.osd_presence
            .snap(if self.osd_active_last { 1.0 } else { 0.0 });
        self.osd_opacity_anchor = None;
        self.osd_level.snap(self.osd_level.target());
        self.osd_last_frame = None;
        self.osd_last_spec = None;
        self.toasts.retain(|_, track| !track.exiting);
        for track in self.toasts.values_mut() {
            track.slide.snap(1.0);
            for view in &mut track.views {
                view.top.snap(view.top.target());
                view.last_frame = None;
            }
            track.swipe_x.snap(0.0);
            track.dragging = false;
            track.exit_dir_x = 0.0;
            track.exit_start_x = 0.0;
            track.swipe_surface = None;
        }
        self.launcher_sel.snap(self.launcher_sel.target());
        self.launcher_scroll.snap(self.launcher_scroll.target());
        self.launcher_ctx_presence
            .snap(if self.launcher_ctx_active { 1.0 } else { 0.0 });
        self.clipboard_scroll.snap(self.clipboard_scroll.target());
        self.settings_scroll.snap(self.settings_scroll.target());
        self.settings_sidebar_scroll
            .snap(self.settings_sidebar_scroll.target());
        self.settings_tab_y.snap(self.settings_tab_y.target());
        self.settings_view_progress.snap(1.0);
        self.settings_view_dir = (0.0, 0.0);
        self.settings_menu_presence
            .snap(if self.settings_menu_active { 1.0 } else { 0.0 });
        self.wallpaper_scroll.snap(self.wallpaper_scroll.target());
        self.wp_menu_presence
            .snap(if self.wp_menu_active { 1.0 } else { 0.0 });
        self.cc_scroll.snap(self.cc_scroll.target());
        self.cc_sidebar_scroll.snap(self.cc_sidebar_scroll.target());
        self.vm_hub_scroll.snap(self.vm_hub_scroll.target());
        self.vm_hub_view.snap(1.0);
        self.theme_hub_scroll.snap(self.theme_hub_scroll.target());
        self.theme_hub_view.snap(1.0);
        self.keybinds_scroll.snap(self.keybinds_scroll.target());
        self.calendar_scroll.snap(self.calendar_scroll.target());
        self.cal_month_view.snap(1.0);
        self.switcher_sel.snap(self.switcher_sel.target());
        self.cc_tab_index.snap(self.cc_tab_index.target());
        self.cc_tab_animating = false;
        self.cc_vol.snap(self.cc_vol.target());
        self.cc_mic.snap(self.cc_mic.target());
        self.cc_bright.snap(self.cc_bright.target());
        self.cc_popup_presence
            .snap(if self.cc_popup_active { 1.0 } else { 0.0 });
        self.lock_animating = false;
        if self.idle_grace.is_some() {
            self.idle_grace_progress = 1.0;
        }
    }

    pub fn invalidate_panel_cache(&mut self) {
        self.panel_cached = None;
        self.panel_cached_spec = None;
    }

    pub fn retrigger_panel_open_from_anchor(
        &mut self,
        prev_anchor: (Option<f32>, Option<f32>),
        next_anchor: Option<(f32, f32)>,
    ) {
        self.invalidate_panel_cache();
        if !self.is_active_mode() {
            return;
        }
        let Some((nx, ny)) = next_anchor else {
            return;
        };
        if prev_anchor.0.is_none() && prev_anchor.1.is_none() {
            return;
        }
        let dx = nx - prev_anchor.0.unwrap_or(nx);
        let dy = ny - prev_anchor.1.unwrap_or(ny);
        if dx.abs() + dy.abs() <= 24.0 {
            return;
        }
        let scale_k = self.speed;
        let open_k = 280.0 * scale_k;
        let open_c = 1.94 * open_k.sqrt();
        self.panel_enter_offset = (
            (-dx * 0.14).clamp(-56.0, 56.0),
            (-dy * 0.14).clamp(-36.0, 36.0),
        );
        self.panel_phase = PanelPhase::Opening;
        self.panel_presence.set_params(open_k, open_c);
        self.panel_presence.snap(0.12);
        self.panel_presence.set_target(1.0);
        self.last_tick = Instant::now();
    }

    pub fn opening_panel_surface(&self, panel_id: &PanelId) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode()
            || self.panel_phase != PanelPhase::Opening
            || self.panel_presence.value() >= 0.998
        {
            return None;
        }
        let (cached_id, w, h, source) = self.panel_cached.as_ref()?;
        let (spec_id, spec) = self.panel_cached_spec.as_ref()?;
        if cached_id != panel_id || spec_id != panel_id || spec.width != *w || spec.height != *h {
            return None;
        }
        let transition = panel_surface_transform(
            spec,
            self.panel_anchor_xy,
            self.panel_presence.value(),
            false,
            self.panel_enter_offset,
            &self.panel_bar_edge,
            self.panel_corner_radius,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        let scene = build_transition_scene(source, spec.width, spec.height, transition);
        Some((spec.clone(), scene))
    }

    pub fn is_panel_opening(&self) -> bool {
        self.is_active_mode()
            && self.panel_phase == PanelPhase::Opening
            && !self.panel_presence.is_idle()
    }

    pub fn cached_panel_size(&self, panel_id: &PanelId) -> Option<(u32, u32)> {
        self.panel_cached
            .as_ref()
            .and_then(|(id, w, h, _)| (id == panel_id).then_some((*w, *h)))
    }

    pub(crate) fn sync_polkit_spinner(&mut self, visible: bool) -> u64 {
        if !visible || !self.is_active_mode() {
            self.polkit_spinner_started = None;
            return 0;
        }
        let started = *self.polkit_spinner_started.get_or_insert_with(Instant::now);
        self.frame_origin
            .unwrap_or(started)
            .saturating_duration_since(started)
            .as_millis() as u64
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
                let was_visible = self.hover_alpha.value() > 0.02;
                let dist = (target.x - self.hover_x.value()).abs()
                    + (target.y - self.hover_y.value()).abs();
                if !was_visible || dist > 1200.0 {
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

    pub fn notify_bar_press(&mut self, pressed: bool) {
        if !self.is_active_mode() {
            self.bar_press.snap(0.0);
            return;
        }
        let target = if pressed { 1.0 } else { 0.0 };
        if (self.bar_press.target() - target).abs() > 0.01 {
            self.bar_press.set_target(target);
            self.last_tick = Instant::now();
        }
    }

    pub fn notify_bar_accordion(&mut self, expanded: bool) {
        let target = if expanded { 1.0 } else { 0.0 };
        if !self.is_active_mode() {
            self.bar_accordion.snap(target);
            return;
        }
        if (self.bar_accordion.target() - target).abs() > 0.01 {
            self.bar_accordion.set_target(target);
            self.last_tick = Instant::now();
        }
    }

    pub(crate) fn sync_bar_groups(
        &mut self,
        key: &str,
        selected: Option<usize>,
        instant: Option<usize>,
    ) -> &[(usize, SpringAnimation)] {
        if !self.is_active_mode() {
            return &[];
        }
        if selected.is_some() && !self.bar_groups.contains_key(key) {
            self.bar_groups.insert(key.to_owned(), Vec::new());
        }
        let Some(tracks) = self.bar_groups.get_mut(key) else {
            return &[];
        };
        if let Some(id) = selected.filter(|id| !tracks.iter().any(|(i, _)| i == id)) {
            let mut spring = self.bar_accordion;
            spring.snap(if Some(id) == instant { 1.0 } else { 0.0 });
            tracks.push((id, spring));
        }
        for (id, spring) in tracks.iter_mut() {
            let target = if Some(*id) == selected { 1.0 } else { 0.0 };
            if spring.target() != target {
                spring.set_target(target);
                self.last_tick = Instant::now();
            }
        }
        tracks.retain(|(_, s)| s.target() > 0.0 || !s.is_idle());
        if tracks.is_empty() {
            self.bar_groups.remove(key);
        }
        self.bar_groups.get(key).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn retain_bar_groups(&mut self, keep: impl Fn(&str) -> bool) {
        self.bar_groups.retain(|key, _| keep(key));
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
        let stretch_x = (self.hover_x.velocity() * 0.012).clamp(-12.0, 12.0);
        let stretch_y = (self.hover_y.velocity() * 0.012).clamp(-12.0, 12.0);
        let bloom = 0.86 + 0.14 * hover_alpha;
        let press_mod = 1.0 - 0.10 * self.bar_press.value().clamp(-0.35, 1.0);
        let hover_scale = (bloom * press_mod).clamp(0.75, 1.06);
        BarMotion {
            prev_workspace: self.ws_prev,
            workspace_progress: self.ws_spring.value(),
            hover_alpha,
            hover_pill,
            hover_stretch_x: stretch_x,
            hover_stretch_y: stretch_y,
            hover_scale,
            accordion_progress: Some(self.bar_accordion.value().clamp(0.0, 1.0)),
            shadow: None,
            bar_outer: None,
            shadow_exclusion: None,
        }
    }

    pub fn notify_dock_hover(&mut self, pointer_main: Option<f32>) {
        self.notify_dock_hover_for_output(None, pointer_main);
    }

    pub(crate) fn notify_dock_hover_for_output(
        &mut self,
        output: Option<&str>,
        pointer_main: Option<f32>,
    ) {
        let valid_ptr = pointer_main.filter(|p| p.is_finite());
        let live = self.is_active_mode();
        let index = match self
            .dock_tracks
            .iter()
            .position(|t| t.output.as_deref() == output)
        {
            Some(index) => index,
            None if valid_ptr.is_none() => return,
            None => {
                let hover_k = 620.0 * self.speed;
                let glide_k = 640.0 * self.speed;
                self.dock_tracks.push(DockTrack {
                    output: output.map(str::to_owned),
                    strength: SpringAnimation::new(0.0, hover_k, 2.0 * hover_k.sqrt()),
                    pointer: px_spring(0.0, glide_k, 1.72 * glide_k.sqrt()),
                });
                self.dock_tracks.len() - 1
            }
        };
        let dock = &mut self.dock_tracks[index];
        if !live {
            if let Some(pm) = valid_ptr {
                dock.strength.snap(1.0);
                dock.pointer.snap(pm);
            } else {
                self.dock_tracks.swap_remove(index);
            }
            return;
        }
        if let Some(pm) = valid_ptr {
            if dock.strength.value() > 0.05 {
                dock.pointer.set_target(pm);
            } else {
                dock.pointer.snap(pm);
            }
            dock.strength.set_target(1.0);
        } else {
            dock.strength.set_target(0.0);
        }
        self.last_tick = Instant::now();
    }

    pub fn dock_motion(&self) -> (Option<f32>, f32) {
        self.dock_motion_for_output(None)
    }

    pub(crate) fn dock_motion_for_output(&self, output: Option<&str>) -> (Option<f32>, f32) {
        if !self.is_active_mode() {
            return (None, 1.0);
        }
        let Some(dock) = self
            .dock_tracks
            .iter()
            .find(|t| t.output.as_deref() == output)
        else {
            return (None, 0.0);
        };
        let strength = dock.strength.value().clamp(0.0, 1.0);
        let ptr = (strength > 0.01).then_some(dock.pointer.value());
        (ptr, strength)
    }

    pub(crate) fn retain_dock_outputs(&mut self, connected: impl Fn(Option<&str>) -> bool) {
        self.dock_tracks
            .retain(|track| connected(track.output.as_deref()));
    }

    pub fn has_dock_animations(&self) -> bool {
        self.is_active_mode()
            && self
                .dock_tracks
                .iter()
                .any(|t| !t.strength.is_idle() || !t.pointer.is_idle())
    }

    pub fn sync_tooltip(&mut self, shown: Option<(&str, Rect, &str, bool, Option<&str>)>) {
        if !self.is_active_mode() {
            self.tooltip_active = shown.is_some();
            self.tooltip_presence
                .snap(if shown.is_some() { 1.0 } else { 0.0 });
            if let Some((_, rect, _, _, _)) = shown {
                self.tooltip_ax.snap(rect.x);
                self.tooltip_ay.snap(rect.y);
                self.tooltip_aw.snap(rect.width);
                self.tooltip_ah.snap(rect.height);
            }
            self.tooltip_meta = shown.map(|(text, rect, edge, from_dock, out)| TooltipSnapshot {
                text: text.to_owned(),
                anchor_rect: rect,
                edge: edge.to_owned(),
                from_dock,
                output: out.map(str::to_owned),
            });
            return;
        }
        match shown {
            Some((text, rect, edge, from_dock, out)) => {
                let was_active = self.tooltip_active;
                let changed_text = self.tooltip_meta.as_ref().is_some_and(|m| m.text != text);
                let same_context = self.tooltip_meta.as_ref().is_some_and(|m| {
                    m.from_dock == from_dock && m.edge == edge && m.output.as_deref() == out
                });
                let dist = (rect.x - self.tooltip_ax.value()).abs()
                    + (rect.y - self.tooltip_ay.value()).abs();
                if !was_active || !same_context || dist > 700.0 {
                    self.tooltip_ax.snap(rect.x);
                    self.tooltip_ay.snap(rect.y);
                    self.tooltip_aw.snap(rect.width);
                    self.tooltip_ah.snap(rect.height);
                } else {
                    self.tooltip_ax.set_target(rect.x);
                    self.tooltip_ay.set_target(rect.y);
                    self.tooltip_aw.set_target(rect.width);
                    self.tooltip_ah.set_target(rect.height);
                }
                self.tooltip_active = true;
                self.tooltip_meta = Some(TooltipSnapshot {
                    text: text.to_owned(),
                    anchor_rect: rect,
                    edge: edge.to_owned(),
                    from_dock,
                    output: out.map(str::to_owned),
                });
                if !was_active {
                    self.tooltip_presence.set_target(1.0);
                    self.last_tick = Instant::now();
                } else if changed_text && self.tooltip_presence.value() > 0.88 {
                    self.tooltip_presence.snap(0.84);
                    self.tooltip_presence.set_target(1.0);
                    self.last_tick = Instant::now();
                } else if !self.tooltip_ax.is_idle()
                    || !self.tooltip_ay.is_idle()
                    || !self.tooltip_aw.is_idle()
                    || !self.tooltip_ah.is_idle()
                {
                    self.last_tick = Instant::now();
                }
            }
            None => {
                if self.tooltip_active {
                    self.tooltip_active = false;
                    self.tooltip_presence.set_target(0.0);
                    if self.tooltip_presence.value() <= 0.015 {
                        self.tooltip_presence.snap(0.0);
                        self.tooltip_meta = None;
                    } else {
                        self.last_tick = Instant::now();
                    }
                }
            }
        }
    }

    pub fn active_tooltip_snapshot(&self) -> Option<TooltipSnapshot> {
        let meta = self.tooltip_meta.as_ref().filter(|_| {
            self.tooltip_active || (self.is_active_mode() && self.tooltip_presence.value() > 0.015)
        })?;
        let mut out = meta.clone();
        if self.is_active_mode() {
            out.anchor_rect = Rect {
                x: self.tooltip_ax.value(),
                y: self.tooltip_ay.value(),
                width: self.tooltip_aw.value().max(1.0),
                height: self.tooltip_ah.value().max(1.0),
            };
        }
        Some(out)
    }

    pub fn apply_tooltip_transition(&self, edge: &str, spec: &SurfaceSpec, scene: &mut Scene) {
        if !self.is_active_mode() {
            return;
        }
        let p = self.tooltip_presence.value().clamp(0.0, 1.0);
        if (p - 1.0).abs() < 0.002 && self.tooltip_active && self.tooltip_presence.is_idle() {
            return;
        }
        scene.transition = Some(directional_popup_transition(
            edge,
            p,
            10.0,
            0.86,
            spec.width,
            spec.height,
            !self.tooltip_active,
            10.0,
            self.panel_outline_color,
            self.panel_accent_color,
        ));
    }

    pub fn has_tooltip_animations(&self) -> bool {
        self.is_active_mode()
            && self.tooltip_meta.is_some()
            && (!self.tooltip_presence.is_idle()
                || !self.tooltip_active
                || (self.tooltip_active
                    && (!self.tooltip_ax.is_idle()
                        || !self.tooltip_ay.is_idle()
                        || !self.tooltip_aw.is_idle()
                        || !self.tooltip_ah.is_idle())))
    }

    pub fn sync_tray_menu(&mut self, active_key: Option<&str>, edge: &str, submenu_depth: usize) {
        if self.tray_active_key.as_deref() != active_key {
            self.tray_scrolls.clear();
        }
        let scale_k = self.speed;
        let popup_k = 540.0 * scale_k;
        let popup_c = 1.92 * popup_k.sqrt();
        if !self.is_active_mode() {
            self.tray_active_key = active_key.map(str::to_owned);
            self.tray_edge = edge.to_owned();
            self.tray_exiting = false;
            self.tray_presence
                .snap(if active_key.is_some() { 1.0 } else { 0.0 });
            if active_key.is_none() {
                self.tray_last_frame = None;
                self.tray_last_spec = None;
                self.tray_submenu_springs.clear();
                self.tray_hovers.clear();
                self.tray_scrolls.clear();
            } else {
                self.tray_submenu_springs.resize_with(submenu_depth, || {
                    SpringAnimation::new(1.0, popup_k, popup_c)
                });
                for s in &mut self.tray_submenu_springs {
                    s.snap(1.0);
                }
                self.tray_hovers.truncate(submenu_depth + 1);
                self.tray_scrolls.truncate(submenu_depth + 1);
            }
            return;
        }
        match active_key {
            Some(key) => {
                edge.clone_into(&mut self.tray_edge);
                let changed = self.tray_active_key.as_deref() != Some(key);
                if self.tray_exiting || self.tray_active_key.is_none() {
                    self.tray_presence.snap(0.0);
                    self.tray_presence.set_target(1.0);
                    self.last_tick = Instant::now();
                } else if changed {
                    self.tray_presence.snap(0.2);
                    self.tray_presence.set_target(1.0);
                    self.last_tick = Instant::now();
                }
                self.tray_active_key = Some(key.to_owned());
                self.tray_exiting = false;
                if self.tray_submenu_springs.len() > submenu_depth {
                    self.tray_submenu_springs.truncate(submenu_depth);
                }
                while self.tray_submenu_springs.len() < submenu_depth {
                    let mut spring = SpringAnimation::new(0.0, popup_k, popup_c);
                    spring.set_target(1.0);
                    self.tray_submenu_springs.push(spring);
                    self.last_tick = Instant::now();
                }
                self.tray_hovers.truncate(submenu_depth + 1);
                self.tray_scrolls.truncate(submenu_depth + 1);
            }
            None => {
                self.tray_submenu_springs.clear();
                self.tray_hovers.clear();
                self.tray_scrolls.clear();
                if self.tray_active_key.take().is_some() {
                    if self.tray_last_spec.is_some() && self.tray_last_frame.is_some() {
                        self.tray_exiting = true;
                        self.tray_presence.set_target(0.0);
                        self.last_tick = Instant::now();
                    } else {
                        self.tray_exiting = false;
                        self.tray_presence.snap(0.0);
                    }
                }
            }
        }
    }

    pub fn sync_tray_hover(
        &mut self,
        depth: usize,
        row_band: Option<(f32, f32)>,
    ) -> Option<(f32, f32, f32)> {
        let live = self.is_active_mode();
        let scale_k = self.speed;
        let glide_k = 640.0 * scale_k;
        let glide_c = 1.72 * glide_k.sqrt();
        let hover_alpha_k = 620.0 * scale_k;
        let hover_alpha_c = 2.0 * hover_alpha_k.sqrt();
        while self.tray_hovers.len() <= depth {
            self.tray_hovers.push(TrayHoverTrack {
                y: px_spring(0.0, glide_k, glide_c),
                h: px_spring(0.0, glide_k, glide_c),
                alpha: SpringAnimation::new(0.0, hover_alpha_k, hover_alpha_c),
                active: false,
            });
        }
        let track = &mut self.tray_hovers[depth];
        if !live {
            match row_band {
                Some((y, h)) => {
                    track.y.snap(y);
                    track.h.snap(h);
                    track.alpha.snap(1.0);
                    track.active = true;
                    return Some((y, h, 1.0));
                }
                None => {
                    track.alpha.snap(0.0);
                    track.active = false;
                    return None;
                }
            }
        }
        match row_band {
            Some((y, h)) => {
                let was_visible = track.alpha.value() > 0.02;
                if !was_visible || (y - track.y.value()).abs() > 360.0 {
                    track.y.snap(y);
                    track.h.snap(h);
                } else {
                    track.y.set_target(y);
                    track.h.set_target(h);
                }
                track.alpha.set_target(1.0);
                track.active = true;
                self.last_tick = Instant::now();
            }
            None => {
                if track.active || track.alpha.target() > 0.0 {
                    track.active = false;
                    track.alpha.set_target(0.0);
                    if track.alpha.value() > 0.005 {
                        self.last_tick = Instant::now();
                    }
                }
            }
        }
        let a = track.alpha.value().clamp(0.0, 1.0);
        let hh = track.h.value();
        (a > 0.005 && hh > 1.0).then_some((track.y.value(), hh, a))
    }

    pub fn sync_tray_scroll(&mut self, depth: usize, target_scroll: f32) -> f32 {
        let live = self.is_active_mode();
        let scale_k = self.speed;
        let crit_k = 720.0 * scale_k;
        let crit_c = 2.0 * crit_k.sqrt();
        while self.tray_scrolls.len() <= depth {
            self.tray_scrolls.push(TrayScrollTrack {
                pose: None,
                rendered_width: None,
                spring: px_spring(target_scroll, crit_k, crit_c),
                rendered: target_scroll,
            });
        }
        let track = &mut self.tray_scrolls[depth];
        track.rendered =
            sync_scroll_spring(live, &mut track.spring, &mut self.last_tick, target_scroll);
        track.rendered
    }

    pub(crate) fn record_panel_pose(&mut self, scene: &Scene) {
        self.panel_pose = match self.panel_id.as_ref() {
            Some(panel)
                if matches!(
                    panel,
                    PanelId::ControlCenter | PanelId::Launcher | PanelId::Calendar
                ) || panel_buttons_only(panel)
                    || matches!(panel, PanelId::Custom(name) if name == "avatar-picker") =>
            {
                SurfacePose::from_scene(scene)
            }
            _ => None,
        };
    }

    pub(crate) fn panel_source_point(&self, panel: &PanelId, p: Point) -> Option<Point> {
        if panel_buttons_only(panel) {
            return Some(p);
        }
        self.panel_button_point(panel, p)
    }

    fn panel_input_pose(&self, panel: &PanelId) -> Option<&SurfacePose> {
        if !self.is_active_mode() || self.panel_id.as_ref() != Some(panel) {
            return None;
        }
        self.panel_pose.as_ref()
    }

    pub(crate) fn panel_button_point(&self, panel: &PanelId, p: Point) -> Option<Point> {
        self.panel_input_pose(panel)
            .map_or(Some(p), |pose| pose.source_point(p))
    }

    pub(crate) fn panel_drag_point(&self, panel: &PanelId, p: Point) -> Point {
        self.panel_input_pose(panel)
            .map_or(p, |pose| pose.unclipped_source_point(p))
    }

    pub(crate) fn record_tray_pose(&mut self, depth: usize, scene: &Scene) {
        if let Some(track) = self.tray_scrolls.get_mut(depth) {
            track.pose = SurfacePose::from_scene(scene);
            track.rendered_width = Some(scene.width);
        }
    }

    pub(crate) fn tray_source_point(&self, key: &str, depth: usize, p: Point) -> Option<Point> {
        if !self.is_active_mode() || self.tray_active_key.as_deref() != Some(key) {
            return Some(p);
        }
        self.tray_scrolls
            .get(depth)
            .and_then(|t| t.pose.as_ref())
            .map_or(Some(p), |pose| pose.source_point(p))
    }

    pub(crate) fn rendered_tray_width(&self, key: &str, depth: usize) -> Option<u32> {
        if self.tray_active_key.as_deref() != Some(key) {
            return None;
        }
        self.tray_scrolls.get(depth)?.rendered_width
    }

    pub(crate) fn rendered_tray_scroll(&self, key: &str, depth: usize) -> Option<f32> {
        if self.tray_active_key.as_deref() != Some(key) {
            return None;
        }
        self.tray_scrolls.get(depth).map(|track| track.rendered)
    }

    pub(crate) fn clear_tray_scrolls_from(&mut self, depth: usize) {
        self.tray_scrolls.truncate(depth);
    }

    pub fn apply_tray_menu_transition(&mut self, spec: &SurfaceSpec, scene: &mut Scene) {
        if !self.is_active_mode() {
            return;
        }
        self.tray_last_spec = Some(spec.clone());
        self.tray_last_frame = self.capture_source(scene);
        let p = self.tray_presence.value().clamp(0.0, 1.0);
        if (p - 1.0).abs() < 0.002 && !self.tray_exiting && self.tray_presence.is_idle() {
            return;
        }
        let mut tr = directional_popup_transition(
            &self.tray_edge,
            p,
            14.0,
            0.88,
            spec.width,
            spec.height,
            self.tray_exiting,
            12.0,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        if let Some(CachedTransitionSource::Pixmap(ref frame, _)) = self.tray_last_frame {
            tr.cached_frame = Some(frame.clone());
        }
        scene.transition = Some(tr);
    }

    pub fn apply_tray_submenu_transition(
        &self,
        level_idx: usize,
        flipped_left: bool,
        spec: &SurfaceSpec,
        scene: &mut Scene,
    ) {
        if !self.is_active_mode() {
            return;
        }
        let Some(spring) = self.tray_submenu_springs.get(level_idx) else {
            return;
        };
        let p = spring.value().clamp(0.0, 1.0);
        if (p - 1.0).abs() < 0.002 && spring.is_idle() {
            return;
        }
        let edge = if flipped_left { "right" } else { "left" };
        scene.transition = Some(directional_popup_transition(
            edge,
            p,
            12.0,
            0.88,
            spec.width,
            spec.height,
            false,
            12.0,
            self.panel_outline_color,
            self.panel_accent_color,
        ));
    }

    pub fn exiting_tray_menu_surface(&self) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() || !self.tray_exiting {
            return None;
        }
        let p = self.tray_presence.value();
        if p <= 0.015 {
            return None;
        }
        let mut spec = self.tray_last_spec.clone()?;
        let source = self.tray_last_frame.clone()?;
        spec.id = "kaze-tray-menu-closing".to_owned();
        spec.keyboard_mode = KeyboardMode::None;
        spec.input_rect = Some((0, 0, 0, 0));
        let tr = directional_popup_transition(
            &self.tray_edge,
            p,
            14.0,
            0.88,
            spec.width,
            spec.height,
            true,
            12.0,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        Some((
            spec.clone(),
            build_transition_scene(&source, spec.width, spec.height, tr),
        ))
    }

    pub fn has_tray_animations(&self) -> bool {
        self.is_active_mode()
            && (self.tray_exiting
                || !self.tray_presence.is_idle()
                || self.tray_submenu_springs.iter().any(|s| !s.is_idle())
                || self
                    .tray_hovers
                    .iter()
                    .any(|h| !h.y.is_idle() || !h.h.is_idle() || !h.alpha.is_idle())
                || self
                    .tray_scrolls
                    .iter()
                    .any(|track| !track.spring.is_idle()))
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
        self.panel_pose = None;
        self.polkit_spinner_started = None;
        let now = Instant::now();
        let scale_k = self.speed;
        let open_k = 280.0 * scale_k;
        let open_c = 1.94 * open_k.sqrt();
        let close_k = 495.0 * scale_k;
        let close_c = 2.0 * close_k.sqrt();

        self.panel_hover_id = None;
        self.panel_hover_alpha.snap(0.0);
        self.panel_press.snap(0.0);

        let instant_overlay = active.is_some_and(is_instant_overlay_panel)
            || self.panel_id.as_ref().is_some_and(is_instant_overlay_panel);
        if !self.is_active_mode() || instant_overlay {
            self.panel_id = active.cloned();
            self.panel_phase = if active.is_some() {
                PanelPhase::Open
            } else {
                PanelPhase::Idle
            };
            self.panel_presence
                .snap(if active.is_some() { 1.0 } else { 0.0 });
            self.panel_center_xy = active.and(self.panel_next_center_xy);
            self.panel_enter_offset = (0.0, 0.0);
            self.panel_cached = None;
            self.panel_cached_spec = None;
            self.closing_panel = None;
            self.closing_panel_id = None;
            self.handoff_closing = None;
            return;
        }

        let prev_id = self.panel_id.clone();
        match active {
            Some(next) => {
                let reversing_same = self.panel_phase == PanelPhase::Closing
                    && self.closing_panel_id.as_ref() == Some(next);
                let switching = !reversing_same
                    && (prev_id.as_ref().is_some_and(|p| p != next)
                        || self.closing_panel.is_some());
                let (dx, dy) = if switching {
                    match (self.panel_center_xy, self.panel_next_center_xy) {
                        (Some((px, py)), Some((nx, ny))) => (
                            ((nx - px) * 0.14).clamp(-56.0, 56.0),
                            ((ny - py) * 0.14).clamp(-36.0, 36.0),
                        ),
                        _ => (0.0, 0.0),
                    }
                } else {
                    (0.0, 0.0)
                };
                if let Some(spec) = last_open_spec
                    .filter(|_| prev_id.is_some() && self.panel_presence.value() > 0.015)
                {
                    let cached_source = self
                        .panel_cached
                        .take()
                        .map(|(_, _, _, src)| src)
                        .or_else(|| last_open_scene.and_then(|scene| self.capture_source(scene)));
                    if let Some(source) = cached_source {
                        let base_margins = spec.margins;
                        let handoff_spec = SurfaceSpec {
                            id: "kaze-panel-closing".to_owned(),
                            namespace: "kaze-panel-closing".to_owned(),
                            keyboard_mode: KeyboardMode::None,
                            input_rect: Some((0, 0, 0, 0)),
                            ..spec
                        };
                        let start_val = self.panel_presence.value().min(1.0);
                        let mut handoff_spring = SpringAnimation::new(start_val, close_k, close_c);
                        handoff_spring.set_target(0.0);
                        self.handoff_closing = Some(HandoffClosingPanel {
                            snapshot: ClosingPanelSnapshot {
                                spec: handoff_spec,
                                source,
                                base_margins,
                            },
                            spring: handoff_spring,
                            anchor_xy: self.panel_anchor_xy,
                            handoff_offset: (dx * 0.65, dy * 0.65),
                            bar_edge: self.panel_bar_edge.clone(),
                        });
                    }
                } else if let Some(prev_closing) = self.closing_panel.take() {
                    if !reversing_same {
                        let handoff_spec = SurfaceSpec {
                            id: "kaze-panel-closing".to_owned(),
                            namespace: "kaze-panel-closing".to_owned(),
                            keyboard_mode: KeyboardMode::None,
                            input_rect: Some((0, 0, 0, 0)),
                            ..prev_closing.spec
                        };
                        self.handoff_closing = Some(HandoffClosingPanel {
                            snapshot: ClosingPanelSnapshot {
                                spec: handoff_spec,
                                ..prev_closing
                            },
                            spring: self.panel_presence,
                            anchor_xy: self.closing_anchor_xy,
                            handoff_offset: (0.0, 0.0),
                            bar_edge: self.closing_bar_edge.clone(),
                        });
                    }
                }

                self.panel_id = Some(next.clone());
                self.panel_phase = PanelPhase::Opening;
                self.panel_presence.set_params(open_k, open_c);
                self.panel_center_xy = self.panel_next_center_xy;
                self.panel_enter_offset = if switching { (-dx, -dy) } else { (0.0, 0.0) };
                if !reversing_same {
                    self.panel_presence.snap(0.0);
                    self.panel_cached = None;
                    self.panel_cached_spec = None;
                }
                self.panel_presence.set_target(1.0);
                self.closing_panel = None;
                self.closing_panel_id = None;
                self.launcher_sel_init = false;
                self.switcher_sel_init = false;
                self.cc_tab_init = false;
                self.cc_tab_animating = false;
                self.last_tick = now;
            }
            None => {
                self.handoff_closing = None;
                self.panel_enter_offset = (0.0, 0.0);
                if let Some(spec) = last_open_spec {
                    let cached_source = self
                        .panel_cached
                        .take()
                        .map(|(_, _, _, src)| src)
                        .or_else(|| last_open_scene.and_then(|scene| self.capture_source(scene)));
                    let current_p = self.panel_presence.value().clamp(0.0, 1.0);
                    if current_p > 0.015 {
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
                            self.closing_panel_id = prev_id;
                            self.closing_anchor_xy = self.panel_anchor_xy;
                            self.closing_bar_edge = self.panel_bar_edge.clone();
                            self.panel_id = None;
                            self.panel_phase = PanelPhase::Closing;
                            self.panel_presence.set_params(close_k, close_c);
                            self.panel_presence.set_target(0.0);
                            self.last_tick = now;
                            return;
                        }
                    }
                }
                self.panel_id = None;
                self.panel_phase = PanelPhase::Idle;
                self.panel_center_xy = None;
                self.panel_presence.snap(0.0);
                self.panel_cached = None;
                self.panel_cached_spec = None;
                self.closing_panel = None;
                self.closing_panel_id = None;
            }
        }
    }

    pub fn notify_panel_hover(&mut self, target: Option<(&str, Rect)>) {
        if !self.is_active_mode() {
            match target {
                Some((id, rect)) => {
                    self.panel_hover_id = Some(id.to_owned());
                    self.panel_hover_x.snap(rect.x);
                    self.panel_hover_y.snap(rect.y);
                    self.panel_hover_w.snap(rect.width);
                    self.panel_hover_h.snap(rect.height);
                    self.panel_hover_alpha.snap(1.0);
                }
                None => {
                    self.panel_hover_id = None;
                    self.panel_hover_alpha.snap(0.0);
                }
            }
            return;
        }
        match target {
            Some((id, rect)) => {
                let same_id = self.panel_hover_id.as_deref() == Some(id);
                let same_rect = (self.panel_hover_x.target() - rect.x).abs() <= 0.5
                    && (self.panel_hover_y.target() - rect.y).abs() <= 0.5
                    && (self.panel_hover_w.target() - rect.width).abs() <= 0.5
                    && (self.panel_hover_h.target() - rect.height).abs() <= 0.5;
                if same_id && same_rect && self.panel_hover_alpha.target() >= 0.99 {
                    return;
                }
                let dist = (rect.x - self.panel_hover_x.value()).abs()
                    + (rect.y - self.panel_hover_y.value()).abs();
                if self.panel_hover_alpha.value() <= 0.02 || dist > 520.0 {
                    self.panel_hover_x.snap(rect.x);
                    self.panel_hover_y.snap(rect.y);
                    self.panel_hover_w.snap(rect.width);
                    self.panel_hover_h.snap(rect.height);
                } else {
                    self.panel_hover_x.set_target(rect.x);
                    self.panel_hover_y.set_target(rect.y);
                    self.panel_hover_w.set_target(rect.width);
                    self.panel_hover_h.set_target(rect.height);
                }
                self.panel_hover_id = Some(id.to_owned());
                self.panel_hover_alpha.set_target(1.0);
                self.last_tick = Instant::now();
            }
            None => {
                let had_id = self.panel_hover_id.take().is_some();
                if had_id || self.panel_hover_alpha.target() > 0.0 {
                    self.panel_hover_alpha.set_target(0.0);
                    self.last_tick = Instant::now();
                }
            }
        }
    }

    pub fn reanchor_panel_hover_rect(&mut self, rect: Rect) {
        if self.panel_hover_id.is_none() {
            return;
        }
        if (rect.x - self.panel_hover_x.target()).abs() > 0.5
            || (rect.y - self.panel_hover_y.target()).abs() > 0.5
            || (rect.width - self.panel_hover_w.target()).abs() > 0.5
            || (rect.height - self.panel_hover_h.target()).abs() > 0.5
        {
            self.panel_hover_x.snap(rect.x);
            self.panel_hover_y.snap(rect.y);
            self.panel_hover_w.snap(rect.width);
            self.panel_hover_h.snap(rect.height);
        }
    }

    pub fn notify_panel_press(&mut self, pressed: bool) {
        if !self.is_active_mode() {
            self.panel_press.snap(0.0);
            return;
        }
        let target = if pressed { 1.0 } else { 0.0 };
        if (self.panel_press.target() - target).abs() > 0.01 {
            self.panel_press.set_target(target);
            self.last_tick = Instant::now();
        }
    }

    pub fn panel_hover_overlay(&self) -> Option<(Rect, f32, f32)> {
        if !self.is_active_mode() {
            return None;
        }
        let alpha = self.panel_hover_alpha.value().clamp(0.0, 1.0);
        let w = self.panel_hover_w.value();
        let h = self.panel_hover_h.value();
        if alpha <= 0.005 || w <= 2.0 || h <= 2.0 {
            return None;
        }
        let press = self.panel_press.value().clamp(-0.35, 1.0);
        let sx = (self.panel_hover_x.velocity().abs() * 0.008).min(8.0);
        let sy = (self.panel_hover_y.velocity().abs() * 0.008).min(8.0);
        let scale = 0.94 + 0.06 * alpha;
        let dw = (w * scale + sx - 3.0 * press).max(2.0);
        let dh = (h * scale + sy - 3.0 * press).max(2.0);
        let cx = self.panel_hover_x.value() + w * 0.5;
        let cy = self.panel_hover_y.value() + h * 0.5;
        Some((
            Rect {
                x: cx - dw * 0.5,
                y: cy - dh * 0.5,
                width: dw,
                height: dh,
            },
            alpha,
            press,
        ))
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
        let p = self.panel_presence.value();
        if p >= 0.998 && self.panel_presence.is_idle() {
            return;
        }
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
            Some(CachedTransitionSource::Pixmap(f, _)) => Some(f),
            _ => None,
        };
        let mut tr = panel_surface_transform(
            spec,
            self.panel_anchor_xy,
            p,
            false,
            self.panel_enter_offset,
            &self.panel_bar_edge,
            self.panel_corner_radius,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        tr.cached_frame = frame;
        scene.transition = Some(tr);
    }

    pub fn closing_panel_surface(&self) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() || self.panel_phase != PanelPhase::Closing {
            return None;
        }
        let snap = self.closing_panel.as_ref()?;
        let p = self.panel_presence.value();
        if p <= 0.015 {
            return None;
        }
        let mut spec = snap.spec.clone();
        spec.margins = snap.base_margins;
        let tr = panel_surface_transform(
            &spec,
            self.closing_anchor_xy,
            p,
            true,
            (0.0, 0.0),
            &self.closing_bar_edge,
            self.panel_corner_radius,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        let scene = build_transition_scene(&snap.source, spec.width, spec.height, tr);
        Some((spec, scene))
    }

    pub fn handoff_closing_panel_surface(&self) -> Option<(SurfaceSpec, Scene)> {
        if !self.is_active_mode() {
            return None;
        }
        let handoff = self.handoff_closing.as_ref()?;
        let p = handoff.spring.value();
        if p <= 0.015 {
            return None;
        }
        let mut spec = handoff.snapshot.spec.clone();
        spec.margins = handoff.snapshot.base_margins;
        let tr = panel_surface_transform(
            &spec,
            handoff.anchor_xy,
            p,
            true,
            handoff.handoff_offset,
            &handoff.bar_edge,
            self.panel_corner_radius,
            self.panel_outline_color,
            self.panel_accent_color,
        );
        let scene = build_transition_scene(&handoff.snapshot.source, spec.width, spec.height, tr);
        Some((spec, scene))
    }

    pub fn clear_closing_panel(&mut self) {
        self.closing_panel = None;
        self.closing_panel_id = None;
        self.handoff_closing = None;
    }

    pub fn clear_transient_surfaces_for_capture(&mut self) {
        self.panel_id = None;
        self.polkit_spinner_started = None;
        self.panel_phase = PanelPhase::Idle;
        self.panel_center_xy = None;
        self.panel_enter_offset = (0.0, 0.0);
        self.panel_presence.snap(0.0);
        self.panel_hover_id = None;
        self.panel_hover_alpha.snap(0.0);
        self.panel_press.snap(0.0);
        self.panel_pose = None;
        self.panel_cached = None;
        self.panel_cached_spec = None;
        self.clear_closing_panel();
        self.tray_active_key = None;
        self.tray_exiting = false;
        self.tray_presence.snap(0.0);
        self.tray_last_spec = None;
        self.tray_last_frame = None;
        self.tray_submenu_springs.clear();
        self.tray_hovers.clear();
        self.tray_scrolls.clear();
        self.tooltip_active = false;
        self.tooltip_presence.snap(0.0);
        self.tooltip_meta = None;
    }

    pub(crate) fn retire_osd_surface(&mut self, active: bool) {
        self.osd_last_frame = None;
        self.osd_last_spec = None;
        if !active {
            self.osd_active_last = false;
            self.osd_presence.snap(0.0);
            self.osd_opacity_anchor = None;
            self.osd_level.snap(self.osd_level.target());
        }
    }

    pub(crate) fn snap_osd_level(&mut self, level: f32) {
        self.osd_level.snap(level);
    }

    fn osd_fade_opacity(&self, p: f32, exiting: bool) -> f32 {
        let p = p.clamp(0.0, 1.0);
        let curve = osd_phase_opacity(p, exiting);
        let Some((start, opacity)) = self.osd_opacity_anchor else {
            return curve;
        };
        let curve_start = osd_phase_opacity(start, exiting);
        if exiting {
            opacity * (curve / curve_start.max(f32::EPSILON)).clamp(0.0, 1.0)
        } else {
            let t = if 1.0 - curve_start > f32::EPSILON {
                (curve - curve_start) / (1.0 - curve_start)
            } else {
                (p - start) / (1.0 - start).max(f32::EPSILON)
            };
            opacity + (1.0 - opacity) * t.clamp(0.0, 1.0)
        }
    }

    pub fn sync_osd(&mut self, active: bool, target_value: f32) -> (bool, f32) {
        if !self.is_active_mode() {
            self.osd_active_last = active;
            self.osd_opacity_anchor = None;
            self.osd_presence.snap(if active { 1.0 } else { 0.0 });
            self.osd_level.snap(target_value);
            return (active, target_value);
        }
        if !active && self.osd_active_last && self.osd_last_frame.is_none() {
            self.retire_osd_surface(false);
        }
        if active != self.osd_active_last {
            let p = self.osd_presence.value();
            self.osd_opacity_anchor = (p > 0.015 && p < 1.0)
                .then(|| (p, self.osd_fade_opacity(p, !self.osd_active_last)));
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
        (visible, self.osd_level.value().clamp(0.0, 1.5))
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
        if (p - 1.0).abs() < 0.002 && self.osd_presence.is_idle() {
            if active {
                if let Some(captured) = self.capture_source(scene) {
                    self.osd_last_frame = Some(captured);
                }
            }
            return;
        }
        let cached_source = if !active {
            self.osd_last_frame.clone()
        } else {
            let captured = self.capture_source(scene);
            self.osd_last_frame = captured.clone();
            captured
        };
        let mut tr = anchor_osd_transform(spec, p, self.osd_fade_opacity(p, !active));
        if let Some(CachedTransitionSource::Pixmap(f, _)) = cached_source {
            tr.cached_frame = Some(f);
        }
        scene.transition = Some(tr);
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
        let tr = anchor_osd_transform(&spec, p, self.osd_fade_opacity(p, true));
        let scene = build_transition_scene(&source, spec.width, spec.height, tr);
        Some((spec, scene))
    }

    pub fn animate_toast(
        &mut self,
        id: u32,
        target_top: i32,
        spec: &mut SurfaceSpec,
        scene: &mut Scene,
    ) {
        self.animate_toast_for_output(id, None, target_top, spec, scene);
    }

    pub(crate) fn animate_toast_for_output(
        &mut self,
        id: u32,
        output: Option<&str>,
        target_top: i32,
        spec: &SurfaceSpec,
        scene: &mut Scene,
    ) {
        if !self.live {
            return;
        }
        let gpu_transitions = self.gpu_transitions;
        let scale = self.scale;
        let scale_k = self.speed;
        let osd_k = 560.0 * scale_k;
        let osd_c = 1.90 * osd_k.sqrt();
        let glide_k = 640.0 * scale_k;
        let glide_c = 1.72 * glide_k.sqrt();
        let capture = |s: &Scene| {
            if gpu_transitions {
                Some(CachedTransitionSource::Scene(strip_transition(s)))
            } else {
                SoftwareRenderer::new(scale)
                    .render_frame(s)
                    .ok()
                    .map(|frame| CachedTransitionSource::Pixmap(frame, strip_transition(s)))
            }
        };
        let track = self.toasts.entry(id).or_insert_with(|| {
            let slide = SpringAnimation::new(0.0, osd_k, osd_c);
            let swipe_x = px_spring(0.0, glide_k, glide_c);
            ToastTrack {
                slide,
                views: Vec::new(),
                swipe_surface: None,
                swipe_x,
                dragging: false,
                exit_dir_x: 0.0,
                exit_start_x: 0.0,
                exiting: false,
            }
        });
        track.exiting = false;
        track.exit_dir_x = 0.0;
        track.exit_start_x = 0.0;
        let top = target_top as f32;
        let index = track
            .views
            .iter()
            .position(|v| v.output.as_deref() == output)
            .unwrap_or_else(|| {
                track.views.reserve_exact(1);
                track.views.push(ToastView {
                    output: output.map(str::to_owned),
                    top: px_spring(top, glide_k, glide_c),
                    pose: None,
                    spec: spec.clone(),
                    last_frame: None,
                    seen: true,
                });
                track.views.len() - 1
            });
        let view = &mut track.views[index];
        view.seen = true;
        if view.spec != *spec {
            view.spec.clone_from(spec);
        }
        if !self.enabled {
            track.slide.snap(1.0);
            view.top.snap(top);
            view.pose = None;
            return;
        }
        if self.frame_origin.is_none() && (track.slide.target() != 1.0 || view.top.target() != top)
        {
            self.last_tick = Instant::now();
        }
        track.slide.set_target(1.0);
        view.top.set_target(top);
        let p = track.slide.value();
        let offset_y = (view.top.value() - top).clamp(-64.0, 64.0);
        let owns_swipe = track
            .swipe_surface
            .as_deref()
            .is_none_or(|owner| owner == spec.id);
        let swipe_x = if owns_swipe {
            track.swipe_x.value()
        } else {
            0.0
        };
        if (p - 1.0).abs() > 0.002
            || !track.slide.is_idle()
            || offset_y.abs() > 0.5
            || !view.top.is_idle()
            || (owns_swipe && (track.dragging || swipe_x.abs() > 0.5 || !track.swipe_x.is_idle()))
        {
            let captured = capture(scene);
            view.last_frame = captured.clone();
            let mut tr = anchor_toast_transform(spec, p, offset_y, swipe_x, 0.0, 0.0, false);
            if let Some(CachedTransitionSource::Pixmap(f, _)) = captured {
                tr.cached_frame = Some(f);
            }
            scene.transition = Some(tr);
        } else if let Some(CachedTransitionSource::Scene(last)) = &mut view.last_frame {
            let last = Arc::make_mut(last);
            last.clone_from(scene);
            last.transition = None;
        } else {
            view.last_frame = Some(CachedTransitionSource::Scene(strip_transition(scene)));
        }
        view.pose = SurfacePose::from_scene(scene);
    }

    pub(crate) fn toast_source_point(&self, id: u32, surface: &str, point: Point) -> Option<Point> {
        self.toasts
            .get(&id)
            .and_then(|track| track.views.iter().find(|view| view.spec.id == surface))
            .and_then(|view| view.pose.as_ref())
            .map_or(Some(point), |pose| pose.source_point(point))
    }

    pub fn set_toast_drag_x(&mut self, id: u32, dx: f32) {
        self.set_toast_drag_for_surface(id, None, dx);
    }

    pub(crate) fn set_toast_drag_for_surface(&mut self, id: u32, owner: Option<&str>, dx: f32) {
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let scale_k = self.speed;
        let osd_k = 560.0 * scale_k;
        let osd_c = 1.90 * osd_k.sqrt();
        let glide_k = 640.0 * scale_k;
        let glide_c = 1.72 * glide_k.sqrt();
        let track = self.toasts.entry(id).or_insert_with(|| {
            let slide = SpringAnimation::new(1.0, osd_k, osd_c);
            let swipe_x = px_spring(0.0, glide_k, glide_c);
            ToastTrack {
                slide,
                views: Vec::new(),
                swipe_surface: None,
                swipe_x,
                dragging: true,
                exit_dir_x: 0.0,
                exit_start_x: 0.0,
                exiting: false,
            }
        });
        if track.swipe_surface.as_deref() != owner {
            track.swipe_surface = owner.map(str::to_owned);
        }
        track.dragging = true;
        track.swipe_x.snap(dx);
    }

    pub fn release_toast_drag_snap_back(&mut self, id: u32, velocity_x: f32) {
        let active = self.is_active_mode();
        if let Some(track) = self.toasts.get_mut(&id) {
            track.dragging = false;
            if active {
                track.swipe_x.set_target(0.0);
                let vel = if velocity_x.is_finite() {
                    velocity_x.clamp(-1800.0, 1800.0)
                } else {
                    0.0
                };
                track.swipe_x.set_velocity(vel);
                self.last_tick = Instant::now();
            } else {
                track.swipe_x.snap(0.0);
            }
        }
    }

    pub fn begin_toast_swipe_exit(&mut self, id: u32, dir_x: f32, current_dx: f32) {
        if !self.is_active_mode() {
            self.toasts.remove(&id);
            return;
        }
        if let Some(track) = self.toasts.get_mut(&id) {
            track.dragging = false;
            track.exiting = true;
            track.exit_dir_x = if dir_x < 0.0 { -1.0 } else { 1.0 };
            track.exit_start_x = if current_dx.is_finite() {
                current_dx
            } else {
                0.0
            };
            track.swipe_x.snap(0.0);
            track.slide.snap(1.0);
            track.slide.set_target(0.0);
            self.last_tick = Instant::now();
        }
    }

    pub(crate) fn toast_swipe_surface(&self, id: u32) -> Option<&str> {
        self.toasts.get(&id)?.swipe_surface.as_deref()
    }

    pub fn toast_swipe_offset(&self, id: u32) -> f32 {
        self.toasts
            .get(&id)
            .map_or(0.0, |track| track.swipe_x.value())
    }

    pub fn begin_toast_exit(&mut self, id: u32) {
        if !self.is_active_mode() {
            self.toasts.remove(&id);
            return;
        }
        if let Some(track) = self.toasts.get_mut(&id) {
            track.dragging = false;
            track.exiting = true;
            track.exit_dir_x = 0.0;
            track.exit_start_x = 0.0;
            track.slide.set_target(0.0);
            self.last_tick = Instant::now();
        }
    }

    pub fn toast_in_surface_progress(&self, id: u32) -> (f32, f32, bool) {
        if let Some(track) = self.toasts.get(&id) {
            let p = track.slide.value();
            (
                p.clamp(0.0, 1.0),
                36.0 * (1.0 - p.clamp(0.0, 1.0)),
                track.exiting,
            )
        } else {
            (1.0, 0.0, false)
        }
    }

    pub fn toast_vertical_offset(&self, id: u32, target_top: i32) -> f32 {
        if let Some(view) = self.toasts.get(&id).and_then(|t| {
            t.views
                .iter()
                .find(|v| v.top.target() == target_top as f32)
                .or_else(|| t.views.last())
        }) {
            (view.top.value() - target_top as f32).clamp(-64.0, 64.0)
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
        track.views.last()?.exit(
            p,
            track.swipe_surface.as_deref(),
            track.exit_dir_x,
            track.exit_start_x,
        )
    }

    pub fn collect_exiting_toasts(
        &mut self,
        active_toast_ids: &HashSet<u32>,
        surfaces: &mut Vec<(SurfaceSpec, Scene)>,
    ) {
        let live = self.is_active_mode();
        self.toasts.retain(|id, track| {
            if active_toast_ids.contains(id) {
                track
                    .views
                    .retain_mut(|view| std::mem::take(&mut view.seen));
                if track.views.capacity() > track.views.len() * 2 {
                    track.views.shrink_to_fit();
                }
                if track
                    .swipe_surface
                    .as_deref()
                    .is_some_and(|owner| !track.views.iter().any(|v| v.spec.id == owner))
                {
                    track.swipe_surface = None;
                    track.dragging = false;
                    track.swipe_x.snap(0.0);
                }
                return true;
            }
            if !live || track.slide.value() <= 0.015 {
                return false;
            }
            if !track.exiting {
                track.exiting = true;
                track.slide.set_target(0.0);
                self.last_tick = Instant::now();
            }
            for view in &mut track.views {
                if surfaces
                    .iter()
                    .any(|(existing, _)| existing.id == view.spec.id)
                {
                    continue;
                }
                view.prepare_exit(self.gpu_transitions, self.scale);
                if let Some(surface) = view.exit(
                    track.slide.value(),
                    track.swipe_surface.as_deref(),
                    track.exit_dir_x,
                    track.exit_start_x,
                ) {
                    surfaces.push(surface);
                }
            }
            true
        });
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
            if (self.launcher_scroll.target() - target_scroll).abs() > 0.1 {
                self.launcher_scroll.set_target(target_scroll);
                self.last_tick = Instant::now();
            }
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

    pub fn sync_switcher(&mut self, selected: usize) -> Option<f32> {
        self.sync_switcher_selection(selected, None)
    }

    pub(crate) fn sync_switcher_selection(
        &mut self,
        selected: usize,
        strip_len: Option<usize>,
    ) -> Option<f32> {
        let t = selected as f32;
        if !self.is_active_mode() || !self.switcher_sel_init || self.switcher_strip_len != strip_len
        {
            self.switcher_sel.snap(t);
            self.switcher_sel_init = true;
            self.switcher_strip_len = strip_len;
            return None;
        }
        let delta = t - self.switcher_sel.target();
        if delta.abs() > 0.001 {
            if let Some(n) = strip_len {
                let span = n as f32;
                if delta.abs() > span * 0.5 {
                    let velocity = self.switcher_sel.velocity();
                    self.switcher_sel
                        .snap(self.switcher_sel.value() + span * delta.signum());
                    self.switcher_sel.set_velocity(velocity);
                }
            }
            self.switcher_sel.set_target(t);
            self.last_tick = Instant::now();
        }
        (!self.switcher_sel.is_idle()).then(|| {
            let x = self.switcher_sel.value();
            if let Some(n) = strip_len {
                let half = n as f32 * 0.5;
                x.clamp(t - half, t + half)
            } else {
                x
            }
        })
    }

    pub(crate) fn reset_clipboard_scroll(&mut self) {
        self.clipboard_scroll.snap(0.0);
    }

    pub fn sync_clipboard_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.clipboard_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub(crate) fn snap_settings_content_scroll(&mut self, offset: f32) {
        self.settings_scroll.snap(offset);
    }

    pub fn sync_settings_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.settings_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub fn sync_wallpaper_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.wallpaper_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub(crate) fn snap_cc_scroll(&mut self, offset: f32) {
        self.cc_scroll.snap(offset);
    }

    pub fn sync_cc_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.cc_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub fn sync_cc_sidebar_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.cc_sidebar_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub fn sync_keybinds_scroll(&mut self, target_scroll: f32) -> f32 {
        sync_scroll_spring(
            self.is_active_mode(),
            &mut self.keybinds_scroll,
            &mut self.last_tick,
            target_scroll,
        )
    }

    pub fn sync_popup_presence(
        active_flag: &mut bool,
        spring: &mut SpringAnimation,
        last_tick: &mut Instant,
        live_active: bool,
        open: bool,
    ) -> Option<f32> {
        if !live_active {
            *active_flag = open;
            spring.snap(if open { 1.0 } else { 0.0 });
            return None;
        }
        if open && !*active_flag {
            spring.snap(0.0);
            spring.set_target(1.0);
            *last_tick = Instant::now();
        } else if !open && *active_flag {
            spring.snap(0.0);
        }
        *active_flag = open;
        (open && !spring.is_idle()).then(|| spring.value().clamp(0.0, 1.0))
    }

    pub fn sync_cc_popup(&mut self, open: bool) -> Option<f32> {
        let live = self.is_active_mode();
        Self::sync_popup_presence(
            &mut self.cc_popup_active,
            &mut self.cc_popup_presence,
            &mut self.last_tick,
            live,
            open,
        )
    }

    pub fn sync_launcher_ctx(&mut self, open: bool) -> Option<f32> {
        let live = self.is_active_mode();
        Self::sync_popup_presence(
            &mut self.launcher_ctx_active,
            &mut self.launcher_ctx_presence,
            &mut self.last_tick,
            live,
            open,
        )
    }

    pub fn sync_wp_menu(&mut self, open: bool) -> Option<f32> {
        let live = self.is_active_mode();
        Self::sync_popup_presence(
            &mut self.wp_menu_active,
            &mut self.wp_menu_presence,
            &mut self.last_tick,
            live,
            open,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_settings_motion(
        &mut self,
        tab: usize,
        rail_y: f32,
        subtab: usize,
        subview: u8,
        menu_open: bool,
        content_scroll: f32,
        sidebar_scroll: f32,
    ) -> (Option<f32>, f32, f32, f32, Option<f32>, f32, f32) {
        let live = self.is_active_mode();
        let smooth_content = sync_scroll_spring(
            live,
            &mut self.settings_scroll,
            &mut self.last_tick,
            content_scroll,
        );
        let smooth_sidebar = sync_scroll_spring(
            live,
            &mut self.settings_sidebar_scroll,
            &mut self.last_tick,
            sidebar_scroll,
        );
        if !live {
            self.settings_tab_last = Some(tab);
            self.settings_subtab_last = subtab;
            self.settings_subview_last = subview;
            self.settings_tab_y.snap(rail_y);
            self.settings_tab_y_init = true;
            self.settings_view_progress.snap(1.0);
            self.settings_view_dir = (0.0, 0.0);
            self.settings_menu_active = menu_open;
            self.settings_menu_presence
                .snap(if menu_open { 1.0 } else { 0.0 });
            return (None, 0.0, 0.0, 0.0, None, smooth_content, smooth_sidebar);
        }

        if !self.settings_tab_y_init {
            self.settings_tab_y.snap(rail_y);
            self.settings_tab_y_init = true;
        } else if (self.settings_tab_y.target() - rail_y).abs() > 0.1 {
            self.settings_tab_y.set_target(rail_y);
            self.last_tick = Instant::now();
        }

        if let Some(prev_tab) = self.settings_tab_last {
            if subview != self.settings_subview_last {
                let dir_x = if subview > 0 { 28.0 } else { -28.0 };
                self.settings_subview_last = subview;
                self.settings_view_dir = (dir_x, 0.0);
                self.settings_view_progress.snap(0.0);
                self.settings_view_progress.set_target(1.0);
                self.last_tick = Instant::now();
            } else if tab != prev_tab {
                let dir_y = if tab > prev_tab { 20.0 } else { -20.0 };
                self.settings_tab_last = Some(tab);
                self.settings_subtab_last = subtab;
                self.settings_view_dir = (0.0, dir_y);
                self.settings_view_progress.snap(0.0);
                self.settings_view_progress.set_target(1.0);
                self.last_tick = Instant::now();
            } else if subtab != self.settings_subtab_last {
                let dir_x = if subtab > self.settings_subtab_last {
                    28.0
                } else {
                    -28.0
                };
                self.settings_subtab_last = subtab;
                self.settings_view_dir = (dir_x, 0.0);
                self.settings_view_progress.snap(0.0);
                self.settings_view_progress.set_target(1.0);
                self.last_tick = Instant::now();
            }
        } else {
            self.settings_tab_last = Some(tab);
            self.settings_subtab_last = subtab;
            self.settings_subview_last = subview;
        }

        if menu_open && !self.settings_menu_active {
            self.settings_menu_active = true;
            self.settings_menu_presence.set_target(1.0);
            self.last_tick = Instant::now();
        } else if !menu_open && self.settings_menu_active {
            self.settings_menu_active = false;
            self.settings_menu_presence.set_target(0.0);
            if self.settings_menu_presence.value() > 0.015 {
                self.last_tick = Instant::now();
            }
        }

        let vp = self.settings_view_progress.value().clamp(0.0, 1.0);
        let (ox, oy, fade) = if !self.settings_view_progress.is_idle() && vp < 0.998 {
            let rem = 1.0 - vp;
            (
                self.settings_view_dir.0 * rem,
                self.settings_view_dir.1 * rem,
                (1.0 - Easing::ExpressiveFastEffects.sample(vp)).clamp(0.0, 1.0) * 0.85,
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let indicator_y = (!self.settings_tab_y.is_idle()).then(|| self.settings_tab_y.value());
        let menu_p = if self.settings_menu_active {
            (!self.settings_menu_presence.is_idle())
                .then(|| self.settings_menu_presence.value().clamp(0.0, 1.0))
        } else if self.settings_menu_presence.value() > 0.015 {
            Some(self.settings_menu_presence.value().clamp(0.0, 1.0))
        } else {
            Some(0.0)
        };
        (
            indicator_y,
            ox,
            oy,
            fade,
            menu_p,
            smooth_content,
            smooth_sidebar,
        )
    }

    pub fn sync_vm_hub(&mut self, tab_idx: u8, scroll: f32) -> (f32, f32, f32) {
        let live = self.is_active_mode();
        let animate_scroll = live && self.vm_hub_tab_last.is_none_or(|prev| prev == tab_idx);
        let smooth_scroll = sync_scroll_spring(
            animate_scroll,
            &mut self.vm_hub_scroll,
            &mut self.last_tick,
            scroll,
        );
        if !live {
            self.vm_hub_tab_last = Some(tab_idx);
            self.vm_hub_view.snap(1.0);
            self.vm_hub_dir = 0.0;
            return (0.0, 0.0, smooth_scroll);
        }
        match self.vm_hub_tab_last {
            Some(prev) if prev != tab_idx => {
                self.vm_hub_dir = if tab_idx > prev { 28.0 } else { -28.0 };
                self.vm_hub_tab_last = Some(tab_idx);
                self.vm_hub_view.snap(0.0);
                self.vm_hub_view.set_target(1.0);
                self.last_tick = Instant::now();
            }
            None => {
                self.vm_hub_tab_last = Some(tab_idx);
            }
            _ => {}
        }
        let p = self.vm_hub_view.value().clamp(0.0, 1.0);
        let (ox, fade) = if !self.vm_hub_view.is_idle() && p < 0.998 {
            (
                self.vm_hub_dir * (1.0 - p),
                (1.0 - Easing::ExpressiveFastEffects.sample(p)).clamp(0.0, 1.0) * 0.85,
            )
        } else {
            (0.0, 0.0)
        };
        (ox, fade, smooth_scroll)
    }

    pub fn sync_theme_hub(&mut self, tab_idx: u8, scroll: f32) -> (f32, f32, f32) {
        let live = self.is_active_mode();
        let animate_scroll = live && self.theme_hub_tab_last.is_none_or(|prev| prev == tab_idx);
        let smooth_scroll = sync_scroll_spring(
            animate_scroll,
            &mut self.theme_hub_scroll,
            &mut self.last_tick,
            scroll,
        );
        if !live {
            self.theme_hub_tab_last = Some(tab_idx);
            self.theme_hub_view.snap(1.0);
            self.theme_hub_dir = 0.0;
            return (0.0, 0.0, smooth_scroll);
        }
        match self.theme_hub_tab_last {
            Some(prev) if prev != tab_idx => {
                self.theme_hub_dir = if tab_idx > prev { 28.0 } else { -28.0 };
                self.theme_hub_tab_last = Some(tab_idx);
                self.theme_hub_view.snap(0.0);
                self.theme_hub_view.set_target(1.0);
                self.last_tick = Instant::now();
            }
            None => {
                self.theme_hub_tab_last = Some(tab_idx);
            }
            _ => {}
        }
        let p = self.theme_hub_view.value().clamp(0.0, 1.0);
        let (ox, fade) = if !self.theme_hub_view.is_idle() && p < 0.998 {
            (
                self.theme_hub_dir * (1.0 - p),
                (1.0 - Easing::ExpressiveFastEffects.sample(p)).clamp(0.0, 1.0) * 0.85,
            )
        } else {
            (0.0, 0.0)
        };
        (ox, fade, smooth_scroll)
    }

    pub(crate) fn reset_calendar_agenda_scroll(&mut self) {
        self.calendar_scroll.snap(0.0);
    }

    pub(crate) fn rendered_calendar_month(&self) -> Option<(i32, u8)> {
        self.cal_ym_last
    }

    pub fn sync_calendar(&mut self, year: i32, month: u8, agenda_scroll: f32) -> (f32, f32, f32) {
        let live = self.is_active_mode();
        let smooth_scroll = sync_scroll_spring(
            live,
            &mut self.calendar_scroll,
            &mut self.last_tick,
            agenda_scroll,
        );
        let ym = (year, month);
        if !live {
            self.cal_ym_last = Some(ym);
            self.cal_month_view.snap(1.0);
            self.cal_month_dir = 0.0;
            return (0.0, 0.0, smooth_scroll);
        }
        match self.cal_ym_last {
            Some(prev) if prev != ym => {
                self.cal_month_dir = if ym > prev { 24.0 } else { -24.0 };
                self.cal_ym_last = Some(ym);
                self.cal_month_view.snap(0.0);
                self.cal_month_view.set_target(1.0);
                self.last_tick = Instant::now();
            }
            None => {
                self.cal_ym_last = Some(ym);
            }
            _ => {}
        }
        let p = self.cal_month_view.value().clamp(0.0, 1.0);
        let (ox, fade) = if !self.cal_month_view.is_idle() && p < 0.998 {
            (
                self.cal_month_dir * (1.0 - p),
                (1.0 - Easing::ExpressiveFastEffects.sample(p)).clamp(0.0, 1.0) * 0.85,
            )
        } else {
            (0.0, 0.0)
        };
        (ox, fade, smooth_scroll)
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
        let row_moved = self.cc_tab == Some(active_tab)
            && tab_index.is_some_and(|index| self.cc_tab_index.target() != index as f32);
        if !self.cc_tab_init || row_moved {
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
            let dur = 240.0 / self.speed;
            let raw = (Instant::now()
                .duration_since(self.cc_tab_started)
                .as_secs_f32()
                * 1000.0
                / dur)
                .clamp(0.0, 1.0);
            let spatial = Easing::EmphasizedDecel.sample(raw);
            let alpha = Easing::ExpressiveFastEffects.sample(raw);
            (
                self.cc_tab_dir * 26.0 * (1.0 - spatial),
                (1.0 - alpha) * 0.85,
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
            self.cc_vol.value().clamp(0.0, 1.5),
            self.cc_mic.value().clamp(0.0, 1.0),
            self.cc_bright.value().clamp(0.0, 1.0),
        )
    }

    pub fn reset_wallpaper_batch(&mut self, outputs: &[(String, i32, i32, u32, u32)]) {
        self.wp_pick = None;
        let connected = |name: &String| {
            outputs.iter().any(|out| out.0 == *name) || (outputs.is_empty() && name.is_empty())
        };
        self.wp_paths.retain(|name, _| connected(name));
        self.wp_tracks.retain(|name, track| {
            if outputs
                .iter()
                .any(|out| out.0 == *name && !track.matches_size((out.3, out.4)))
            {
                track.last_shm = None;
            }
            connected(name)
        });
    }

    pub fn begin_wallpaper_transition(
        &mut self,
        output: &str,
        new_path: Option<&str>,
        prev_scene: Option<&Scene>,
        next_scene: &Scene,
        config: &WallpaperConfig,
    ) {
        if !config.enabled || new_path.is_none() {
            self.wp_paths.remove(output);
            self.wp_tracks.remove(output);
            return;
        }
        let path = new_path.unwrap_or_default();
        if self.wp_paths.get(output).is_some_and(|last| last == path) {
            return;
        }
        let previous_path = self.wp_paths.insert(output.to_owned(), path.to_owned());
        let had_previous = previous_path.is_some();
        let interrupted = self.wp_tracks.remove(output);
        let duration_ms = kaze_shell_bar::wallpaper::wallpaper_transition_duration_ms(config);
        if !self.live || (!had_previous && !config.transition_on_startup) || duration_ms <= 0.0 {
            return;
        }
        let previous = prev_scene.filter(|_| had_previous).and_then(|scene| {
            interrupted
                .and_then(|track| track.handoff(next_scene.width, next_scene.height))
                .or_else(|| self.capture_source(scene))
        });
        let Some(next) = self.capture_source(next_scene) else {
            return;
        };
        let sample = || WallpaperPick::sample(&config.transitions);
        let pick = if config.sync_transitions {
            *self.wp_pick.get_or_insert_with(sample)
        } else {
            sample()
        };
        self.wp_tracks.insert(
            output.to_owned(),
            WallpaperAnimation {
                last_shm: (!self.gpu_transitions).then(Arc::default),
                pick,
                duration_ms,
                softness: config.edge_smoothness,
                previous_path: previous_path.filter(|_| previous.is_some()),
                previous,
                next,
                thresholds: pick.thresholds(next_scene.width, next_scene.height),
            },
        );
    }

    pub(crate) fn wallpaper_resize_pending(
        &mut self,
        output: &str,
        path: Option<&str>,
        size: (u32, u32),
        load: impl Fn(&str) -> Option<Scene>,
    ) -> bool {
        let Some(track) = self.wp_tracks.get(output).filter(|t| !t.matches_size(size)) else {
            return false;
        };
        let Some(path) = path.filter(|p| self.wp_paths.get(output).is_some_and(|s| s == p)) else {
            return false;
        };
        if let Some(previous_path) = track.previous_path.as_deref().filter(|_| {
            track
                .previous
                .as_ref()
                .is_some_and(|prev| prev.size() != size)
        }) {
            let Some(scene) = load(previous_path) else {
                return true;
            };
            let Some(previous) = self.capture_source(&scene) else {
                self.wp_tracks.remove(output);
                return false;
            };
            if let Some(track) = self.wp_tracks.get_mut(output) {
                track.previous = Some(previous);
            }
        }
        let Some(scene) = load(path) else {
            return true;
        };
        let Some(next) = self.capture_source(&scene) else {
            self.wp_tracks.remove(output);
            return false;
        };
        if let Some(track) = self.wp_tracks.get_mut(output) {
            track.next = next;
            track.last_shm = (!self.gpu_transitions).then(Arc::default);
            track.thresholds = track.pick.thresholds(size.0, size.1);
        }
        false
    }

    pub fn wallpaper_transition_scene(
        &self,
        output: &str,
        path: Option<&str>,
        width: u32,
        height: u32,
    ) -> Option<Scene> {
        if self.wp_paths.get(output).map(String::as_str) != path {
            return None;
        }
        let track = self.wp_tracks.get(output)?;
        if !track.matches_size((width, height)) {
            return None;
        }
        let progress = track.progress(Instant::now());
        let scale = if track.pick.kind == WallpaperTransition::Zoom {
            1.0 + 0.25 * (1.0 - progress).powi(2)
        } else {
            1.0
        };
        let mut tr = SurfaceTransition {
            shm_handoff: track
                .last_shm
                .as_ref()
                .map(Arc::downgrade)
                .unwrap_or_default(),
            reveal: track
                .thresholds
                .as_ref()
                .map(|thresholds| kaze_render::scene::RevealMask {
                    thresholds: thresholds.clone(),
                    progress,
                    softness: track.softness,
                }),
            scale_x: scale,
            scale_y: scale,
            pivot_x: width as f32 * 0.5,
            pivot_y: height as f32 * 0.5,
            opacity: if track.thresholds.is_some() {
                1.0
            } else {
                progress
            },
            crossfade_alpha: if track.previous.is_some() { 1.0 } else { 0.0 },
            ..SurfaceTransition::default()
        };
        if let Some(prev) = track.previous.as_ref() {
            match prev {
                CachedTransitionSource::Pixmap(f, source) => {
                    tr.crossfade_from = Some(f.clone());
                    tr.crossfade_from_scene = Some(source.clone());
                }
                CachedTransitionSource::Scene(s) => tr.crossfade_from_scene = Some(s.clone()),
            }
        }
        Some(build_transition_scene(&track.next, width, height, tr))
    }

    pub fn is_wallpaper_animating(&self) -> bool {
        !self.wp_tracks.is_empty()
    }

    pub fn notify_locked(&mut self, locked: bool) {
        if locked == self.lock_was_locked {
            return;
        }
        self.lock_was_locked = locked;
        if locked {
            self.dock_tracks.clear();
        }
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
        let dur = 380.0 / self.speed;
        let raw = (Instant::now()
            .duration_since(self.lock_started)
            .as_secs_f32()
            * 1000.0
            / dur)
            .clamp(0.0, 1.0);
        let spatial = Easing::EmphasizedDecel.sample(raw).clamp(0.0, 1.0);
        let alpha = Easing::ExpressiveFastEffects.sample(raw).clamp(0.0, 1.0);
        scene.transition = Some(SurfaceTransition {
            translate_x: 0.0,
            translate_y: 12.0 * (1.0 - spatial),
            scale_x: 0.96 + 0.04 * spatial,
            scale_y: 0.96 + 0.04 * spatial,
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
                || !self.hover_alpha.is_idle()
                || !self.bar_press.is_idle()
                || !self.bar_accordion.is_idle()
                || self
                    .bar_groups
                    .values()
                    .flatten()
                    .any(|(_, s)| !s.is_idle()))
    }

    pub fn has_panel_animations(&self) -> bool {
        self.is_active_mode()
            && (matches!(self.panel_phase, PanelPhase::Opening | PanelPhase::Closing)
                || self.polkit_spinner_started.is_some()
                || self.handoff_closing.is_some()
                || !self.panel_presence.is_idle()
                || !self.panel_hover_x.is_idle()
                || !self.panel_hover_y.is_idle()
                || !self.panel_hover_w.is_idle()
                || !self.panel_hover_h.is_idle()
                || !self.panel_hover_alpha.is_idle()
                || !self.panel_press.is_idle()
                || !self.launcher_sel.is_idle()
                || !self.launcher_scroll.is_idle()
                || !self.launcher_ctx_presence.is_idle()
                || !self.clipboard_scroll.is_idle()
                || !self.settings_scroll.is_idle()
                || !self.settings_sidebar_scroll.is_idle()
                || !self.settings_tab_y.is_idle()
                || !self.settings_view_progress.is_idle()
                || !self.settings_menu_presence.is_idle()
                || !self.wallpaper_scroll.is_idle()
                || !self.wp_menu_presence.is_idle()
                || !self.cc_scroll.is_idle()
                || !self.cc_sidebar_scroll.is_idle()
                || !self.cc_popup_presence.is_idle()
                || !self.vm_hub_scroll.is_idle()
                || !self.vm_hub_view.is_idle()
                || !self.theme_hub_scroll.is_idle()
                || !self.theme_hub_view.is_idle()
                || !self.keybinds_scroll.is_idle()
                || !self.calendar_scroll.is_idle()
                || !self.cal_month_view.is_idle()
                || !self.switcher_sel.is_idle()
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
            && self.toasts.values().any(|t| {
                !t.slide.is_idle()
                    || t.views.iter().any(|v| !v.top.is_idle())
                    || (!t.dragging && !t.swipe_x.is_idle())
            }))
            || self.toast_countdown_active
    }

    pub fn has_wallpaper_animations(&self) -> bool {
        self.is_wallpaper_animating()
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
            || self.has_dock_animations()
            || self.has_tooltip_animations()
            || self.has_tray_animations()
            || self.has_panel_animations()
            || self.has_osd_animations()
            || self.has_toast_animations()
            || self.has_wallpaper_animations()
            || self.has_lock_animations()
            || self.has_idle_grace_animations()
    }

    pub(crate) fn prepare_animation_frame(&mut self) -> bool {
        if !self.has_active_animations() {
            self.frame_origin = None;
            return false;
        }
        self.frame_origin.get_or_insert(self.last_tick);
        true
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.has_active_animations() {
            self.frame_origin = None;
            self.last_tick = now;
            return false;
        }
        let dt = now
            .saturating_duration_since(self.frame_origin.unwrap_or(self.last_tick))
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_tick = now;
        if self.polkit_spinner_started.is_some() {
            self.invalidate_panel_cache();
        }

        self.panel_presence.advance(dt);
        match self.panel_phase {
            PanelPhase::Opening => {
                if self.panel_presence.is_idle()
                    || (self.panel_presence.value() >= 0.998
                        && self.panel_presence.velocity().abs() < 0.05)
                {
                    self.panel_presence.snap(1.0);
                    self.panel_phase = PanelPhase::Open;
                    self.panel_enter_offset = (0.0, 0.0);
                    self.panel_cached = None;
                    self.panel_cached_spec = None;
                }
            }
            PanelPhase::Closing => {
                if self.panel_presence.is_idle() || self.panel_presence.value() <= 0.015 {
                    self.panel_presence.snap(0.0);
                    self.panel_phase = PanelPhase::Idle;
                    self.panel_center_xy = None;
                    self.closing_panel = None;
                    self.closing_panel_id = None;
                }
            }
            PanelPhase::Idle | PanelPhase::Open => {}
        }

        self.panel_hover_x.advance(dt);
        self.panel_hover_y.advance(dt);
        self.panel_hover_w.advance(dt);
        self.panel_hover_h.advance(dt);
        self.panel_hover_alpha.advance(dt);
        if self.panel_hover_id.is_none()
            && self.panel_hover_alpha.is_idle()
            && self.panel_hover_alpha.value() <= 0.005
        {
            self.panel_hover_x.snap(self.panel_hover_x.target());
            self.panel_hover_y.snap(self.panel_hover_y.target());
            self.panel_hover_w.snap(self.panel_hover_w.target());
            self.panel_hover_h.snap(self.panel_hover_h.target());
        }
        self.panel_press.advance(dt);

        if let Some(ref mut handoff) = self.handoff_closing {
            handoff.spring.advance(dt);
            if handoff.spring.is_idle() || handoff.spring.value() <= 0.015 {
                self.handoff_closing = None;
            }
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
        if !self.hover_active && self.hover_alpha.is_idle() && self.hover_alpha.value() <= 0.005 {
            self.hover_x.snap(self.hover_x.target());
            self.hover_y.snap(self.hover_y.target());
            self.hover_w.snap(self.hover_w.target());
            self.hover_h.snap(self.hover_h.target());
        }
        self.bar_press.advance(dt);
        self.bar_accordion.advance(dt);
        self.bar_groups.retain(|_, groups| {
            groups.retain_mut(|(_, spring)| {
                spring.advance(dt);
                spring.target() > 0.0 || !spring.is_idle()
            });
            !groups.is_empty()
        });

        self.dock_tracks.retain_mut(|track| {
            track.strength.advance(dt);
            track.pointer.advance(dt);
            track.strength.target() != 0.0 || !track.strength.is_idle() || !track.pointer.is_idle()
        });

        self.tooltip_presence.advance(dt);
        if self.tooltip_active {
            self.tooltip_ax.advance(dt);
            self.tooltip_ay.advance(dt);
            self.tooltip_aw.advance(dt);
            self.tooltip_ah.advance(dt);
        }
        if !self.tooltip_active
            && (self.tooltip_presence.is_idle() || self.tooltip_presence.value() <= 0.015)
        {
            self.tooltip_presence.snap(0.0);
            self.tooltip_meta = None;
            self.tooltip_ax.snap(self.tooltip_ax.target());
            self.tooltip_ay.snap(self.tooltip_ay.target());
            self.tooltip_aw.snap(self.tooltip_aw.target());
            self.tooltip_ah.snap(self.tooltip_ah.target());
        }

        self.tray_presence.advance(dt);
        if self.tray_exiting
            && (self.tray_presence.is_idle() || self.tray_presence.value() <= 0.015)
        {
            self.tray_exiting = false;
            self.tray_presence.snap(0.0);
            self.tray_last_frame = None;
            self.tray_last_spec = None;
        }
        for sub in &mut self.tray_submenu_springs {
            sub.advance(dt);
        }
        for track in &mut self.tray_hovers {
            track.y.advance(dt);
            track.h.advance(dt);
            track.alpha.advance(dt);
            if !track.active && track.alpha.is_idle() && track.alpha.value() <= 0.005 {
                track.y.snap(track.y.target());
                track.h.snap(track.h.target());
            }
        }
        for track in &mut self.tray_scrolls {
            track.spring.advance(dt);
        }

        self.osd_presence.advance(dt);
        self.osd_level.advance(dt);
        if self.osd_presence.is_idle() {
            self.osd_opacity_anchor = None;
        }
        if !self.osd_active_last && self.osd_presence.value() <= 0.015 {
            self.osd_opacity_anchor = None;
            self.osd_presence.snap(0.0);
            self.osd_last_frame = None;
            self.osd_last_spec = None;
        }

        for track in self.toasts.values_mut() {
            track.slide.advance(dt);
            for view in &mut track.views {
                view.top.advance(dt);
            }
            if !track.dragging {
                track.swipe_x.advance(dt);
            }
        }
        self.toasts
            .retain(|_, track| !(track.exiting && track.slide.value() <= 0.015));

        self.launcher_sel.advance(dt);
        self.launcher_scroll.advance(dt);
        self.launcher_ctx_presence.advance(dt);
        self.clipboard_scroll.advance(dt);
        self.settings_scroll.advance(dt);
        self.settings_sidebar_scroll.advance(dt);
        self.settings_tab_y.advance(dt);
        self.settings_view_progress.advance(dt);
        self.settings_menu_presence.advance(dt);
        if !self.settings_menu_active && self.settings_menu_presence.value() <= 0.015 {
            self.settings_menu_presence.snap(0.0);
        }
        self.wallpaper_scroll.advance(dt);
        self.wp_menu_presence.advance(dt);
        self.cc_scroll.advance(dt);
        self.cc_sidebar_scroll.advance(dt);
        self.cc_popup_presence.advance(dt);
        self.vm_hub_scroll.advance(dt);
        self.vm_hub_view.advance(dt);
        self.theme_hub_scroll.advance(dt);
        self.theme_hub_view.advance(dt);
        self.keybinds_scroll.advance(dt);
        self.calendar_scroll.advance(dt);
        self.cal_month_view.advance(dt);
        self.switcher_sel.advance(dt);

        self.cc_tab_index.advance(dt);
        if self.cc_tab_animating {
            let dur = 240.0 / self.speed;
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

        self.wp_tracks.retain(|_, track| track.progress(now) < 1.0);
        if self.lock_animating {
            let dur = 380.0 / self.speed;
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
        self.frame_origin = self.has_active_animations().then_some(now);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_spec(id: &str, anchor: Anchor, w: u32, h: u32) -> SurfaceSpec {
        SurfaceSpec {
            id: id.to_owned(),
            namespace: id.to_owned(),
            role: kaze_shell_wayland::layer_spec::LayerRole::Overlay,
            anchor,
            width: w,
            height: h,
            exclusive_zone: -1,
            margins: (12, 12, 12, 12),
            keyboard_mode: KeyboardMode::OnDemand,
            input_rect: None,
        }
    }

    fn dummy_scene(w: u32, h: u32) -> Scene {
        let mut s = Scene::new(w, h);
        s.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
            color: kaze_render::Color::rgba(30, 30, 40, 255),
        });
        s
    }

    #[test]
    fn dock_motion_keeps_crossing_outputs_on_one_clock() {
        for hz in [60, 120, 144] {
            let mut m = ShellMotion::new();
            m.enable_live(1.0);
            m.notify_dock_hover_for_output(Some("A"), Some(123.0));
            let t = m.last_tick;
            for i in 1..=90 {
                m.tick(t + Duration::from_millis(16 * i));
            }
            assert_eq!(m.dock_motion_for_output(Some("A")), (Some(123.0), 1.0));
            assert_eq!(m.dock_motion_for_output(Some("B")), (None, 0.0));
            m.notify_dock_hover_for_output(Some("A"), None);
            m.notify_dock_hover_for_output(Some("B"), Some(255.0));
            let t = m.last_tick;
            assert!(m.prepare_animation_frame());
            m.tick(t + Duration::from_nanos(1_000_000_000 / hz));
            let a = m.dock_motion_for_output(Some("A"));
            let b = m.dock_motion_for_output(Some("B"));
            assert_eq!(a.0, Some(123.0));
            assert_eq!(b.0, Some(255.0));
            assert!(a.1 < 1.0 && b.1 > 0.0 && a.1 > b.1);
            m.notify_dock_hover_for_output(Some("B"), None);
            m.notify_dock_hover_for_output(Some("A"), Some(123.0));
            assert_eq!(m.dock_motion_for_output(Some("A")), a);
            m.sync_config(true, 1.0, true);
            assert!(!m.has_dock_animations());
            m.notify_dock_hover_for_output(Some("A"), None);
            m.sync_config(true, 1.0, false);
            assert!(m.dock_tracks.is_empty());
        }
    }

    #[test]
    fn dock_retargets_do_not_shorten_frames_for_other_springs() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.notify_dock_hover(Some(240.0));
        motion.sync_osd(true, 0.0);
        motion.sync_osd(true, 1.0);
        motion.sync_clipboard_scroll(240.0);
        let start = motion.last_tick;
        let mut expected = motion.dock_tracks[0].strength;
        for i in 1..=30 {
            let frame = start + Duration::from_millis(i * 16);
            if i > 1 {
                let x = if i <= 10 { 240.0 } else { 240.0 + i as f32 };
                motion.notify_dock_hover(Some(x));
                motion.last_tick = frame - Duration::from_micros(500);
            }
            motion.tick(frame);
            expected.advance(0.016);
            assert_eq!(motion.dock_tracks[0].strength.value(), expected.value());
        }
        assert_eq!(motion.dock_motion().1, 1.0);
        assert_eq!(motion.osd_level.value(), 1.0);
        assert_eq!(motion.clipboard_scroll.value(), 240.0);
    }

    #[test]
    fn motion_clock_rearms_after_cancel_and_reduced_motion() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        let start = motion.last_tick;
        motion.sync_toast_countdown(true);
        assert!(motion.tick(start + Duration::from_millis(16)));
        motion.sync_toast_countdown(false);
        assert!(!motion.prepare_animation_frame());
        for n in 1..=2 {
            motion.notify_dock_hover(Some(240.0));
            let wake = start + Duration::from_secs(n);
            motion.last_tick = wake;
            let mut expected = motion.dock_tracks[0].strength;
            expected.advance(0.008);
            assert!(motion.prepare_animation_frame());
            motion.notify_dock_hover(Some(260.0));
            motion.last_tick = wake + Duration::from_millis(7);
            assert!(motion.tick(wake + Duration::from_millis(8)));
            assert_eq!(motion.dock_tracks[0].strength.value(), expected.value());
            motion.notify_dock_hover(None);
            motion.sync_config(true, 1.0, true);
            assert!(!motion.has_active_animations());
            motion.sync_config(true, 1.0, false);
        }
    }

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
        let mut prev_p = 0.0_f32;
        for _ in 0..120 {
            t += std::time::Duration::from_millis(16);
            motion.tick(t);
            let p = motion.bar_motion().workspace_progress;
            assert!(
                p >= prev_p - 0.0001 && p <= 1.0001,
                "non-monotonic workspace_progress: {prev_p} -> {p}"
            );
            prev_p = p;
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
        motion.notify_dock_hover(Some(100.0));
        motion.sync_tooltip(Some((
            "Tip",
            Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 20.0,
            },
            "top",
            false,
            None,
        )));
        let _ = motion.sync_settings_motion(3, 120.0, 1, 1, true, 50.0, 20.0);
        let _ = motion.sync_vm_hub(1, 40.0);
        let _ = motion.sync_theme_hub(1, 40.0);
        let _ = motion.sync_calendar(2026, 2, 10.0);
        assert!(!motion.has_active_animations());
        assert_eq!(motion.bar_motion().prev_workspace, None);
    }

    #[test]
    fn cached_panel_matches_live_scene_across_output_scales() {
        let mut motion = ShellMotion::new();
        motion.enable_live(2.0);
        let panel = PanelId::ControlCenter;
        let mut spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::RIGHT, 101, 83);
        let mut live = dummy_scene(spec.width, spec.height);
        motion.notify_panel_change(Some(&panel), None, None);
        motion.panel_presence.snap(0.75);
        motion.apply_panel_transition(&panel, &mut spec, &mut live);
        let (_, cached) = motion.opening_panel_surface(&panel).expect("opening panel");
        let transition = live.transition.as_mut().expect("panel transition");
        assert!(transition.cached_frame.take().is_some());
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let renderer = SoftwareRenderer::new(scale);
            let reference = renderer.render(&live, None).expect("live scene");
            let actual = renderer.render(&cached, None).expect("cached scene");
            assert!(reference.pixel(50, 40).expect("inside panel").alpha() > 0);
            assert!(actual.data() == reference.data(), "panel at scale {scale}");
        }
    }

    #[test]
    fn toast_mirrors_drop_unseen_views_and_old_exit_sources() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.set_gpu_transitions(true);
        motion.sync_config(true, 1.0, false);
        for n in 0..16 {
            let second = format!("B{n}");
            for output in ["A", second.as_str()] {
                let spec = dummy_spec(&format!("kaze-toast:{output}"), Anchor::RIGHT, 80, 40);
                let mut scene = dummy_scene(80, 40);
                motion.animate_toast_for_output(101, Some(output), 12, &spec, &mut scene);
            }
            motion.collect_exiting_toasts(&HashSet::from([101]), &mut Vec::new());
            let views = &motion.toasts[&101].views;
            assert_eq!(views.len(), 2);
            assert!(views.capacity() <= 4);
            assert!(views.iter().any(|v| v.output.as_ref() == Some(&second)));
        }
        let mut spec = dummy_spec("kaze-toast", Anchor::RIGHT, 80, 40);
        motion.animate_toast(101, 12, &mut spec, &mut dummy_scene(80, 40));
        motion.collect_exiting_toasts(&HashSet::from([101]), &mut Vec::new());
        assert_eq!(motion.toasts[&101].views.len(), 1);
        assert_eq!(motion.toasts[&101].views[0].output, None);
    }

    #[test]
    fn toast_reenable_keeps_visible_ids_and_reduced_motion_reflow_settled() {
        for gpu in [false, true] {
            let mut motion = ShellMotion::new();
            motion.enable_live(1.0);
            motion.set_gpu_transitions(gpu);
            let mut spec = dummy_spec("kaze-toast", Anchor::RIGHT, 80, 40);
            let scene = dummy_scene(80, 40);
            motion.animate_toast(1, 64, &mut spec, &mut scene.clone());
            motion.sync_config(false, 1.0, true);
            for (id, top) in [(1, 194), (2, 64)] {
                let mut reduced = scene.clone();
                motion.animate_toast(id, top, &mut spec, &mut reduced);
                assert!(reduced.transition.is_none());
            }
            motion.collect_exiting_toasts(&HashSet::from([1, 2]), &mut Vec::new());
            motion.sync_config(true, 1.0, false);
            for (id, top) in [(1, 194), (2, 64)] {
                let mut shown = scene.clone();
                motion.animate_toast(id, top, &mut spec, &mut shown);
                assert!(shown.transition.is_none());
                assert_eq!(motion.toast_vertical_offset(id, top), 0.0);
            }
            assert!(!motion.has_toast_animations());
            let mut fresh = scene.clone();
            motion.animate_toast(3, 324, &mut spec, &mut fresh);
            assert!(fresh.transition.is_some());
        }
    }

    #[test]
    fn toast_idle_wake_starts_at_entry_without_shortening_active_frames() {
        for hz in [60.0, 120.0, 144.0] {
            let mut motion = ShellMotion::new();
            motion.enable_live(1.0);
            motion.sync_config(true, 1.0, false);
            let mut spec = dummy_spec("kaze-toast", Anchor::RIGHT, 80, 40);
            let scene = dummy_scene(80, 40);
            motion.last_tick = Instant::now() - Duration::from_millis(130);
            assert!(!motion.prepare_animation_frame());
            let start = Instant::now();
            motion.animate_toast(1, 64, &mut spec, &mut scene.clone());
            assert!(motion.prepare_animation_frame());
            let origin = motion.frame_origin.expect("toast wake");
            assert!(origin >= start);
            let dt = Duration::from_secs_f64(1.0 / hz);
            motion.tick(origin + dt);
            let progress = motion.toast_in_surface_progress(1).0;
            assert!(progress > 0.0 && progress < 0.1);
            motion.animate_toast(1, 64, &mut spec, &mut scene.clone());
            motion.animate_toast(2, 194, &mut spec, &mut scene.clone());
            assert_eq!(motion.frame_origin, Some(origin + dt));
            assert_eq!(motion.last_tick, origin + dt);
            motion.tick(origin + dt + dt);
            assert!(motion.toast_in_surface_progress(1).0 > progress);
        }
    }

    #[test]
    fn toast_exit_preserves_latest_settled_pixels_across_cache_modes() {
        use kaze_shell_panels::parity_extras::{render_toast_parity, ExtraStyle, ToastState};
        let toast = |summary: &str, progress| {
            render_toast_parity(
                &kaze_ui::Palette::dark_default(),
                &ExtraStyle::default(),
                &ToastState {
                    summary,
                    timeout_fraction: Some(progress),
                    ..Default::default()
                },
            )
            .0
        };
        for gpu in [false, true] {
            for (summary, progress) in [("Finished", 0.9), ("Building", 0.1), ("Building", 0.9)] {
                let mut motion = ShellMotion::new();
                motion.enable_live(1.0);
                motion.sync_config(true, 1.0, false);
                motion.set_gpu_transitions(gpu);
                let mut first = toast("Building", 0.9);
                let mut spec = dummy_spec("kaze-toast", Anchor::RIGHT, first.width, first.height);
                motion.animate_toast(41, 28, &mut spec, &mut first);
                let mut t = Instant::now();
                for _ in 0..90 {
                    t += Duration::from_millis(16);
                    motion.tick(t);
                }
                assert!(!motion.has_toast_animations());
                let mut last = toast(summary, progress);
                motion.animate_toast(41, 28, &mut spec, &mut last);
                assert!(last.transition.is_none());
                let mut exiting = Vec::new();
                motion.collect_exiting_toasts(&HashSet::new(), &mut exiting);
                let (spec, scene) = exiting.first().expect("toast exit");
                assert_eq!(spec.input_rect, Some((0, 0, 0, 0)));
                let tr = scene.transition.as_ref().expect("transition");
                assert_eq!(tr.opacity, 1.0);
                assert_eq!(tr.cached_frame.is_some(), !gpu);
                for scale in [1.0, 1.25] {
                    let renderer = SoftwareRenderer::new(scale);
                    let expected = renderer.render(&last, None).expect("latest toast");
                    let actual = renderer.render(scene, None).expect("exit frame");
                    assert!(
                        actual.data() == expected.data(),
                        "gpu={gpu} scale={scale} {summary} progress={progress}"
                    );
                }
            }
        }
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
        motion.begin_wallpaper_transition(
            "A",
            Some("/a.png"),
            None,
            &prev,
            &WallpaperConfig::default(),
        );
        motion.begin_wallpaper_transition(
            "A",
            Some("/b.png"),
            Some(&prev),
            &next,
            &WallpaperConfig::default(),
        );
        let scene = motion
            .wallpaper_transition_scene("A", motion.wp_paths.get("A").map(String::as_str), 100, 60)
            .expect("gpu wallpaper transition");
        let tr = scene.transition.as_ref().expect("transition");
        assert!(tr.cached_frame.is_none());
        assert!(tr.crossfade_from.is_none());
        assert!(tr.shm_handoff.upgrade().is_none());
        assert!(tr.crossfade_from_scene.is_some());
        assert!(!scene.commands.is_empty());

        let mut cc_spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::RIGHT, 420, 560);
        let mut cc_scene = dummy_scene(420, 560);
        motion.notify_panel_change(Some(&PanelId::ControlCenter), None, None);
        motion.apply_panel_transition(&PanelId::ControlCenter, &mut cc_spec, &mut cc_scene);
        let tr_panel = cc_scene.transition.as_ref().expect("panel transition");
        assert!(tr_panel.cached_frame.is_none());
        assert!(tr_panel.scale_x <= 1.0 && tr_panel.scale_y <= 1.0);
    }

    #[test]
    fn panel_switch_never_resurrects_an_unpainted_panel() {
        for gpu in [false, true] {
            let mut m = ShellMotion::new();
            m.enable_live(1.0);
            m.set_gpu_transitions(gpu);
            let mut spec = dummy_spec("kaze-panel", Anchor::TOP, 180, 96);
            let mut scene = dummy_scene(180, 96);
            m.notify_panel_change(Some(&PanelId::Calendar), None, None);
            m.apply_panel_transition(&PanelId::Calendar, &mut spec, &mut scene);
            assert!(scene.transition.as_ref().expect("start").opacity < 0.001);
            m.notify_panel_change(Some(&PanelId::Launcher), Some(spec), Some(&scene));
            assert!(m.handoff_closing_panel_surface().is_none());
            assert!(m.is_panel_opening());
        }
    }

    #[test]
    fn panel_handoff_preserves_low_progress_and_closing_velocity() {
        for gpu in [false, true] {
            for closing in [true, false] {
                let mut m = ShellMotion::new();
                m.enable_live(1.0);
                m.set_gpu_transitions(gpu);
                let spec = dummy_spec("kaze-panel", Anchor::TOP, 180, 96);
                let scene = dummy_scene(180, 96);
                m.notify_panel_change(Some(&PanelId::Calendar), None, None);
                if closing {
                    m.panel_presence.snap(1.0);
                    m.notify_panel_change(None, Some(spec.clone()), Some(&scene));
                    for _ in 0..40 {
                        m.tick(m.last_tick + Duration::from_millis(16));
                        if m.panel_presence.value() < 0.05 {
                            break;
                        }
                    }
                } else {
                    m.tick(m.last_tick + Duration::from_millis(16));
                }
                let previous = m.panel_presence;
                assert!((0.015..0.05).contains(&previous.value()));
                m.notify_panel_change(Some(&PanelId::Launcher), Some(spec), Some(&scene));
                let handoff = &m.handoff_closing.as_ref().expect("handoff").spring;
                assert_eq!(handoff.value(), previous.value());
                assert_eq!(handoff.velocity(), previous.velocity().min(0.0));
                assert_eq!(handoff.target(), 0.0);
            }
        }
    }

    #[test]
    fn closed_panel_cannot_restore_an_older_handoff() {
        for gpu in [false, true] {
            for started in [false, true] {
                let mut m = ShellMotion::new();
                m.enable_live(1.0);
                m.set_gpu_transitions(gpu);
                m.sync_config(true, 1.0, true);
                m.notify_panel_change(Some(&PanelId::Calendar), None, None);
                m.sync_config(true, 1.0, false);
                m.notify_panel_change(
                    Some(&PanelId::Launcher),
                    Some(dummy_spec("kaze-panel", Anchor::TOP, 120, 80)),
                    Some(&dummy_scene(120, 80)),
                );
                assert!(m.handoff_closing_panel_surface().is_some());
                let mut spec = dummy_spec("kaze-panel", Anchor::TOP, 180, 96);
                let mut scene = dummy_scene(180, 96);
                m.apply_panel_transition(&PanelId::Launcher, &mut spec, &mut scene);
                if started {
                    m.tick(m.last_tick + Duration::from_millis(50));
                }
                m.notify_panel_change(None, Some(spec), Some(&scene));
                let next = if started {
                    let (exit, _) = m.closing_panel_surface().expect("launcher exit");
                    assert_eq!(exit.width, 180);
                    PanelId::Launcher
                } else {
                    assert!(m.closing_panel_surface().is_none());
                    assert!(!m.prepare_animation_frame());
                    PanelId::Clipboard
                };
                let progress = m.panel_presence.value();
                m.notify_panel_change(Some(&next), None, None);
                assert!(m.handoff_closing_panel_surface().is_none());
                assert_eq!(m.panel_presence.value(), progress);
            }
        }
    }

    #[test]
    fn panel_interruption_handoff_and_zero_clip_all_anchors() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.set_gpu_transitions(true);

        let cc_spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::RIGHT, 420, 560);
        let cc_scene = dummy_scene(420, 560);
        motion.notify_panel_change(Some(&PanelId::ControlCenter), None, None);
        let mut t = Instant::now();
        for _ in 0..4 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(motion.has_panel_animations());

        let mut closing_probe = dummy_spec("kaze-panel", Anchor::TOP | Anchor::RIGHT, 420, 560);
        let mut closing_scene = dummy_scene(420, 560);
        motion.apply_panel_transition(
            &PanelId::ControlCenter,
            &mut closing_probe,
            &mut closing_scene,
        );
        let mid_open_p = motion.panel_presence.value();
        assert!(mid_open_p > 0.05 && mid_open_p < 0.99);

        motion.notify_panel_change(
            Some(&PanelId::Launcher),
            Some(cc_spec.clone()),
            Some(&cc_scene),
        );
        let (handoff_spec, handoff_scene) = motion
            .handoff_closing_panel_surface()
            .expect("panel-to-panel handoff emits closing layer");
        assert_eq!(handoff_spec.id, "kaze-panel-closing");
        assert_eq!(handoff_spec.keyboard_mode, KeyboardMode::None);
        assert_eq!(handoff_spec.input_rect, Some((0, 0, 0, 0)));
        assert!(handoff_scene.transition.is_some());

        for _ in 0..3 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        motion.notify_panel_change(None, Some(cc_spec), Some(&cc_scene));
        t += Duration::from_millis(16);
        motion.tick(t);
        let mid_close_p = motion.panel_presence.value();
        assert!(mid_close_p > 0.015);
        motion.notify_panel_change(None, None, None);

        for _ in 0..90 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_active_animations());
        assert!(motion.handoff_closing_panel_surface().is_none());
        assert!(motion.closing_panel_surface().is_none());

        for anchor in [
            Anchor::TOP,
            Anchor::BOTTOM,
            Anchor::LEFT,
            Anchor::RIGHT,
            Anchor::TOP | Anchor::LEFT,
            Anchor::BOTTOM | Anchor::RIGHT,
            Anchor::empty(),
        ] {
            let spec = dummy_spec("test", anchor, 320, 120);
            for i in 0..=10 {
                let p = i as f32 / 10.0;
                let tr = panel_surface_transform(
                    &spec,
                    (Some(80.0), Some(60.0)),
                    p,
                    false,
                    (0.0, 0.0),
                    "top",
                    16.0,
                    ColorF::rgba(0.6, 0.6, 0.65, 0.45),
                    ColorF::rgba(0.5, 0.65, 0.95, 0.85),
                );
                assert!(tr.scale_x <= 1.0 && tr.scale_x >= 0.80);
                assert!(tr.scale_y <= 1.0 && tr.scale_y >= 0.80);
                let toast_tr = anchor_toast_transform(&spec, p, 0.0, 0.0, 0.0, 0.0, false);
                assert!(toast_tr.scale_x <= 1.0 && toast_tr.scale_y <= 1.0);
                let osd_tr = anchor_osd_transform(&spec, p, osd_phase_opacity(p, false));
                assert!(osd_tr.scale_x <= 1.0 && osd_tr.scale_y <= 1.0);
            }
        }
    }

    #[test]
    fn vm_tab_switch_resets_only_the_scroll_spring() {
        for scale in [1.0, 1.5] {
            let mut motion = ShellMotion::new();
            motion.enable_live(scale);
            motion.sync_config(true, 1.0, false);
            let _ = motion.sync_vm_hub(0, 0.0);
            assert_eq!(motion.sync_vm_hub(0, 2400.0).2, 0.0);
            motion.tick(Instant::now() + Duration::from_millis(16));
            let offset = motion.sync_vm_hub(0, 2400.0).2;
            assert!(offset > 0.0 && offset < 2400.0);
            let (x, fade, offset) = motion.sync_vm_hub(1, 0.0);
            assert!(x > 0.0 && fade > 0.0);
            assert_eq!(offset, 0.0);
            assert_eq!(motion.sync_vm_hub(1, 120.0).2, 0.0);
            let (x, fade, offset) = motion.sync_vm_hub(0, 56.0);
            assert!(x < 0.0 && fade > 0.0);
            assert_eq!(offset, 56.0);
        }
    }

    #[test]
    fn theme_hub_tab_switch_keeps_slide_but_drops_old_scroll() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.0, false);
        let _ = motion.sync_theme_hub(0, 0.0);
        assert_eq!(motion.sync_theme_hub(0, 528.0).2, 0.0);
        motion.tick(Instant::now() + Duration::from_millis(16));
        let offset = motion.sync_theme_hub(0, 528.0).2;
        assert!(offset > 0.0 && offset < 528.0);
        let (x, fade, offset) = motion.sync_theme_hub(1, 0.0);
        assert!(x > 0.0 && fade > 0.0);
        assert_eq!(offset, 0.0);
        assert_eq!(motion.sync_theme_hub(1, 240.0).2, 0.0);
        let (x, fade, offset) = motion.sync_theme_hub(0, 56.0);
        assert!(x < 0.0 && fade > 0.0);
        assert_eq!(offset, 56.0);
        motion.sync_config(true, 1.0, true);
        assert_eq!(motion.sync_theme_hub(1, 120.0), (0.0, 0.0, 120.0));
    }

    #[test]
    fn invalidated_tray_exit_retires_without_another_frame() {
        for gpu in [false, true] {
            for switch_backend in [false, true] {
                let mut m = ShellMotion::new();
                m.enable_live(1.0);
                m.set_gpu_transitions(gpu);
                let spec = dummy_spec("kaze-tray-menu", Anchor::TOP | Anchor::LEFT, 220, 128);
                m.sync_tray_menu(Some("A"), "top", 0);
                m.apply_tray_menu_transition(&spec, &mut dummy_scene(220, 128));
                m.tick(m.last_tick + Duration::from_millis(32));
                m.sync_tray_menu(None, "top", 0);
                assert!(m.exiting_tray_menu_surface().is_some());
                assert!(m.prepare_animation_frame());
                if switch_backend {
                    m.set_gpu_transitions(!gpu);
                } else {
                    m.set_scale(2.0);
                }
                m.sync_tray_menu(None, "top", 0);
                assert!(m.exiting_tray_menu_surface().is_none());
                assert!(!m.prepare_animation_frame());
                m.sync_tray_menu(Some("B"), "top", 0);
                m.apply_tray_menu_transition(&spec, &mut dummy_scene(220, 128));
                m.tick(m.last_tick + Duration::from_millis(32));
                m.sync_tray_menu(None, "top", 0);
                assert!(m.exiting_tray_menu_surface().is_some());
            }
        }
    }

    #[test]
    fn tray_reenable_requires_a_fresh_frame_before_exit() {
        for gpu in [false, true] {
            for key in ["A", "B"] {
                let mut m = ShellMotion::new();
                m.enable_live(1.0);
                m.set_gpu_transitions(gpu);
                let spec = dummy_spec("kaze-tray-menu", Anchor::TOP | Anchor::LEFT, 220, 128);
                m.sync_tray_menu(Some("A"), "top", 0);
                m.apply_tray_menu_transition(&spec, &mut dummy_scene(220, 128));
                assert!(m.tray_last_frame.is_some());
                m.sync_config(false, 1.0, true);
                m.sync_tray_menu(Some(key), "top", 0);
                let mut next = spec.clone();
                next.margins.3 = 1290;
                assert_eq!(m.sync_tray_scroll(0, 210.), 210.);
                m.apply_tray_menu_transition(&next, &mut dummy_scene(220, 128));
                m.sync_config(true, 1.0, false);
                assert_eq!(m.rendered_tray_scroll(key, 0), Some(210.));
                m.clear_tray_scrolls_from(0);
                m.sync_tray_menu(None, "top", 0);
                assert!(m.exiting_tray_menu_surface().is_none());
                assert!(!m.prepare_animation_frame());
                m.sync_config(false, 1.0, true);
                m.sync_tray_menu(Some(key), "top", 0);
                m.sync_config(true, 1.0, false);
                m.sync_tray_menu(Some(key), "top", 0);
                m.apply_tray_menu_transition(&next, &mut dummy_scene(220, 128));
                m.sync_tray_menu(None, "top", 0);
                let (exit, _) = m.exiting_tray_menu_surface().expect("fresh menu exits");
                assert_eq!(exit.margins, next.margins);
                assert_eq!(exit.input_rect, Some((0, 0, 0, 0)));
                assert_eq!(exit.keyboard_mode, KeyboardMode::None);
            }
        }
    }

    #[test]
    fn switcher_strip_wrap_matches_one_interior_step() {
        for hz in [60, 120, 144] {
            for (start, end, ordinary_start, ordinary_end) in [(7, 0, 2, 3), (0, 7, 3, 2)] {
                let mut wrap = ShellMotion::new();
                let mut ordinary = ShellMotion::new();
                wrap.enable_live(1.0);
                ordinary.enable_live(1.0);
                assert_eq!(wrap.sync_switcher_selection(start, Some(8)), None);
                assert_eq!(ordinary.sync_switcher(ordinary_start), None);
                let _ = wrap.sync_switcher_selection(end, Some(8));
                let _ = ordinary.sync_switcher(ordinary_end);
                let (ta, tb) = (wrap.last_tick, ordinary.last_tick);
                for i in 1..=hz {
                    let dt = Duration::from_nanos(i * 1_000_000_000 / hz);
                    wrap.tick(ta + dt);
                    ordinary.tick(tb + dt);
                    let a = wrap
                        .sync_switcher_selection(end, Some(8))
                        .unwrap_or(end as f32);
                    let b = ordinary
                        .sync_switcher(ordinary_end)
                        .unwrap_or(ordinary_end as f32);
                    assert!(((end as f32 - a) - (ordinary_end as f32 - b)).abs() < 0.001);
                }
                assert!(!wrap.has_panel_animations());
            }
        }
    }

    #[test]
    fn switcher_strip_reverses_without_losing_velocity_and_resets_on_resize() {
        let mut m = ShellMotion::new();
        m.enable_live(1.0);
        let ring = Some(8);
        assert_eq!(m.sync_switcher_selection(7, ring), None);
        assert_eq!(m.sync_switcher_selection(0, ring), Some(-1.0));
        assert!(m.prepare_animation_frame());
        let start = m.last_tick;
        assert_eq!(m.sync_switcher_selection(7, ring), None);
        assert_eq!(m.sync_switcher_selection(0, ring), Some(-1.0));
        m.tick(start + Duration::from_millis(13));
        let v = m.switcher_sel.velocity();
        assert!(v > 0.0);
        let x = m.switcher_sel.value();
        assert_eq!(m.sync_switcher_selection(7, ring), Some(x + 8.0));
        assert_eq!(m.switcher_sel.velocity(), v);
        assert_eq!(m.sync_switcher_selection(2, Some(3)), None);
        assert!(!m.prepare_animation_frame());
        assert!(m.sync_switcher_selection(0, Some(3)).is_some());
        m.sync_config(true, 1.0, true);
        assert_eq!(m.sync_switcher_selection(0, Some(3)), None);
        m.sync_config(true, 1.0, false);
        assert!(!m.prepare_animation_frame());
        assert_eq!(m.sync_switcher(2), None);
    }

    #[test]
    fn tooltip_tray_settings_vm_theme_cal_switcher_dock_settle_cleanly() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.set_gpu_transitions(true);

        let anchor = Rect {
            x: 100.0,
            y: 6.0,
            width: 32.0,
            height: 28.0,
        };
        let mut t = Instant::now();
        motion.sync_tooltip(Some(("Volume", anchor, "top", false, None)));
        assert!(motion.has_tooltip_animations());
        for _ in 0..3 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        motion.sync_tooltip(None);
        assert!(motion.active_tooltip_snapshot().is_some());

        motion.sync_tray_menu(Some("nm-applet"), "top", 1);
        let tray_spec = dummy_spec("kaze-tray-menu", Anchor::TOP | Anchor::LEFT, 220, 180);
        let mut tray_scene = dummy_scene(220, 180);
        motion.apply_tray_menu_transition(&tray_spec, &mut tray_scene);
        assert!(tray_scene.transition.is_some());
        for _ in 0..3 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        motion.sync_tray_menu(None, "top", 0);
        let (exit_spec, _) = motion
            .exiting_tray_menu_surface()
            .expect("exiting tray layer");
        assert_eq!(exit_spec.id, "kaze-tray-menu-closing");
        assert_eq!(exit_spec.keyboard_mode, KeyboardMode::None);

        let _ = motion.sync_settings_motion(0, 0.0, 0, 0, false, 0.0, 0.0);
        let (ind, _, oy, fade, _, _, _) =
            motion.sync_settings_motion(4, 240.0, 0, 0, true, 120.0, 40.0);
        assert!(ind.is_some());
        assert!(oy.abs() > 0.1 || fade > 0.0);

        let _ = motion.sync_vm_hub(0, 0.0);
        let (vx, vf, _) = motion.sync_vm_hub(1, 50.0);
        assert!(vx.abs() > 0.1 && vf > 0.0);

        let _ = motion.sync_theme_hub(0, 0.0);
        let (tx, tf, _) = motion.sync_theme_hub(1, 50.0);
        assert!(tx.abs() > 0.1 && tf > 0.0);

        let _ = motion.sync_calendar(2026, 5, 0.0);
        let (cx, cf, _) = motion.sync_calendar(2026, 6, 30.0);
        assert!(cx.abs() > 0.1 && cf > 0.0);

        let _ = motion.sync_switcher(0);
        assert!(motion.sync_switcher(2).is_some());

        motion.notify_dock_hover(Some(240.0));
        assert!(motion.has_dock_animations());
        motion.notify_dock_hover(None);

        for _ in 0..120 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_active_animations());
        assert!(motion.active_tooltip_snapshot().is_none());
        assert!(motion.exiting_tray_menu_surface().is_none());
    }

    #[test]
    fn panel_handoff_computes_opposing_directional_offsets_and_settles() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.set_gpu_transitions(true);

        let left_spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::LEFT, 420, 520);
        let left_scene = dummy_scene(420, 520);
        motion.set_panel_target_center(Some((120.0, 200.0)));
        motion.notify_panel_change(Some(&PanelId::Launcher), None, None);

        let mut t = Instant::now();
        for _ in 0..5 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }

        motion.set_panel_target_center(Some((1200.0, 200.0)));
        motion.notify_panel_change(
            Some(&PanelId::ControlCenter),
            Some(left_spec),
            Some(&left_scene),
        );
        let mut right_spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::RIGHT, 420, 520);
        let mut right_scene = dummy_scene(420, 520);
        motion.apply_panel_transition(&PanelId::ControlCenter, &mut right_spec, &mut right_scene);
        let enter_tr = right_scene.transition.expect("entering transition");
        let (_, handoff_scene) = motion
            .handoff_closing_panel_surface()
            .expect("handoff closing scene");
        let handoff_tr = handoff_scene.transition.expect("handoff transition");

        assert!(enter_tr.translate_x < 0.0);
        assert!(handoff_tr.translate_x > 0.0);

        for _ in 0..120 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_panel_animations());
        assert!(motion.handoff_closing_panel_surface().is_none());
    }

    #[test]
    fn bar_hover_pill_stretches_in_flight_and_rebounds_on_press() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);

        let first = Rect {
            x: 100.0,
            y: 4.0,
            width: 36.0,
            height: 28.0,
        };
        let second = Rect {
            x: 340.0,
            y: 4.0,
            width: 48.0,
            height: 28.0,
        };
        motion.notify_bar_hover(Some(first));
        let mut t = Instant::now();
        for _ in 0..20 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }

        motion.notify_bar_hover(Some(second));
        t += Duration::from_millis(16);
        motion.tick(t);
        let flight = motion.bar_motion();
        assert!(flight.hover_stretch_x > 0.5);

        motion.notify_bar_press(true);
        for _ in 0..6 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        let pressed = motion.bar_motion();
        assert!(pressed.hover_scale < 0.99);

        motion.notify_bar_press(false);
        motion.notify_bar_hover(None);
        for _ in 0..120 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_bar_animations());
        assert!(motion.bar_motion().hover_pill.is_none());
    }

    #[test]
    fn tooltip_glides_between_adjacent_bar_anchors_and_settles() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);

        let first = Rect {
            x: 100.0,
            y: 4.0,
            width: 30.0,
            height: 28.0,
        };
        let second = Rect {
            x: 260.0,
            y: 4.0,
            width: 40.0,
            height: 28.0,
        };
        motion.sync_tooltip(Some(("Network", first, "top", false, None)));
        let mut t = Instant::now();
        for _ in 0..10 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        motion.sync_tooltip(Some(("Volume", second, "top", false, None)));
        t += Duration::from_millis(16);
        motion.tick(t);
        let mid = motion.active_tooltip_snapshot().expect("gliding tooltip");
        assert!(mid.anchor_rect.x > 100.0 && mid.anchor_rect.x < 260.0);

        for _ in 0..80 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        let settled = motion.active_tooltip_snapshot().expect("settled tooltip");
        assert!((settled.anchor_rect.x - 260.0).abs() < 0.2);

        motion.sync_tooltip(None);
        for _ in 0..80 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_tooltip_animations());
        assert!(motion.active_tooltip_snapshot().is_none());
    }

    #[test]
    fn tray_input_uses_last_built_pose_per_level_and_clears_at_rest() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.25);
        motion.set_gpu_transitions(true);
        motion.sync_tray_menu(Some("demo"), "top", 1);
        let spec = dummy_spec("kaze-tray-menu", Anchor::TOP, 220, 132);
        let mut scene = Scene::new(220, 132);
        motion.sync_tray_scroll(0, 0.0);
        motion.tray_presence.snap(0.5);
        motion.apply_tray_menu_transition(&spec, &mut scene);
        motion.record_tray_pose(0, &scene);
        motion.tray_presence.snap(1.0);
        let point = Point { x: 110.0, y: 32.4 };
        let second = motion.tray_source_point("demo", 0, point).expect("visible");
        assert!((second.y - 39.4 / 0.94).abs() < 0.001);
        assert_eq!(motion.tray_source_point("other", 0, point), Some(point));
        let edge = Point { x: 70.0, y: 0.4 };
        assert!(motion.tray_source_point("demo", 0, edge).is_some());
        assert!(motion
            .tray_source_point("demo", 0, Point { y: -0.4, ..edge })
            .is_none());
        motion.sync_tray_scroll(1, 0.0);
        motion.tray_submenu_springs[0].snap(0.5);
        let left = Point { x: 40.0, y: 37.0 };
        let right = Point { x: 180.0, y: 37.0 };
        for (flipped, shown, hidden) in [(false, left, right), (true, right, left)] {
            let mut sub = Scene::new(220, 132);
            motion.apply_tray_submenu_transition(0, flipped, &spec, &mut sub);
            motion.record_tray_pose(1, &sub);
            assert!(motion.tray_source_point("demo", 1, shown).expect("shown").y < 36.0);
            assert!(motion.tray_source_point("demo", 1, hidden).is_none());
            assert_eq!(motion.tray_source_point("demo", 0, point), Some(second));
        }
        motion.record_tray_pose(0, &Scene::new(220, 132));
        assert_eq!(motion.tray_source_point("demo", 0, point), Some(point));
        motion.sync_config(true, 1.0, true);
        assert_eq!(motion.tray_source_point("demo", 1, left), Some(left));
    }

    #[test]
    fn tray_hover_pill_glides_between_rows_and_clears_idle() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.sync_tray_menu(Some("item-1"), "top", 0);

        let _ = motion.sync_tray_hover(0, Some((10.0, 30.0)));
        let mut t = Instant::now();
        for _ in 0..10 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        let moved = motion.sync_tray_hover(0, Some((100.0, 30.0)));
        assert!(moved.is_some());
        t += Duration::from_millis(16);
        motion.tick(t);
        let mid = motion
            .sync_tray_hover(0, Some((100.0, 30.0)))
            .expect("mid hover band");
        assert!(mid.0 > 10.0 && mid.0 < 100.0);

        motion.sync_tray_menu(None, "top", 0);
        for _ in 0..100 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_tray_animations());
    }

    #[test]
    fn panel_hover_overlay_glides_reanchors_and_resets_on_panel_switch() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.notify_panel_change(Some(&PanelId::ControlCenter), None, None);

        let a = Rect {
            x: 16.0,
            y: 20.0,
            width: 140.0,
            height: 44.0,
        };
        let b = Rect {
            x: 16.0,
            y: 120.0,
            width: 140.0,
            height: 44.0,
        };
        motion.notify_panel_hover(Some(("tile-a", a)));
        let mut t = Instant::now();
        for _ in 0..8 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        motion.notify_panel_hover(Some(("tile-b", b)));
        t += Duration::from_millis(16);
        motion.tick(t);
        let (mid_rect, alpha, _) = motion.panel_hover_overlay().expect("gliding overlay");
        assert!(alpha > 0.2);
        assert!(mid_rect.y > 20.0 && mid_rect.y < 120.0);

        let scrolled_b = Rect {
            x: 16.0,
            y: 80.0,
            width: 140.0,
            height: 44.0,
        };
        motion.reanchor_panel_hover_rect(scrolled_b);
        let (reanchored, _, _) = motion.panel_hover_overlay().expect("reanchored overlay");
        assert!((reanchored.y - 80.0).abs() < 4.0);

        motion.notify_panel_change(Some(&PanelId::Launcher), None, None);
        assert!(motion.panel_hover_overlay().is_none());

        for _ in 0..120 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_panel_animations());
    }

    #[test]
    fn reduced_motion_snaps_all_caelestia_springs_immediately() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, true);

        motion.set_panel_target_center(Some((200.0, 100.0)));
        motion.notify_panel_change(Some(&PanelId::Launcher), None, None);
        motion.set_panel_target_center(Some((1000.0, 100.0)));
        motion.notify_panel_change(Some(&PanelId::ControlCenter), None, None);
        motion.notify_bar_hover(Some(Rect {
            x: 50.0,
            y: 4.0,
            width: 40.0,
            height: 28.0,
        }));
        motion.notify_bar_press(true);
        motion.notify_panel_hover(Some((
            "btn",
            Rect {
                x: 20.0,
                y: 20.0,
                width: 80.0,
                height: 36.0,
            },
        )));
        motion.notify_panel_press(true);
        let _ = motion.sync_tray_hover(0, Some((10.0, 30.0)));
        assert!(!motion.has_active_animations());
    }

    #[test]
    fn left_bar_panel_emits_water_droplet_mask_anchored_at_left_edge() {
        let spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::LEFT, 460, 540);
        let outline = ColorF::rgba(0.5, 0.5, 0.55, 0.5);
        let accent = ColorF::rgba(0.4, 0.7, 1.0, 0.9);
        let tr = panel_surface_transform(
            &spec,
            (Some(24.0), Some(280.0)),
            0.2,
            false,
            (0.0, 0.0),
            "left",
            16.0,
            outline,
            accent,
        );
        let mask = tr.clip_rect.expect("droplet clip rect while emerging");
        assert!(mask.x.abs() < 0.5);
        assert!(mask.width < spec.width as f32 * 0.6);
        assert!(mask.height < spec.height as f32 * 0.5);
        assert!(tr.clip_radii[1] > tr.clip_radii[0]);
        assert!(tr.scale_x <= 1.0 && tr.scale_y <= 1.0);
        assert!(tr.clip_border_color.is_some());

        let settled = panel_surface_transform(
            &spec,
            (Some(24.0), Some(280.0)),
            1.0,
            false,
            (0.0, 0.0),
            "left",
            16.0,
            outline,
            accent,
        );
        assert!(settled.clip_rect.is_none());
    }

    #[test]
    fn closing_panel_preserves_own_anchor_and_faster_springs_settle() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.6, false);
        motion.set_gpu_transitions(true);
        motion.set_panel_bar_theme(
            "left",
            16.0,
            ColorF::rgba(0.5, 0.5, 0.55, 0.5),
            ColorF::rgba(0.4, 0.7, 1.0, 0.9),
        );

        let mut spec = dummy_spec("kaze-panel", Anchor::TOP | Anchor::LEFT, 460, 540);
        spec.margins = (480, 0, 0, 48);
        let scene = dummy_scene(460, 540);

        motion.notify_panel_change(Some(&PanelId::Launcher), None, None);
        motion.set_panel_anchor_xy(Some(21.0), Some(840.0));

        let mut t = Instant::now();
        for _ in 0..13 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(motion.panel_presence.value() >= 0.90);

        motion.notify_panel_change(None, Some(spec), Some(&scene));
        motion.set_panel_anchor_xy(None, None);
        assert_eq!(motion.closing_anchor_xy, (Some(21.0), Some(840.0)));

        let (_, closing_scene) = motion.closing_panel_surface().expect("closing panel");
        let closing_tr = closing_scene.transition.expect("closing transition");
        assert!(closing_tr.pivot_y > 300.0);

        for _ in 0..80 {
            t += Duration::from_millis(16);
            motion.tick(t);
        }
        assert!(!motion.has_active_animations());
        assert!(motion.closing_panel_surface().is_none());
    }

    #[test]
    fn wallpaper_resize_preserves_the_clock_while_layers_load_in_turn() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        let config = WallpaperConfig {
            enabled: true,
            transition_on_startup: false,
            transitions: vec![WallpaperTransition::Wipe],
            transition_duration_ms: 1000.0,
            ..Default::default()
        };
        let original = dummy_scene(40, 24);
        motion.begin_wallpaper_transition("A", Some("old"), None, &original, &config);
        motion.begin_wallpaper_transition("A", Some("new"), Some(&original), &original, &config);
        let pick = motion.wp_tracks["A"].pick;
        motion.reset_wallpaper_batch(&[("A".into(), 0, 0, 72, 36)]);
        let refresh = |motion: &mut ShellMotion, ready: &str| {
            motion.wallpaper_resize_pending("A", Some("new"), (72, 36), |path| {
                (path == ready).then(|| dummy_scene(72, 36))
            })
        };
        assert!(refresh(&mut motion, "old"));
        assert!(motion
            .wallpaper_transition_scene("A", Some("new"), 72, 36)
            .is_none());
        assert!(!refresh(&mut motion, "new"));
        assert_eq!(motion.wp_tracks["A"].pick, pick);
        let tr = motion
            .wallpaper_transition_scene("A", Some("new"), 72, 36)
            .expect("resized transition")
            .transition
            .expect("wipe");
        let mask = tr.reveal.expect("retained wipe").thresholds;
        assert_eq!((mask.width, mask.height), (72, 36));
        assert!(tr.shm_handoff.upgrade().is_some());
        motion.tick(pick.start + Duration::from_millis(1000));
        assert!(!motion.has_wallpaper_animations());
    }

    #[test]
    fn wallpaper_retarget_keeps_last_shm_frame_until_next_paint() {
        use kaze_shell_wayland::shm_pool::ShmSlot;
        let mut motion = ShellMotion::new();
        motion.enable_live(2.0);
        let config = WallpaperConfig {
            enabled: true,
            transition_on_startup: false,
            transitions: vec![WallpaperTransition::Fade],
            transition_duration_ms: 1000.0,
            ..Default::default()
        };
        let a = dummy_scene(40, 24);
        let mut b = Scene::new(40, 24);
        b.push(kaze_render::RenderCommand::Rect {
            rect: RenderRect::new(0.0, 0.0, 40.0, 24.0),
            color: kaze_render::Color::rgba(230, 200, 170, 255),
        });
        motion.begin_wallpaper_transition("L", Some("A"), None, &a, &config);
        motion.begin_wallpaper_transition("L", Some("B"), Some(&a), &b, &config);
        let mut frame = motion
            .wallpaper_transition_scene("L", Some("B"), 40, 24)
            .expect("opening B");
        let tr = frame.transition.as_mut().expect("transition");
        tr.opacity = 0.25;
        let mut slot = ShmSlot::new(50, 30).expect("SHM slot");
        slot.render(&frame, 1.25).expect("in-flight frame");
        let expected = slot.read_bytes().expect("prior pixels");
        motion.begin_wallpaper_transition("L", Some("C"), Some(&b), &a, &config);
        motion.begin_wallpaper_transition("L", Some("D"), Some(&a), &b, &config);
        let mut handoff = motion
            .wallpaper_transition_scene("L", Some("D"), 40, 24)
            .expect("opening D");
        let tr = handoff.transition.as_mut().expect("transition");
        tr.opacity = 0.0;
        let last = tr.shm_handoff.clone();
        slot.render(&handoff, 1.25)
            .expect("first replacement frame");
        assert!(slot.read_bytes().expect("replacement pixels") == expected);
        motion.reset_wallpaper_batch(&[("L".into(), 0, 0, 80, 24)]);
        assert!(last.upgrade().is_none());
    }

    #[test]
    fn wallpaper_transition_animates_even_when_prev_scene_trimmed() {
        let mut motion = ShellMotion::new();
        motion.enable_live(1.0);
        motion.sync_config(true, 1.5, false);
        motion.set_gpu_transitions(true);
        let prev = dummy_scene(100, 60);
        let next = dummy_scene(100, 60);
        motion.begin_wallpaper_transition(
            "A",
            Some("/one.jpg"),
            None,
            &prev,
            &WallpaperConfig::default(),
        );
        motion.begin_wallpaper_transition(
            "A",
            Some("/two.jpg"),
            None,
            &next,
            &WallpaperConfig::default(),
        );
        assert!(motion.is_wallpaper_animating());
        let scene = motion
            .wallpaper_transition_scene("A", motion.wp_paths.get("A").map(String::as_str), 100, 60)
            .expect("animated wallpaper scene");
        let tr = scene.transition.expect("transition");
        assert!((tr.crossfade_alpha - 0.0).abs() < 1e-6);
        assert!(tr.crossfade_from_scene.is_none());
        assert!(tr.scale_x >= 1.0);
    }
}

#[cfg(test)]
mod wave2b {
    use super::*;
    #[test]
    fn wallpaper_batch_shares_pick_across_outputs_and_retires_disconnects() {
        let mut m = ShellMotion::new();
        m.enable_live(1.);
        m.set_gpu_transitions(true);
        let mut config = WallpaperConfig {
            enabled: true,
            transitions: vec![WallpaperTransition::Wipe],
            transition_on_startup: true,
            sync_transitions: true,
            edge_smoothness: 0.32,
            ..Default::default()
        };
        let scene = Scene::new(120, 64);
        for name in ["DP", "HDMI"] {
            m.begin_wallpaper_transition(name, Some(name), None, &scene, &config);
            let s = m
                .wallpaper_transition_scene(name, Some(name), 120, 64)
                .expect("startup");
            let reveal = s.transition.expect("transition").reveal.expect("wipe");
            assert_eq!(reveal.softness, 0.32);
        }
        assert_eq!(m.wp_tracks["DP"].pick, m.wp_tracks["HDMI"].pick);
        assert_eq!(m.wp_tracks["DP"].pick.kind, WallpaperTransition::Wipe);
        m.reset_wallpaper_batch(&[("DP".into(), 0, 0, 120, 64)]);
        assert!(!m.wp_paths.contains_key("HDMI") && !m.wp_tracks.contains_key("HDMI"));
        config.transitions = vec![WallpaperTransition::Fade, WallpaperTransition::Zoom];
        m.begin_wallpaper_transition("DP", Some("other"), Some(&scene), &scene, &config);
        assert!(config.transitions.contains(&m.wp_tracks["DP"].pick.kind));
        config.transitions.clear();
        m.begin_wallpaper_transition("DP", Some("third"), Some(&scene), &scene, &config);
        assert!(!m.has_wallpaper_animations());
    }
    #[test]
    fn wallpaper_uses_raw_duration_with_ui_disabled() {
        let mut m = ShellMotion::new();
        m.enable_live(1.);
        m.set_gpu_transitions(true);
        m.sync_config(false, 4., true);
        let config = WallpaperConfig {
            enabled: true,
            transition_on_startup: false,
            transition_duration_ms: 1500.,
            transitions: vec![WallpaperTransition::Fade],
            ..Default::default()
        };
        let scene = Scene::new(80, 64);
        m.begin_wallpaper_transition("A", Some("first"), None, &scene, &config);
        assert!(!m.has_wallpaper_animations());
        m.begin_wallpaper_transition("A", Some("next"), Some(&scene), &scene, &config);
        let start = m.wp_tracks["A"].pick.start;
        m.tick(start + Duration::from_millis(1499));
        assert!(m.has_wallpaper_animations());
        m.tick(start + Duration::from_millis(1500));
        assert!(!m.has_wallpaper_animations());
    }
    #[test]
    fn speed_uses_full_schema_range() {
        let mut m = ShellMotion::new();
        for (speed, expected) in [
            (0.01, 0.1),
            (0.15, 0.15),
            (3.9, 3.9),
            (5., 4.),
            (f32::NAN, 1.),
        ] {
            m.sync_config(true, speed, false);
            assert_eq!(m.speed(), expected);
        }
    }
}
