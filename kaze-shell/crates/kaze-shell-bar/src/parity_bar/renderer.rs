use std::collections::BTreeMap;

use kaze_config::color_spec::{ColorRole, ColorSpec};
use kaze_config::config_types::{
    capsule_group_token_id, capsule_spec_from_group, find_bar_capsule_group_style,
    resolve_widget_bar_capsule_spec, resolve_widget_content_scale, resolve_widget_font_scale,
    BarAccordionDirection, BarCapsuleGroupStyle, BarConfig, WidgetBarCapsuleSpec, WidgetConfig,
};
use kaze_render::animation::SpringAnimation;
use kaze_render::core::styles::{
    ColorF, CornerShape, CornerShapes, FillStyle, ImageFitMode, ImageStyle, Mat3, Radii,
    RectCutout, RectInsets, RectStyle, ShadowStyle, SurfaceShadowBleed,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{GlyphPayload, TextBaselineMode, TextPayload};
use kaze_render::text::exact::TextSpec;
use kaze_render::{has_icon_glyph, with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{ControlPalette, Label};
use kaze_ui::kit_layout::{ColorRole as UiRole, Palette, Rect, Style};
use kaze_ui::ThemeStyle;

use super::workspaces;
use crate::widget::{BarSnapshot, BarWidget, GlyphPosition, WidgetSubItemKind, WidgetView};

const HOVER_ALPHA: f32 = 0.1;
const GROUP_HOVER_CROSS_INSET: f32 = Style::SPACE_XS * 0.5;
const TRAY_ATTENTION_DOT_SIZE: f32 = Style::SPACE_XS;

type IconLookup<'a> = dyn Fn(&str, u32) -> Option<Texture> + 'a;

pub struct BarPaintResources<'a> {
    pub palette: &'a Palette,
    pub font_family: &'a str,
    pub icon: Option<&'a IconLookup<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarMotion {
    pub prev_workspace: Option<i32>,
    pub workspace_progress: f32,
    pub hover_alpha: f32,
    pub hover_pill: Option<(Rect, f32)>,
    pub hover_stretch_x: f32,
    pub hover_stretch_y: f32,
    pub hover_scale: f32,
    pub accordion_progress: Option<f32>,
    pub shadow: Option<ShadowStyle>,
    pub bar_outer: Option<Rect>,
    pub shadow_exclusion: Option<RectCutout>,
}

impl Default for BarMotion {
    fn default() -> Self {
        Self {
            prev_workspace: None,
            workspace_progress: 1.0,
            hover_alpha: 1.0,
            hover_pill: None,
            hover_stretch_x: 0.0,
            hover_stretch_y: 0.0,
            hover_scale: 1.0,
            accordion_progress: None,
            shadow: None,
            bar_outer: None,
            shadow_exclusion: None,
        }
    }
}

#[derive(Clone, Copy)]
struct BarFrame<'a> {
    motion: BarMotion,
    accordions: &'a [(usize, SpringAnimation)],
}

impl BarFrame<'_> {
    fn values(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.accordions
            .iter()
            .map(|(id, s)| (*id, s.value().clamp(0.0, 1.0)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSurfaceChrome {
    pub surface_width: u32,
    pub surface_height: u32,
    pub margins: (i32, i32, i32, i32),
    pub outer_rect: Rect,
    pub body_rect: Rect,
    pub bleed: SurfaceShadowBleed,
    pub concave_bulge: i32,
    pub layer_edge_margin: i32,
    pub input_rect: Option<(i32, i32, i32, i32)>,
}

pub fn compute_bar_surface_chrome(
    config: &BarConfig,
    shadow: ShadowStyle,
    monitor_w: u32,
    monitor_h: u32,
    slide_offset: i32,
) -> BarSurfaceChrome {
    let vertical = matches!(config.position.as_str(), "left" | "right");
    let is_bottom = config.position == "bottom";
    let is_right = config.position == "right";
    let thickness = kaze_config::schema::ranges::bar_thickness(config.thickness);
    let m_edge = config.margin_edge.max(0);
    let extent = if vertical { monitor_h } else { monitor_w } as i32;
    let m_ends = config
        .margin_ends
        .resolve(extent)
        .clamp(0, (extent - 1).max(0) / 2);
    let logical_span = (extent - 2 * m_ends).max(1);
    let shadow_enabled = config.shadow && config.background_opacity > 0.0 && shadow.alpha > 0.0;
    let sb = SurfaceShadowBleed::compute(shadow, shadow_enabled, 0);

    let r = |v: i32| v.max(0) as f32;
    let radii = [
        r(config.radius_top_left),
        r(config.radius_top_right),
        r(config.radius_bottom_right),
        r(config.radius_bottom_left),
    ];
    let (concave_bulge, inset_before, inset_after) = if config.concave_edge_corners && m_edge <= 0 {
        let half = (thickness as f32) * 0.5;
        if m_ends == 0 {
            let inner = match config.position.as_str() {
                "bottom" => [0, 1],
                "left" => [1, 2],
                "right" => [0, 3],
                _ => [3, 2],
            };
            let bulge = radii[inner[0]].max(radii[inner[1]]).min(half).round() as i32;
            (bulge, 0, 0)
        } else {
            let indices = match config.position.as_str() {
                "bottom" => [3, 2],
                "left" => [0, 3],
                "right" => [1, 2],
                _ => [0, 1],
            };
            let limit = half.min(m_ends as f32).min((logical_span as f32) * 0.5);
            let before = radii[indices[0]].min(limit).ceil() as i32;
            let after = radii[indices[1]].min(limit).ceil() as i32;
            (0, before, after)
        }
    } else {
        (0, 0, 0)
    };

    let (surface_width, surface_height, margins, outer_rect, body_rect, layer_edge_margin) =
        if !vertical {
            let bleed_l = sb.left.min((m_ends - inset_before).max(0));
            let bleed_r = sb.right.min((m_ends - inset_after).max(0));
            let margin_left = (m_ends - inset_before - bleed_l).max(0);
            let margin_right = (m_ends - inset_after - bleed_r).max(0);
            let outer_w = logical_span + inset_before + inset_after;
            let sw = (bleed_l + outer_w + bleed_r).max(1) as u32;
            let outer_x = bleed_l as f32;
            let body_x = (bleed_l + inset_before) as f32;
            let body_w = logical_span as f32;
            if is_bottom {
                let bleed_edge = sb.bottom.min(m_edge);
                let bleed_inner = sb.top;
                let edge_m = m_edge - bleed_edge - slide_offset;
                let outer_h = thickness + concave_bulge;
                let sh = (bleed_inner + outer_h + bleed_edge).max(1) as u32;
                (
                    sw,
                    sh,
                    (0, margin_right, edge_m, margin_left),
                    Rect {
                        x: outer_x,
                        y: bleed_inner as f32,
                        width: outer_w as f32,
                        height: outer_h as f32,
                    },
                    Rect {
                        x: body_x,
                        y: (bleed_inner + concave_bulge) as f32,
                        width: body_w,
                        height: thickness as f32,
                    },
                    edge_m,
                )
            } else {
                let bleed_edge = sb.top.min(m_edge);
                let bleed_inner = sb.bottom;
                let edge_m = m_edge - bleed_edge - slide_offset;
                let outer_h = thickness + concave_bulge;
                let sh = (bleed_edge + outer_h + bleed_inner).max(1) as u32;
                (
                    sw,
                    sh,
                    (edge_m, margin_right, 0, margin_left),
                    Rect {
                        x: outer_x,
                        y: bleed_edge as f32,
                        width: outer_w as f32,
                        height: outer_h as f32,
                    },
                    Rect {
                        x: body_x,
                        y: bleed_edge as f32,
                        width: body_w,
                        height: thickness as f32,
                    },
                    edge_m,
                )
            }
        } else {
            let bleed_t = sb.top.min((m_ends - inset_before).max(0));
            let bleed_b = sb.bottom.min((m_ends - inset_after).max(0));
            let margin_top = (m_ends - inset_before - bleed_t).max(0);
            let margin_bottom = (m_ends - inset_after - bleed_b).max(0);
            let outer_h = logical_span + inset_before + inset_after;
            let sh = (bleed_t + outer_h + bleed_b).max(1) as u32;
            let outer_y = bleed_t as f32;
            let body_y = (bleed_t + inset_before) as f32;
            let body_h = logical_span as f32;
            if is_right {
                let bleed_edge = sb.right.min(m_edge);
                let bleed_inner = sb.left;
                let edge_m = m_edge - bleed_edge - slide_offset;
                let outer_w = thickness + concave_bulge;
                let sw = (bleed_inner + outer_w + bleed_edge).max(1) as u32;
                (
                    sw,
                    sh,
                    (margin_top, edge_m, margin_bottom, 0),
                    Rect {
                        x: bleed_inner as f32,
                        y: outer_y,
                        width: outer_w as f32,
                        height: outer_h as f32,
                    },
                    Rect {
                        x: (bleed_inner + concave_bulge) as f32,
                        y: body_y,
                        width: thickness as f32,
                        height: body_h,
                    },
                    edge_m,
                )
            } else {
                let bleed_edge = sb.left.min(m_edge);
                let bleed_inner = sb.right;
                let edge_m = m_edge - bleed_edge - slide_offset;
                let outer_w = thickness + concave_bulge;
                let sw = (bleed_edge + outer_w + bleed_inner).max(1) as u32;
                (
                    sw,
                    sh,
                    (margin_top, 0, margin_bottom, edge_m),
                    Rect {
                        x: bleed_edge as f32,
                        y: outer_y,
                        width: outer_w as f32,
                        height: outer_h as f32,
                    },
                    Rect {
                        x: bleed_edge as f32,
                        y: body_y,
                        width: thickness as f32,
                        height: body_h,
                    },
                    edge_m,
                )
            }
        };

    let bx = body_rect.x.round() as i32;
    let by = body_rect.y.round() as i32;
    let bw = body_rect.width.round().max(1.0) as i32;
    let bh = body_rect.height.round().max(1.0) as i32;
    let input_rect =
        if bx != 0 || by != 0 || bw != surface_width as i32 || bh != surface_height as i32 {
            Some((bx, by, bw, bh))
        } else {
            None
        };

    BarSurfaceChrome {
        surface_width,
        surface_height,
        margins,
        outer_rect,
        body_rect,
        bleed: sb,
        concave_bulge,
        layer_edge_margin,
        input_rect,
    }
}

fn emit_bar_contact_shadow(ops: &mut Vec<PaintOp>, config: &BarConfig, body: Rect) {
    if !config.contact_shadow || config.background_opacity <= 0.0 {
        return;
    }
    let alpha = 0.18 * config.background_opacity.clamp(0.0, 1.0);
    let line = match config.position.as_str() {
        "bottom" => Rect {
            x: body.x,
            y: body.y,
            width: body.width,
            height: 1.0,
        },
        "left" => Rect {
            x: body.x + (body.width - 1.0).max(0.0),
            y: body.y,
            width: 1.0,
            height: body.height,
        },
        "right" => Rect {
            x: body.x,
            y: body.y,
            width: 1.0,
            height: body.height,
        },
        _ => Rect {
            x: body.x,
            y: body.y + (body.height - 1.0).max(0.0),
            width: body.width,
            height: 1.0,
        },
    };
    rect_op(
        ops,
        line,
        RectStyle {
            fill: FillStyle::Solid(ColorF::black().with_alpha(alpha)),
            ..RectStyle::default()
        },
    );
}

fn emit_bar_shadow(
    ops: &mut Vec<PaintOp>,
    outer: Rect,
    chrome: &RectStyle,
    shadow: ShadowStyle,
    background_opacity: f32,
    exclusion: Option<RectCutout>,
) {
    let alpha = shadow.alpha.clamp(0.0, 1.0) * background_opacity.clamp(0.0, 1.0);
    if alpha <= 0.001 || outer.width <= 0.0 || outer.height <= 0.0 {
        return;
    }
    let shape = RectCutout {
        rect: render_rect(outer),
        radii: chrome.radii,
        corners: chrome.corners,
        insets: chrome.insets,
    };
    let (dx, dy) = shadow.direction.offset();
    let shadow_rect = Rect {
        x: outer.x + dx as f32,
        y: outer.y + dy as f32,
        width: outer.width,
        height: outer.height,
    };
    let relative = |mut cutout: RectCutout| {
        cutout.rect.x -= shadow_rect.x;
        cutout.rect.y -= shadow_rect.y;
        cutout
    };
    rect_op(
        ops,
        shadow_rect,
        RectStyle {
            fill: FillStyle::Solid(ColorF::black().with_alpha(alpha)),
            radii: shape.radii,
            corners: shape.corners,
            insets: shape.insets,
            softness: Style::SURFACE_SHADOW_BLUR,
            cutout: Some(relative(shape)),
            exclusion: exclusion.map(relative),
            ..RectStyle::default()
        },
    );
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParityBarHit {
    pub rect: Rect,
    pub widget: usize,
    pub sub_item: Option<String>,
    pub tooltip: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene(
    config: &BarConfig,
    size: (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
) -> (Scene, Vec<ParityBarHit>) {
    paint_configured_bar_scene_with_motion(
        config,
        size,
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        BarMotion::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene_with_motion(
    config: &BarConfig,
    size: (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    motion: BarMotion,
) -> (Scene, Vec<ParityBarHit>) {
    let mut palette = Palette::from_theme_style(style);
    palette.outline_variant = style.outline;
    paint_configured_bar_scene_with_resources_and_motion(
        config,
        size,
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        &BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        },
        motion,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene_with_resources(
    config: &BarConfig,
    size: (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
) -> (Scene, Vec<ParityBarHit>) {
    paint_configured_bar_scene_with_resources_and_motion(
        config,
        size,
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        resources,
        BarMotion::default(),
    )
}

#[derive(Clone, Debug)]
pub struct ParityBarCache {
    config: BarConfig,
    widget_configs: BTreeMap<String, WidgetConfig>,
    size: (u32, u32),
    snapshot: BarSnapshot,
    style: ThemeStyle,
    font_family: String,
    prev_workspace: Option<i32>,
    workspace_progress: f32,
    accordion_progress: Option<f32>,
    accordion_values: Vec<(usize, f32)>,
    accordion_members: Vec<(usize, usize)>,
    shadow: Option<ShadowStyle>,
    bar_outer: Option<Rect>,
    shadow_exclusion: Option<RectCutout>,
    hovered: Option<(usize, Option<String>)>,
    hover_pill_active: bool,
    hover_alpha: f32,
    has_icon_lookup: bool,
    has_hover_title_scroll: bool,
    bg_ops: Vec<PaintOp>,
    fg_ops: Vec<PaintOp>,
    hits: Vec<ParityBarHit>,
    body: Rect,
    vertical: bool,
    hover_highlight: bool,
    has_accordion: bool,
    member_hover_info: Vec<(usize, bool, ColorF, f32)>,
    pub marquees: Vec<usize>,
    pub second_ticks: bool,
    pub tooltip_ticks: Vec<usize>,
    pub media_progress: bool,
}

impl ParityBarCache {
    pub fn accordion_for(&self, widget: usize) -> Option<usize> {
        self.accordion_members
            .iter()
            .find(|(i, _)| *i == widget)
            .map(|(_, group)| *group)
    }
    pub fn instant_accordion(&self) -> Option<usize> {
        if self.accordion_progress.is_some() {
            return None;
        }
        self.accordion_for(self.hovered.as_ref()?.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn matches(
        &self,
        config: &BarConfig,
        size: (u32, u32),
        snapshot: &BarSnapshot,
        style: &ThemeStyle,
        widget_configs: &BTreeMap<String, WidgetConfig>,
        font_family: &str,
        hovered: Option<&(usize, Option<String>)>,
        motion: BarMotion,
        has_icon_lookup: bool,
    ) -> bool {
        let hovered_eq = self.hovered.as_ref() == hovered;
        let sub_item_hover = hovered.is_some_and(|(_, sub)| sub.is_some())
            || self.hovered.as_ref().is_some_and(|(_, sub)| sub.is_some());
        let hover_matches = if motion.hover_pill.is_some() {
            hovered_eq
                || (!sub_item_hover
                    && !self.has_accordion
                    && !self.has_hover_title_scroll
                    && (self.hover_pill_active || self.hovered.is_none()))
        } else {
            hovered_eq
                && (!self.hover_pill_active || hovered.is_none())
                && (self.hover_alpha - motion.hover_alpha).abs() < 0.0001
        };
        let accordion_eq = match (self.accordion_progress, motion.accordion_progress) {
            (Some(a), Some(b)) => (a - b).abs() < 0.0001,
            (None, None) => true,
            _ => false,
        };
        self.has_icon_lookup == has_icon_lookup
            && (!self.has_accordion || (hovered_eq && accordion_eq))
            && hover_matches
            && self.size == size
            && self.font_family == font_family
            && self.prev_workspace == motion.prev_workspace
            && (self.workspace_progress - motion.workspace_progress).abs() < 0.0001
            && self.shadow == motion.shadow
            && self.bar_outer == motion.bar_outer
            && self.shadow_exclusion == motion.shadow_exclusion
            && &self.config == config
            && &self.widget_configs == widget_configs
            && &self.snapshot == snapshot
            && &self.style == style
    }

    pub fn render_with_motion(
        &self,
        hovered: Option<&(usize, Option<String>)>,
        motion: BarMotion,
        palette: &Palette,
    ) -> (Scene, Vec<ParityBarHit>) {
        let mut ops = Vec::with_capacity(self.bg_ops.len() + self.fg_ops.len() + 4);
        ops.extend(self.bg_ops.iter().cloned());
        if let Some((hover_rect, alpha)) = motion.hover_pill {
            let member_info = hovered.and_then(|(idx, sub)| {
                if sub.is_some() {
                    return None;
                }
                self.member_hover_info
                    .iter()
                    .find(|(m_idx, _, _, _)| m_idx == idx)
                    .copied()
            });
            let allow_hover = member_info.is_none_or(|(_, allowed, _, _)| allowed);
            let tint = member_info.map_or_else(
                || color(palette, ColorSpec::Role(ColorRole::OnSurface)),
                |(_, _, fg, _)| fg,
            );
            let radius = member_info.map_or(f32::INFINITY, |(_, _, _, r)| r);
            if allow_hover && self.hover_highlight {
                emit_hover_pill(
                    &mut ops,
                    self.body,
                    self.vertical,
                    hover_rect,
                    alpha,
                    tint,
                    radius,
                    motion.hover_stretch_x,
                    motion.hover_stretch_y,
                    motion.hover_scale,
                );
            }
        }
        ops.extend(self.fg_ops.iter().cloned());
        let scene = PaintScene {
            width: self.size.0.max(1),
            height: self.size.1.max(1),
            scale: 1.0,
            ops,
        };
        (Scene::from_paint_scene(scene), self.hits.clone())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene_cached(
    cache: &mut Option<ParityBarCache>,
    config: &BarConfig,
    size: (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
    motion: BarMotion,
) -> (Scene, Vec<ParityBarHit>, bool) {
    paint_configured_bar_scene_cached_with_accordions(
        cache,
        config,
        size,
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        resources,
        motion,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene_cached_with_accordions(
    cache: &mut Option<ParityBarCache>,
    config: &BarConfig,
    size: (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
    motion: BarMotion,
    accordions: &[(usize, SpringAnimation)],
) -> (Scene, Vec<ParityBarHit>, bool) {
    let frame = BarFrame { motion, accordions };
    if let Some(cached) = cache
        .as_ref()
        .filter(|cache| frame.values().eq(cache.accordion_values.iter().copied()))
    {
        if cached.matches(
            config,
            size,
            snapshot,
            style,
            widget_configs,
            resources.font_family,
            hovered,
            motion,
            resources.icon.is_some(),
        ) {
            let (scene, hits) = cached.render_with_motion(hovered, motion, resources.palette);
            return (scene, hits, true);
        }
    }
    let built = build_cached_bar_layout(
        config,
        size,
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        resources,
        frame,
    );
    let (scene, hits) = if motion.hover_pill.is_some() {
        built.render_with_motion(hovered, motion, resources.palette)
    } else {
        paint_bar_frame(
            config,
            size,
            start,
            center,
            end,
            snapshot,
            style,
            hovered,
            widget_configs,
            resources,
            frame,
        )
    };
    *cache = Some(built);
    (scene, hits, false)
}

#[allow(clippy::too_many_arguments)]
fn build_cached_bar_layout(
    config: &BarConfig,
    (width, height): (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
    frame: BarFrame<'_>,
) -> ParityBarCache {
    let motion = frame.motion;
    let mut bg_ops = Vec::new();
    let mut fg_ops = Vec::new();
    let mut hits = Vec::new();
    let axes = Axes {
        vertical: matches!(config.position.as_str(), "left" | "right"),
    };
    let outer = motion.bar_outer.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    });
    let (chrome, body) = bar_geometry(config, resources.palette, outer);
    if config.enabled && width > 0 && height > 0 {
        if let Some(shadow_style) = motion.shadow {
            if config.shadow && config.background_opacity > 0.0 {
                emit_bar_shadow(
                    &mut bg_ops,
                    outer,
                    &chrome,
                    shadow_style,
                    config.background_opacity,
                    motion.shadow_exclusion,
                );
            }
        }
        if config.background_opacity > 0.0
            || chrome.border_width > 0.0 && chrome.border_color.a > 0.0
        {
            rect_op(&mut bg_ops, outer, chrome);
        }
        emit_bar_contact_shadow(&mut bg_ops, config, body);
    }
    let mut has_accordion = false;
    let mut accordion_members = Vec::new();
    let mut has_hover_title_scroll = false;
    let mut member_hover_info = Vec::new();
    let mut marquees = Vec::new();
    let mut second_ticks = false;
    let mut tooltip_ticks = Vec::new();
    let mut media_progress = false;
    if config.enabled && width > 0 && height > 0 {
        let (body_main, body_cross) = axes.position(body);
        let body_len = axes.main((body.width, body.height));
        let cross = axes.cross((body.width, body.height));
        let main_pad = (config.padding.max(0) as f32).min(body_len * 0.5);
        let edge_hits = config.margin_ends.px() == 0;
        let spacing = config.widget_spacing.max(0) as f32;
        let capsule_cross = (cross * config.capsule_thickness)
            .round()
            .clamp(1.0, cross.max(1.0));
        let usable_cross = (cross - 2.0 * config.border_width.max(0.0)).max(1.0);
        let state = PaintState {
            axes,
            config,
            resources,
            capsule_cross,
            usable_cross,
            hovered,
            motion,
        };
        let views: Vec<_> = start
            .iter()
            .chain(center)
            .chain(end)
            .map(|w| w.view(snapshot))
            .collect();
        let mut build = |widgets: &[Box<dyn BarWidget>], names: &[String], offset: usize| {
            let members: Vec<Member<'_>> = widgets
                .iter()
                .zip(&views[offset..])
                .enumerate()
                .map(|(i, (widget, view))| {
                    let widget_config = widget_configs.get(widget.config_name());
                    let group = group_for(config, names, widget.as_ref());
                    Member::measure(
                        offset + i,
                        widget.as_ref(),
                        view,
                        widget_config,
                        group,
                        snapshot,
                        style,
                        &state,
                    )
                })
                .collect();
            for m in &members {
                if m.cap.accordion {
                    has_accordion = true;
                }
                if m.hover_title_scroll {
                    has_hover_title_scroll = true;
                }
                let r = m.cap.radius.map_or(f32::INFINITY, |rad| rad * m.scale);
                member_hover_info.push((
                    m.index,
                    m.hover && m.cap.hover_highlight,
                    m.foreground,
                    r,
                ));
            }
            Lane::new(members, spacing, hovered, frame, resources.palette)
        };
        let mut start_lane = build(start, &config.start_widgets, 0);
        let mut center_lane = build(center, &config.center_widgets, start.len());
        let mut end_lane = build(end, &config.end_widgets, start.len() + center.len());
        let content_start = body_main + main_pad;
        let content_end = body_main + body_len - main_pad;
        let span = (content_end - content_start).max(0.0);
        let start_clip_edge = if edge_hits { body_main } else { content_start };
        let end_clip_edge = if edge_hits {
            body_main + body_len
        } else {
            content_end
        };
        let mid = body_main + body_len * 0.5;
        let center_len = center_lane.len.min(span);
        center_lane.shrink_to_fit(center_len, axes);
        let center_len = center_lane.len.min(span);
        let center_origin = if let Some(anchor) = center_lane.anchor() {
            (mid - anchor)
                .round()
                .clamp(content_start, (content_end - center_len).max(content_start))
        } else {
            mid - center_len * 0.5
        };
        let (start_space, end_space) = if center.is_empty() {
            let end_space = end_lane.len.ceil().min(span);
            let start_space = start_lane.len.min(span - end_space);
            let spare = (span - start_space - end_space).max(0.0);
            match (start_lane.grows(), end_lane.grows()) {
                (true, true) => {
                    let first = (spare * 0.5).floor();
                    (start_space + first, end_space + spare - first)
                }
                (true, false) => (start_space + spare, end_space),
                (false, true) => (start_space, end_space + spare),
                _ => (start_space, end_space),
            }
        } else {
            (
                (center_origin - content_start).max(0.0),
                (content_end - (center_origin + center_len).ceil()).max(0.0),
            )
        };
        start_lane.shrink_to_fit(start_space, axes);
        end_lane.shrink_to_fit(end_space, axes);
        start_lane.stretch(start_space);
        end_lane.stretch(end_space);
        let lanes = [
            (
                &start_lane,
                content_start,
                start_clip_edge,
                content_start + start_space,
            ),
            (
                &center_lane,
                center_origin + (center_len - center_lane.len) * 0.5,
                center_origin,
                center_origin + center_len,
            ),
            (
                &end_lane,
                content_end - end_lane.len,
                content_end - end_space,
                end_clip_edge,
            ),
        ];
        for (i, (lane, main, clip_start, clip_end)) in lanes.into_iter().enumerate() {
            if lane.runs.is_empty() || clip_end <= clip_start {
                continue;
            }
            let clip = axes.rect(clip_start, body_cross, clip_end - clip_start, cross);
            bg_ops.push(PaintOp::PushClip {
                rect: render_rect(clip),
                radius: 0.0,
            });
            lane.paint_backgrounds(&mut bg_ops, &state, main, body_cross, cross);
            bg_ops.push(PaintOp::PopClip);

            for (offset, run) in &lane.runs {
                for (member_offset, member) in &run.members {
                    if run.accordion {
                        accordion_members.push((member.index, run.group_key));
                    }
                    let start = main + offset.round() + run.padding + member_offset.round();
                    if !member.visible
                        || member.len <= 0.0
                        || start >= clip_end
                        || start + member.len <= clip_start
                    {
                        continue;
                    }
                    if member.view.tooltip_second_ticks {
                        tooltip_ticks.push(member.index);
                    }
                    media_progress |= member
                        .view
                        .sub_items
                        .iter()
                        .any(|item| item.id == "media-progress");
                    if let Content::Inline(slots) = &member.content {
                        for slot in slots {
                            let left = start + slot.start;
                            if left >= clip_end || left + axes.main(slot.size) <= clip_start {
                                continue;
                            }
                            if matches!(slot.ink, Ink::Text(_)) {
                                second_ticks |= member.view.wants_second_ticks;
                            }
                            let overflow = match &slot.ink {
                                Ink::ScrolledText { text, .. } => text.size.0 > slot.size.0 + 0.5,
                                Ink::VerticalText { full_len, .. } => *full_len > slot.size.1 + 0.5,
                                _ => false,
                            };
                            if overflow {
                                marquees.push(member.index);
                            }
                        }
                    }
                }
            }
            fg_ops.push(PaintOp::PushClip {
                rect: render_rect(clip),
                radius: 0.0,
            });
            lane.paint_foreground(
                &mut fg_ops,
                &mut hits,
                &state,
                clip,
                main,
                body_cross,
                cross,
                edge_hits && i == 0,
                edge_hits && i == 2,
                false,
            );
            fg_ops.push(PaintOp::PopClip);
        }
    }
    ParityBarCache {
        config: config.clone(),
        widget_configs: widget_configs.clone(),
        size: (width, height),
        snapshot: snapshot.clone(),
        style: style.clone(),
        font_family: resources.font_family.to_owned(),
        prev_workspace: motion.prev_workspace,
        workspace_progress: motion.workspace_progress,
        accordion_progress: motion.accordion_progress,
        accordion_values: frame.values().collect(),
        accordion_members,
        shadow: motion.shadow,
        bar_outer: motion.bar_outer,
        shadow_exclusion: motion.shadow_exclusion,
        hovered: hovered.cloned(),
        hover_pill_active: motion.hover_pill.is_some(),
        hover_alpha: motion.hover_alpha,
        has_icon_lookup: resources.icon.is_some(),
        has_hover_title_scroll,
        bg_ops,
        fg_ops,
        hits,
        body,
        vertical: axes.vertical,
        hover_highlight: config.hover_highlight,
        has_accordion,
        member_hover_info,
        marquees,
        second_ticks,
        tooltip_ticks,
        media_progress,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_hover_pill(
    ops: &mut Vec<PaintOp>,
    body: Rect,
    vertical: bool,
    hover_rect: Rect,
    alpha: f32,
    tint: ColorF,
    radius: f32,
    stretch_x: f32,
    stretch_y: f32,
    scale: f32,
) {
    let a = (HOVER_ALPHA * alpha).clamp(0.0, 1.0);
    if a <= 0.001 || hover_rect.width <= 1.0 || hover_rect.height <= 1.0 {
        return;
    }
    let scale = scale.clamp(0.75, 1.08);
    let sx = stretch_x.abs().min(12.0);
    let sy = stretch_y.abs().min(12.0);
    let inset = GROUP_HOVER_CROSS_INSET.max(3.0);
    let main_expand = if vertical {
        if hover_rect.height < 26.0 {
            2.0
        } else {
            0.0
        }
    } else if hover_rect.width < 26.0 {
        2.0
    } else {
        0.0
    };
    let base_rect = if vertical {
        let y0 = (hover_rect.y - main_expand).max(body.y + 1.0);
        let y1 = (hover_rect.y + hover_rect.height + main_expand).min(body.y + body.height - 1.0);
        Rect {
            x: hover_rect.x + inset,
            y: y0,
            width: (hover_rect.width - 2.0 * inset).max(2.0),
            height: (y1 - y0).max(2.0),
        }
    } else {
        let x0 = (hover_rect.x - main_expand).max(body.x + 1.0);
        let x1 = (hover_rect.x + hover_rect.width + main_expand).min(body.x + body.width - 1.0);
        Rect {
            x: x0,
            y: hover_rect.y + inset,
            width: (x1 - x0).max(2.0),
            height: (hover_rect.height - 2.0 * inset).max(2.0),
        }
    };
    let squeeze_x = 1.0 - 0.08 * (sy / 12.0).min(1.0);
    let squeeze_y = 1.0 - 0.08 * (sx / 12.0).min(1.0);
    let dw = (base_rect.width * scale * squeeze_x + sx).max(2.0);
    let dh = (base_rect.height * scale * squeeze_y + sy).max(2.0);
    let cx = base_rect.x + base_rect.width * 0.5 + stretch_x * 0.15;
    let cy = base_rect.y + base_rect.height * 0.5 + stretch_y * 0.15;
    let h_rect = Rect {
        x: cx - dw * 0.5,
        y: cy - dh * 0.5,
        width: dw,
        height: dh,
    };
    ops.push(PaintOp::PushClip {
        rect: render_rect(body),
        radius: 0.0,
    });
    let border = Some((tint.with_alpha((0.14 * alpha).clamp(0.0, 1.0)), 1.0));
    pill(ops, h_rect, radius, tint.with_alpha(a), border);
    ops.push(PaintOp::PopClip);
}

#[allow(clippy::too_many_arguments)]
pub fn paint_configured_bar_scene_with_resources_and_motion(
    config: &BarConfig,
    (width, height): (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
    motion: BarMotion,
) -> (Scene, Vec<ParityBarHit>) {
    paint_bar_frame(
        config,
        (width, height),
        start,
        center,
        end,
        snapshot,
        style,
        hovered,
        widget_configs,
        resources,
        BarFrame {
            motion,
            accordions: &[],
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_bar_frame(
    config: &BarConfig,
    (width, height): (u32, u32),
    start: &[Box<dyn BarWidget>],
    center: &[Box<dyn BarWidget>],
    end: &[Box<dyn BarWidget>],
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    hovered: Option<&(usize, Option<String>)>,
    widget_configs: &BTreeMap<String, WidgetConfig>,
    resources: &BarPaintResources<'_>,
    frame: BarFrame<'_>,
) -> (Scene, Vec<ParityBarHit>) {
    let motion = frame.motion;
    let mut scene = PaintScene {
        width: width.max(1),
        height: height.max(1),
        scale: 1.0,
        ops: Vec::new(),
    };
    let mut hits = Vec::new();
    if !config.enabled || width == 0 || height == 0 {
        return (Scene::from_paint_scene(scene), hits);
    }
    let axes = Axes {
        vertical: matches!(config.position.as_str(), "left" | "right"),
    };
    let outer = motion.bar_outer.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    });
    let (chrome, body) = bar_geometry(config, resources.palette, outer);
    if let Some(shadow_style) = motion.shadow {
        if config.shadow && config.background_opacity > 0.0 {
            emit_bar_shadow(
                &mut scene.ops,
                outer,
                &chrome,
                shadow_style,
                config.background_opacity,
                motion.shadow_exclusion,
            );
        }
    }
    if config.background_opacity > 0.0 || chrome.border_width > 0.0 && chrome.border_color.a > 0.0 {
        rect_op(&mut scene.ops, outer, chrome);
    }
    emit_bar_contact_shadow(&mut scene.ops, config, body);
    let (body_main, body_cross) = axes.position(body);
    let body_len = axes.main((body.width, body.height));
    let cross = axes.cross((body.width, body.height));
    let main_pad = (config.padding.max(0) as f32).min(body_len * 0.5);
    let edge_hits = config.margin_ends.px() == 0;
    let spacing = config.widget_spacing.max(0) as f32;
    let capsule_cross = (cross * config.capsule_thickness)
        .round()
        .clamp(1.0, cross.max(1.0));
    let usable_cross = (cross - 2.0 * config.border_width.max(0.0)).max(1.0);
    let state = PaintState {
        axes,
        config,
        resources,
        capsule_cross,
        usable_cross,
        hovered,
        motion,
    };
    let views: Vec<_> = start
        .iter()
        .chain(center)
        .chain(end)
        .map(|w| w.view(snapshot))
        .collect();
    let build = |widgets: &[Box<dyn BarWidget>], names: &[String], offset: usize| {
        let members = widgets
            .iter()
            .zip(&views[offset..])
            .enumerate()
            .map(|(i, (widget, view))| {
                let widget_config = widget_configs.get(widget.config_name());
                let group = group_for(config, names, widget.as_ref());
                Member::measure(
                    offset + i,
                    widget.as_ref(),
                    view,
                    widget_config,
                    group,
                    snapshot,
                    style,
                    &state,
                )
            })
            .collect();
        Lane::new(members, spacing, hovered, frame, resources.palette)
    };
    let mut start_lane = build(start, &config.start_widgets, 0);
    let mut center_lane = build(center, &config.center_widgets, start.len());
    let mut end_lane = build(end, &config.end_widgets, start.len() + center.len());
    let content_start = body_main + main_pad;
    let content_end = body_main + body_len - main_pad;
    let span = (content_end - content_start).max(0.0);
    let start_clip_edge = if edge_hits { body_main } else { content_start };
    let end_clip_edge = if edge_hits {
        body_main + body_len
    } else {
        content_end
    };
    let mid = body_main + body_len * 0.5;
    let center_len = center_lane.len.min(span);
    center_lane.shrink_to_fit(center_len, axes);
    let center_len = center_lane.len.min(span);
    let center_origin = if let Some(anchor) = center_lane.anchor() {
        (mid - anchor)
            .round()
            .clamp(content_start, (content_end - center_len).max(content_start))
    } else {
        mid - center_len * 0.5
    };
    let (start_space, end_space) = if center.is_empty() {
        let end_space = end_lane.len.ceil().min(span);
        let start_space = start_lane.len.min(span - end_space);
        let spare = (span - start_space - end_space).max(0.0);
        match (start_lane.grows(), end_lane.grows()) {
            (true, true) => {
                let first = (spare * 0.5).floor();
                (start_space + first, end_space + spare - first)
            }
            (true, false) => (start_space + spare, end_space),
            (false, true) => (start_space, end_space + spare),
            _ => (start_space, end_space),
        }
    } else {
        (
            (center_origin - content_start).max(0.0),
            (content_end - (center_origin + center_len).ceil()).max(0.0),
        )
    };
    start_lane.shrink_to_fit(start_space, axes);
    end_lane.shrink_to_fit(end_space, axes);
    start_lane.stretch(start_space);
    end_lane.stretch(end_space);
    let lanes = [
        (
            &start_lane,
            content_start,
            start_clip_edge,
            content_start + start_space,
        ),
        (
            &center_lane,
            center_origin + (center_len - center_lane.len) * 0.5,
            center_origin,
            center_origin + center_len,
        ),
        (
            &end_lane,
            content_end - end_lane.len,
            content_end - end_space,
            end_clip_edge,
        ),
    ];
    if motion.hover_pill.is_some() {
        let mut member_hover_info: Vec<(usize, bool, ColorF, f32)> = Vec::new();
        for lane in [&start_lane, &center_lane, &end_lane] {
            for (_, run) in &lane.runs {
                for (_, m) in &run.members {
                    let r = m.cap.radius.map_or(f32::INFINITY, |rad| rad * m.scale);
                    member_hover_info.push((
                        m.index,
                        m.hover && m.cap.hover_highlight,
                        m.foreground,
                        r,
                    ));
                }
            }
        }
        for (lane, main, clip_start, clip_end) in lanes {
            if lane.runs.is_empty() || clip_end <= clip_start {
                continue;
            }
            let clip = axes.rect(clip_start, body_cross, clip_end - clip_start, cross);
            scene.ops.push(PaintOp::PushClip {
                rect: render_rect(clip),
                radius: 0.0,
            });
            lane.paint_backgrounds(&mut scene.ops, &state, main, body_cross, cross);
            scene.ops.push(PaintOp::PopClip);
        }
        if let Some((hover_rect, alpha)) = motion.hover_pill {
            let member_info = hovered.and_then(|(idx, sub)| {
                if sub.is_some() {
                    return None;
                }
                member_hover_info
                    .iter()
                    .find(|(m_idx, _, _, _)| m_idx == idx)
                    .copied()
            });
            let allow_hover = member_info.is_none_or(|(_, allowed, _, _)| allowed);
            let tint = member_info.map_or_else(
                || color(resources.palette, ColorSpec::Role(ColorRole::OnSurface)),
                |(_, _, fg, _)| fg,
            );
            let radius = member_info.map_or(f32::INFINITY, |(_, _, _, r)| r);
            if allow_hover && config.hover_highlight {
                emit_hover_pill(
                    &mut scene.ops,
                    body,
                    axes.vertical,
                    hover_rect,
                    alpha,
                    tint,
                    radius,
                    motion.hover_stretch_x,
                    motion.hover_stretch_y,
                    motion.hover_scale,
                );
            }
        }
        for (i, (lane, main, clip_start, clip_end)) in lanes.into_iter().enumerate() {
            if lane.runs.is_empty() || clip_end <= clip_start {
                continue;
            }
            let clip = axes.rect(clip_start, body_cross, clip_end - clip_start, cross);
            scene.ops.push(PaintOp::PushClip {
                rect: render_rect(clip),
                radius: 0.0,
            });
            lane.paint_foreground(
                &mut scene.ops,
                &mut hits,
                &state,
                clip,
                main,
                body_cross,
                cross,
                edge_hits && i == 0,
                edge_hits && i == 2,
                false,
            );
            scene.ops.push(PaintOp::PopClip);
        }
    } else {
        for (i, (lane, main, clip_start, clip_end)) in lanes.into_iter().enumerate() {
            if lane.runs.is_empty() || clip_end <= clip_start {
                continue;
            }
            let clip = axes.rect(clip_start, body_cross, clip_end - clip_start, cross);
            scene.ops.push(PaintOp::PushClip {
                rect: render_rect(clip),
                radius: 0.0,
            });
            lane.paint(
                &mut scene.ops,
                &mut hits,
                &state,
                clip,
                main,
                body_cross,
                cross,
                edge_hits && i == 0,
                edge_hits && i == 2,
            );
            scene.ops.push(PaintOp::PopClip);
        }
    }
    (Scene::from_paint_scene(scene), hits)
}

#[derive(Clone, Copy)]
pub(super) struct Axes {
    pub(super) vertical: bool,
}

impl Axes {
    pub(super) fn xy(self, main: f32, cross: f32) -> (f32, f32) {
        if self.vertical {
            (cross, main)
        } else {
            (main, cross)
        }
    }

    pub(super) fn main(self, xy: (f32, f32)) -> f32 {
        if self.vertical {
            xy.1
        } else {
            xy.0
        }
    }
    pub(super) fn cross(self, xy: (f32, f32)) -> f32 {
        if self.vertical {
            xy.0
        } else {
            xy.1
        }
    }

    pub(super) fn position(self, rect: Rect) -> (f32, f32) {
        self.xy(rect.x, rect.y)
    }

    pub(super) fn rect(self, main: f32, cross: f32, len: f32, height: f32) -> Rect {
        let (x, y) = self.xy(main, cross);
        let (width, height) = self.xy(len, height);
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub(super) fn centered(self, main: f32, cross: f32, size: (f32, f32)) -> Rect {
        let len = self.main(size);
        let height = self.cross(size);
        self.rect(main - len * 0.5, cross - height * 0.5, len, height)
    }
}

pub(super) fn color(palette: &Palette, spec: ColorSpec) -> ColorF {
    macro_rules! roles {
        ($($name:ident),+ $(,)?) => {
            match spec {
                $(ColorSpec::Role(ColorRole::$name) => ControlPalette(palette).color(UiRole::$name),)+
                ColorSpec::Fixed([r, g, b, a]) => ColorF::rgba(
                    f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0,
                ),
            }
        };
    }
    roles!(
        Primary,
        OnPrimary,
        PrimaryContainer,
        OnPrimaryContainer,
        Secondary,
        OnSecondary,
        SecondaryContainer,
        OnSecondaryContainer,
        Tertiary,
        OnTertiary,
        TertiaryContainer,
        OnTertiaryContainer,
        Error,
        OnError,
        ErrorContainer,
        OnErrorContainer,
        Surface,
        OnSurface,
        OnSurfaceVariant,
        SurfaceContainerLow,
        SurfaceContainer,
        SurfaceContainerHigh,
        SurfaceContainerHighest,
        OutlineVariant,
        Shadow,
        Scrim,
        Hover,
        OnHover
    )
}

pub(super) fn render_rect(rect: Rect) -> kaze_render::Rect {
    kaze_render::Rect::new(rect.x, rect.y, rect.width, rect.height)
}

fn rect_op(ops: &mut Vec<PaintOp>, rect: Rect, style: RectStyle) {
    if rect.width > 0.0 && rect.height > 0.0 {
        ops.push(PaintOp::Rect {
            rect: render_rect(rect),
            style,
            transform: Mat3::identity(),
        });
    }
}

fn clip_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let width = (a.x + a.width).min(b.x + b.width) - x;
    let height = (a.y + a.height).min(b.y + b.height) - y;
    (width > 0.0 && height > 0.0).then_some(Rect {
        x,
        y,
        width,
        height,
    })
}

fn radius_for(rect: Rect, radius: f32) -> f32 {
    radius.clamp(0.0, rect.width.min(rect.height).max(0.0) * 0.5)
}

pub(super) fn pill(
    ops: &mut Vec<PaintOp>,
    rect: Rect,
    radius: f32,
    fill: ColorF,
    border: Option<(ColorF, f32)>,
) {
    let (border_color, border_width) = border.unwrap_or((ColorF::transparent(), 0.0));
    if fill.a > 0.0 || border_color.a > 0.0 && border_width > 0.0 {
        rect_op(
            ops,
            rect,
            RectStyle {
                fill: FillStyle::Solid(fill),
                border_width,
                border_color,
                radii: Radii::uniform(radius_for(rect, radius)),
                ..RectStyle::default()
            },
        );
    }
}

fn bar_geometry(config: &BarConfig, palette: &Palette, outer: Rect) -> (RectStyle, Rect) {
    let r = |v: i32| v.max(0) as f32;
    let mut radii = [
        r(config.radius_top_left),
        r(config.radius_top_right),
        r(config.radius_bottom_right),
        r(config.radius_bottom_left),
    ];
    let mut corners = [CornerShape::Convex; 4];
    let mut insets = RectInsets::default();
    if config.concave_edge_corners && config.margin_edge <= 0 {
        let ends = config.margin_ends.px().max(0) as f32;
        let thickness = kaze_config::schema::ranges::bar_thickness(config.thickness) as f32;
        let half = thickness * 0.5;
        let inner = match config.position.as_str() {
            "bottom" => [0, 1],
            "left" => [1, 2],
            "right" => [0, 3],
            _ => [3, 2],
        };
        if ends == 0.0 {
            let bulge = radii[inner[0]].max(radii[inner[1]]).min(half);
            for i in inner {
                corners[i] = CornerShape::Concave;
            }
            let extension = |cross: f32| (cross - thickness).max(0.0).min(bulge);
            match config.position.as_str() {
                "bottom" => insets.top = extension(outer.height),
                "left" => insets.right = extension(outer.width),
                "right" => insets.left = extension(outer.width),
                _ => insets.bottom = extension(outer.height),
            }
        } else {
            let (indices, main, before, after) = match config.position.as_str() {
                "bottom" => ([3, 2], outer.width, &mut insets.left, &mut insets.right),
                "left" => ([0, 3], outer.height, &mut insets.top, &mut insets.bottom),
                "right" => ([1, 2], outer.height, &mut insets.top, &mut insets.bottom),
                _ => ([0, 1], outer.width, &mut insets.left, &mut insets.right),
            };
            let limit = half.min(ends).min(main * 0.5);
            for i in indices {
                corners[i] = CornerShape::Concave;
                radii[i] = radii[i].min(limit);
            }
            *before = radii[indices[0]];
            *after = radii[indices[1]];
        }
    }
    let [tl, tr, br, bl] = radii;
    let radii = Radii { tl, tr, br, bl };
    let [tl, tr, br, bl] = corners;
    let corners = CornerShapes { tl, tr, br, bl };
    let fill = color(palette, ColorSpec::Role(ColorRole::Surface))
        .with_alpha(config.background_opacity.clamp(0.0, 1.0));
    let chrome = RectStyle {
        fill: FillStyle::Solid(fill),
        radii,
        corners,
        insets,
        border_color: color(palette, config.border),
        border_width: config.border_width.max(0.0),
        softness: 0.0,
        ..RectStyle::default()
    };
    let body = Rect {
        x: outer.x + insets.left,
        y: outer.y + insets.top,
        width: (outer.width - insets.left - insets.right).max(0.0),
        height: (outer.height - insets.top - insets.bottom).max(0.0),
    };
    (chrome, body)
}

pub(super) struct Settings<'a> {
    pub(super) scale: f32,
    pub(super) font_scale: f32,
    font_family: &'a str,
    font_weight: u16,
}

impl Settings<'_> {
    pub(super) fn text(&self, text: &str, nominal_size: f32, color: ColorF) -> BarText {
        self.text_with_limit(text, nominal_size, self.font_weight, color, None)
    }

    pub(super) fn text_with_weight(
        &self,
        text: &str,
        nominal_size: f32,
        weight: u16,
        color: ColorF,
    ) -> BarText {
        self.text_with_limit(text, nominal_size, weight.clamp(600, 900), color, None)
    }

    pub(super) fn text_ellipsized(
        &self,
        text: &str,
        nominal_size: f32,
        color: ColorF,
        max_width: f32,
    ) -> BarText {
        self.text_with_limit(
            text,
            nominal_size,
            self.font_weight,
            color,
            Some(max_width.max(1.0)),
        )
    }

    fn text_with_limit(
        &self,
        text: &str,
        nominal_size: f32,
        weight: u16,
        color: ColorF,
        max_width: Option<f32>,
    ) -> BarText {
        let mut label = Label::new(text);
        label.family = self.font_family;
        label.size = nominal_size * self.font_scale;
        label.weight = weight;
        label.ellipsis = max_width.is_some();
        let mut spec = label.spec(1.0, max_width);
        let m = with_exact_text(|engine| {
            let mut metrics = engine.measure_text(&spec);
            if metrics.line_count == 0 && metrics.ink_width <= 0.0 && !text.is_empty() {
                for family in ["Noto Sans", "DejaVu Sans", "Liberation Sans"] {
                    spec.font_family = family.to_owned();
                    metrics = engine.measure_text(&spec);
                    if metrics.line_count != 0 || metrics.ink_width > 0.0 {
                        break;
                    }
                }
            }
            metrics
        });
        let pua = m.is_single_pua && m.ink_height > 0.0;
        let ext = m.width.max(m.ink_width);
        let (width, height) = if pua {
            (ext, m.logical_height.max(m.ink_height))
        } else if m.line_count == 0 {
            (
                ext.max(m.ink_left + m.ink_width),
                (m.ascent + m.descent).max(m.ink_height),
            )
        } else {
            (m.width, m.height)
        };
        let clamped_width = match max_width {
            Some(limit) => width.ceil().min(limit.ceil().max(1.0)),
            None => width.ceil(),
        };
        BarText {
            size: (clamped_width, height.round()),
            extent: ext,
            payload: TextPayload {
                text: spec.text,
                font_family: spec.font_family,
                font_size: spec.font_size,
                font_weight: spec.font_weight,
                italic: spec.italic,
                align: label.align,
                wrap: label.wrap,
                max_lines: label.max_lines,
                ellipsis: label.ellipsis,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: spec.single_pua_ink_center,
                color,
            },
        }
    }
}

pub fn marquee_offset_px(time_ms: u64, overflow_px: f32) -> f32 {
    if !overflow_px.is_finite() || overflow_px <= 0.5 || time_ms == 0 {
        return 0.0;
    }
    let pause_ms = 800.0_f32;
    let speed_px_per_s = 36.0_f32;
    let travel_ms = (overflow_px / speed_px_per_s) * 1000.0;
    let cycle_ms = pause_ms * 2.0 + travel_ms * 2.0;
    let t = (time_ms as f32) % cycle_ms;
    if t < pause_ms {
        0.0
    } else if t < pause_ms + travel_ms {
        overflow_px * ((t - pause_ms) / travel_ms)
    } else if t < pause_ms * 2.0 + travel_ms {
        overflow_px
    } else {
        overflow_px * (1.0 - (t - pause_ms * 2.0 - travel_ms) / travel_ms)
    }
}

pub(super) struct BarText {
    pub(super) size: (f32, f32),
    pub(super) extent: f32,
    payload: TextPayload,
}

impl BarText {
    pub(super) fn paint(&self, ops: &mut Vec<PaintOp>, rect: Rect, color: Option<ColorF>) {
        if rect.width > 0.0 && rect.height > 0.0 {
            ops.push(PaintOp::Text {
                rect: render_rect(rect),
                payload: TextPayload {
                    color: color.unwrap_or(self.payload.color),
                    ..self.payload.clone()
                },
                transform: Mat3::identity(),
            });
        }
    }

    pub(super) fn paint_scrolled(
        &self,
        ops: &mut Vec<PaintOp>,
        rect: Rect,
        offset_x: f32,
        color: Option<ColorF>,
    ) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        ops.push(PaintOp::PushClip {
            rect: render_rect(rect),
            radius: 0.0,
        });
        ops.push(PaintOp::Text {
            rect: render_rect(Rect {
                x: rect.x - offset_x,
                y: rect.y,
                width: self.size.0.max(rect.width),
                height: rect.height,
            }),
            payload: TextPayload {
                color: color.unwrap_or(self.payload.color),
                ..self.payload.clone()
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::PopClip);
    }

    pub(super) fn rasterize_rotated(&self, ccw: bool) -> Option<Texture> {
        let w = self.size.0.ceil().max(1.0) as u32;
        let h = self.size.1.ceil().max(1.0) as u32;
        let spec = TextSpec {
            text: self.payload.text.clone(),
            font_family: self.payload.font_family.clone(),
            font_size: self.payload.font_size,
            font_weight: self.payload.font_weight,
            italic: self.payload.italic,
            scale: 1.0,
            max_width: self.payload.ellipsis.then_some(w as f32),
            max_lines: self.payload.max_lines,
            wrap: false,
            word_wrap: false,
            ellipsis: self.payload.ellipsis,
            single_pua_ink_center: self.payload.single_pua_ink_center,
        };
        let color = self.payload.color;
        let run =
            with_exact_text(|engine| engine.rasterize_text(&spec, w as f32, h as f32, 0, 0, color));
        let dst_w = h;
        let dst_h = w;
        let mut rgba = vec![0_u8; dst_w as usize * dst_h as usize * 4];
        let cr = (color.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let cg = (color.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let cb = (color.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        let ca = color.a.clamp(0.0, 1.0);
        for ry in 0..run.height {
            let sy = run.offset_y + ry as i32;
            if sy < 0 || sy >= h as i32 {
                continue;
            }
            for rx in 0..run.width {
                let sx = run.offset_x + rx as i32;
                if sx < 0 || sx >= w as i32 {
                    continue;
                }
                let px = if run.is_rgba {
                    let i = (ry as usize * run.width as usize + rx as usize) * 4;
                    [
                        run.data[i],
                        run.data[i + 1],
                        run.data[i + 2],
                        run.data[i + 3],
                    ]
                } else {
                    let a = run.data[ry as usize * run.width as usize + rx as usize];
                    if a == 0 {
                        continue;
                    }
                    let out_a = (f32::from(a) * ca).round().clamp(0.0, 255.0) as u8;
                    [cr, cg, cb, out_a]
                };
                let (dx, dy) = if ccw {
                    (sy as u32, (w as i32 - 1 - sx) as u32)
                } else {
                    ((h as i32 - 1 - sy) as u32, sx as u32)
                };
                let dst_idx = (dy as usize * dst_w as usize + dx as usize) * 4;
                rgba[dst_idx..dst_idx + 4].copy_from_slice(&px);
            }
        }
        Texture::new(dst_w, dst_h, rgba)
    }
}

pub(super) enum Icon {
    Glyph(String, f32),
    Text(BarText, f32),
    Texture(Texture, f32),
}

impl Icon {
    pub(super) fn resolve(
        name: &str,
        size: f32,
        resources: &BarPaintResources<'_>,
    ) -> Option<Self> {
        if has_icon_glyph(name) {
            return Some(Self::Glyph(name.to_owned(), size));
        }
        resources
            .icon
            .and_then(|lookup| lookup(name, size.round().max(1.0) as u32))
            .map(|texture| Self::Texture(texture, size))
    }

    pub(super) fn resolve_native_first(
        pixmap_key: &str,
        name: Option<&str>,
        size: f32,
        resources: &BarPaintResources<'_>,
    ) -> Option<Self> {
        let px = size.round().max(1.0) as u32;
        if let Some(lookup) = resources.icon {
            if let Some(icon_name) = name.filter(|n| !n.is_empty() && *n != pixmap_key) {
                if let Some(texture) = lookup(icon_name, px) {
                    return Some(Self::Texture(texture, size));
                }
            }
            if let Some(texture) = lookup(pixmap_key, px) {
                return Some(Self::Texture(texture, size));
            }
        }
        name.and_then(|n| Self::resolve(n, size, resources))
            .or_else(|| Self::resolve("apps", size, resources))
    }

    pub(super) fn size(&self) -> f32 {
        match self {
            Self::Glyph(_, size) | Self::Text(_, size) | Self::Texture(_, size) => size.round(),
        }
    }
}

pub(super) fn glyph_op(ops: &mut Vec<PaintOp>, icon: &Icon, rect: Rect, color: ColorF) {
    match icon {
        Icon::Glyph(name, size) => ops.push(PaintOp::Glyph {
            rect: render_rect(rect),
            payload: GlyphPayload {
                name: name.clone(),
                size: *size,
                color,
            },
            transform: Mat3::identity(),
        }),
        Icon::Text(text, _) => text.paint(
            ops,
            Rect {
                x: rect.x + (rect.width - text.size.0) * 0.5,
                y: rect.y + (rect.height - text.size.1) * 0.5,
                width: text.size.0,
                height: text.size.1,
            },
            Some(color),
        ),
        Icon::Texture(texture, _) => ops.push(PaintOp::Image {
            rect: render_rect(rect),
            texture: texture.clone(),
            style: ImageStyle {
                fit_mode: ImageFitMode::Contain,
                ..ImageStyle::default()
            },
            transform: Mat3::identity(),
        }),
    }
}

fn group_for<'a>(
    bar: &'a BarConfig,
    names: &[String],
    widget: &dyn BarWidget,
) -> Option<&'a BarCapsuleGroupStyle> {
    let explicit = &widget.options().capsule.group;
    if !explicit.is_empty() {
        return find_bar_capsule_group_style(bar, explicit).filter(|group| group.enabled);
    }
    let active = |name: &String| find_bar_capsule_group_style(bar, capsule_group_token_id(name));
    let has_tokens = names
        .iter()
        .any(|name| !capsule_group_token_id(name).is_empty());
    let matches = |group: &&BarCapsuleGroupStyle| {
        group.enabled
            && group
                .members
                .iter()
                .any(|name| name == widget.config_name())
    };
    if has_tokens {
        names.iter().filter_map(active).find(matches)
    } else if [&bar.start_widgets, &bar.center_widgets, &bar.end_widgets]
        .into_iter()
        .flatten()
        .any(|name| !capsule_group_token_id(name).is_empty())
    {
        None
    } else {
        bar.widget_capsule_groups.iter().find(matches)
    }
}

struct PaintState<'a> {
    axes: Axes,
    config: &'a BarConfig,
    resources: &'a BarPaintResources<'a>,
    capsule_cross: f32,
    usable_cross: f32,
    hovered: Option<&'a (usize, Option<String>)>,
    motion: BarMotion,
}

struct Member<'a> {
    index: usize,
    cap: WidgetBarCapsuleSpec,
    scale: f32,
    group: bool,
    anchor: bool,
    no_gap: bool,
    grow: bool,
    interactive: bool,
    hover: bool,
    hover_title_scroll: bool,
    tooltip: bool,
    visible: bool,
    foreground: ColorF,
    icon_color: ColorF,
    view: &'a WidgetView,
    content: Content<'a>,
    len: f32,
    cross: f32,
}

#[derive(Default)]
enum Content<'a> {
    #[default]
    Empty,
    Workspaces(Box<workspaces::Layout<'a>>),
    Inline(Vec<Slot<'a>>),
}

struct Slot<'a> {
    start: f32,
    size: (f32, f32),
    ink: Ink,
    sub: Option<(&'a str, &'a str)>,
}

enum Ink {
    Icon(Icon),
    Text(BarText),
    ScrolledText {
        text: BarText,
        offset_px: f32,
    },
    VerticalText {
        texture: Texture,
        full_len: f32,
        cross: f32,
        ccw: bool,
        offset_px: f32,
    },
    Tray(Icon, bool),
    Spectrum(f32),
    Progress {
        fraction: f32,
        muted: bool,
    },
}

impl Slot<'_> {
    fn paint(
        &self,
        ops: &mut Vec<PaintOp>,
        rect: Rect,
        state: &PaintState<'_>,
        tint: ColorF,
        hovered: bool,
    ) {
        let palette = state.resources.palette;
        match &self.ink {
            Ink::Icon(icon) => glyph_op(ops, icon, rect, tint),
            Ink::Text(text) => text.paint(ops, rect, None),
            Ink::ScrolledText { text, offset_px } => {
                text.paint_scrolled(ops, rect, *offset_px, None);
            }
            Ink::VerticalText {
                texture,
                full_len,
                cross,
                ccw,
                offset_px,
            } => {
                if rect.width <= 0.0 || rect.height <= 0.0 {
                    return;
                }
                ops.push(PaintOp::PushClip {
                    rect: render_rect(rect),
                    radius: 0.0,
                });
                let y = if *ccw {
                    rect.y + rect.height - *full_len + *offset_px
                } else {
                    rect.y - *offset_px
                };
                ops.push(PaintOp::Image {
                    rect: render_rect(Rect {
                        x: rect.x,
                        y,
                        width: *cross,
                        height: *full_len,
                    }),
                    texture: texture.clone(),
                    style: ImageStyle {
                        fit_mode: ImageFitMode::Stretch,
                        ..ImageStyle::default()
                    },
                    transform: Mat3::identity(),
                });
                ops.push(PaintOp::PopClip);
            }
            Ink::Tray(icon, attention) => {
                if hovered && state.config.hover_highlight {
                    let pad = 3.0;
                    let hover_box = Rect {
                        x: rect.x - pad,
                        y: rect.y - pad,
                        width: rect.width + 2.0 * pad,
                        height: rect.height + 2.0 * pad,
                    };
                    pill(
                        ops,
                        hover_box,
                        f32::INFINITY,
                        tint.with_alpha(HOVER_ALPHA),
                        None,
                    );
                }
                glyph_op(ops, icon, rect, tint);
                if *attention {
                    let d = TRAY_ATTENTION_DOT_SIZE.min(rect.width.min(rect.height));
                    pill(
                        ops,
                        Rect {
                            x: rect.x + rect.width - d,
                            y: rect.y,
                            width: d,
                            height: d,
                        },
                        d * 0.5,
                        color(palette, ColorSpec::Role(ColorRole::Error)),
                        None,
                    );
                }
            }
            Ink::Spectrum(level) => {
                let axes = state.axes;
                let (main, cross) = axes.position(rect);
                let len = axes.main(self.size);
                let thickness = axes.cross(self.size);
                let level = level.clamp(0.0, 1.0);
                let rect = axes.rect(
                    main,
                    cross + thickness * (1.0 - level),
                    len,
                    thickness * level,
                );
                pill(ops, rect, Style::RADIUS_SM, tint, None);
            }
            Ink::Progress { fraction, muted } => {
                let track = color(
                    state.resources.palette,
                    ColorSpec::Role(ColorRole::SurfaceContainerHighest),
                );
                let fill_color = if *muted {
                    color(
                        state.resources.palette,
                        ColorSpec::Role(ColorRole::OnSurfaceVariant),
                    )
                } else {
                    tint
                };
                let radius = (rect.height.min(rect.width) * 0.5).max(1.0);
                pill(ops, rect, radius, track, None);
                let frac = fraction.clamp(0.0, 1.0);
                if frac > 0.001 {
                    let fill_rect = if state.axes.vertical {
                        let h = (rect.height * frac).max(radius * 2.0).min(rect.height);
                        Rect {
                            x: rect.x,
                            y: rect.y + rect.height - h,
                            width: rect.width,
                            height: h,
                        }
                    } else {
                        let w = (rect.width * frac).max(radius * 2.0).min(rect.width);
                        Rect {
                            x: rect.x,
                            y: rect.y,
                            width: w,
                            height: rect.height,
                        }
                    };
                    pill(ops, fill_rect, radius, fill_color, None);
                }
            }
        }
    }
}

fn inline_slot<'a>(
    slots: &mut Vec<Slot<'a>>,
    axes: Axes,
    size: (f32, f32),
    ink: Ink,
    gap: f32,
    sub: Option<(&'a str, &'a str)>,
) {
    let start = slots
        .last()
        .map_or(0.0, |last| last.start + axes.main(last.size) + gap);
    slots.push(Slot {
        start,
        size,
        ink,
        sub,
    });
}

impl<'a> Member<'a> {
    #[allow(clippy::too_many_arguments)]
    fn measure(
        index: usize,
        widget: &dyn BarWidget,
        view: &'a WidgetView,
        config: Option<&WidgetConfig>,
        group: Option<&BarCapsuleGroupStyle>,
        snapshot: &BarSnapshot,
        style: &ThemeStyle,
        state: &PaintState<'_>,
    ) -> Self {
        let axes = state.axes;
        let bar = state.config;
        let options = widget.options();
        let kind = widget.widget_type();
        let flag = |key, default| config.map_or(default, |c| c.get_bool(key, default));
        let cfg_text = |key, default| config.map_or(default, |c| c.get_string(key, default));
        let cfg_color = |key| config.and_then(|c| c.get_optional_color_spec(key).ok().flatten());
        let scale = resolve_widget_content_scale(bar.scale, config)
            .unwrap_or(bar.scale)
            .max(0.1);
        let font_family = cfg_text("font_family", "");
        let font_weight = config
            .and_then(|c| c.find_setting("font_weight"))
            .and_then(|v| v.as_i64())
            .unwrap_or(i64::from(bar.font_weight));
        let settings = Settings {
            scale,
            font_scale: (resolve_widget_font_scale(bar.font_scale, config)
                .unwrap_or(bar.font_scale)
                * scale
                * style.typography_scale)
                .max(0.1),
            font_family: if !font_family.is_empty() {
                font_family
            } else {
                bar.font_family
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(state.resources.font_family)
            },
            font_weight: font_weight.clamp(600, 900) as u16,
        };
        let cap = group.map_or_else(
            || {
                if config.is_none() && options.capsule.enabled {
                    options.capsule.clone()
                } else {
                    resolve_widget_bar_capsule_spec(bar, config)
                        .unwrap_or_else(|_| options.capsule.clone())
                }
            },
            |group| capsule_spec_from_group(bar, group),
        );
        let palette = state.resources.palette;
        let foreground = color(
            palette,
            cfg_color("color")
                .or(options.color)
                .or(cap.foreground)
                .or(bar.widget_color)
                .unwrap_or(ColorSpec::Role(ColorRole::OnSurface)),
        );
        let label_color = view
            .accent_override
            .map_or(foreground, |accent| color(palette, accent));
        let icon_color = view.accent_override.map_or_else(
            || {
                color(
                    palette,
                    cfg_color("icon_color")
                        .or(options.icon_color)
                        .or(cfg_color("color"))
                        .or(options.color)
                        .or(cap.foreground)
                        .or(bar.widget_icon_color)
                        .or(bar.widget_color)
                        .unwrap_or(ColorSpec::Role(ColorRole::OnSurface)),
                )
            },
            |accent| color(palette, accent),
        );
        let interactive = flag("interactive", !options.non_interactive)
            && !view.click_through
            && kind != "spacer";
        let hidden_by_state = match kind {
            "bluetooth" => {
                let adapter_present = snapshot.bluetooth_adapter_present
                    || snapshot.bluetooth_powered
                    || snapshot.bluetooth_connected;
                !adapter_present
                    || !snapshot.bluetooth_powered && flag("hide_when_adapter_off", false)
                    || !snapshot.bluetooth_connected && flag("hide_when_no_connected_device", false)
            }
            "battery" => {
                snapshot.battery_plugged && flag("hide_when_plugged", false)
                    || snapshot.battery_percent == Some(100) && flag("hide_when_full", false)
            }
            _ => false,
        };
        let mut visible =
            view.visible && (flag("enabled", true) || view.active) && !hidden_by_state;
        let (content, len, cross, hover_title_scroll) = if visible && kind == "workspaces" {
            let layout = workspaces::Layout::measure(
                &view.sub_items,
                config,
                snapshot,
                axes,
                &settings,
                state.resources,
                cap.radius.map(|r| r * scale),
                bar.hover_highlight,
                state.motion,
            );
            let len = axes.main(layout.size());
            let cross = axes.cross(layout.size());
            (Content::Workspaces(Box::new(layout)), len, cross, false)
        } else if visible {
            let mut slots = Vec::new();
            let icon_size = if kind == "active_window" {
                config
                    .and_then(|c| c.find_setting("icon_size"))
                    .and_then(|v| v.as_f64())
                    .map_or(Style::BASE_GLYPH_SIZE, |v| (v as f32).clamp(8.0, 64.0))
                    * scale
            } else {
                Style::BASE_GLYPH_SIZE * scale
            };
            let font_size = if axes.vertical {
                Style::FONT_SIZE_CAPTION
            } else {
                Style::FONT_SIZE_BODY
            };
            let gap = Style::SPACE_XS * scale;
            let default_glyph = match (kind, view.icon.as_deref()) {
                ("launcher", Some("apps")) => Some("search"),
                ("control-center" | "control_center", Some("sliders")) => Some("kaze-shell"),
                (_, glyph) => glyph,
            };
            let selected_glyph = cfg_text("glyph", "");
            let icon_name = if selected_glyph.is_empty() {
                default_glyph
            } else {
                Some(selected_glyph)
            };
            let icon_name = icon_name.filter(|name| {
                !name.is_empty() && flag("show_glyph", flag("show_icon", options.show_icon))
            });
            let icon_name = icon_name.filter(|_| {
                kind != "battery" || !matches!(cfg_text("display_mode", "icon"), "none" | "graphic")
            });
            let vertical_icon_only_default = axes.vertical
                && matches!(
                    kind,
                    "network"
                        | "bluetooth"
                        | "battery"
                        | "volume"
                        | "brightness"
                        | "power_profile"
                        | "privacy"
                        | "weather"
                );
            let default_show_label =
                options.show_label && kind != "bluetooth" && !vertical_icon_only_default;
            let label = if flag("show_label", default_show_label) {
                let custom = cfg_text(
                    "custom_label",
                    options.custom_label.as_deref().unwrap_or(""),
                );
                if custom.is_empty() {
                    view.label.as_deref()
                } else {
                    Some(custom)
                }
            } else {
                None
            };
            let label = label.filter(|s| !s.is_empty()).filter(|_| {
                if kind == "lock_keys" && !view.sub_items.is_empty() {
                    return false;
                }
                if kind == "media" && flag("album_art_only", false) {
                    return false;
                }
                let muted = if cfg_text("device", "output") == "input" {
                    snapshot.mic_muted
                } else {
                    snapshot.volume_muted
                };
                !(kind == "volume" && muted && flag("hide_label_when_muted", false))
            });
            let image = cfg_text("image", "");
            let icon = icon_name.and_then(|name| {
                let image = (!image.is_empty())
                    .then(|| Icon::resolve(image, icon_size, state.resources))
                    .flatten();
                image
                    .or_else(|| Icon::resolve(name, icon_size, state.resources))
                    .or_else(|| {
                        kaze_render::text::exact::is_single_pua_scalar(name).map(|_| {
                            Icon::Text(
                                settings.text(name, Style::BASE_GLYPH_SIZE, icon_color),
                                icon_size,
                            )
                        })
                    })
                    .or_else(|| Icon::resolve("apps", icon_size, state.resources))
            });
            let icon_slot = icon.map(|i| ((i.size(), i.size()), Ink::Icon(i)));
            let vertical_clock_format = if axes.vertical && kind == "clock" {
                let vf = cfg_text("vertical_format", "");
                if !vf.is_empty() && snapshot.unix_seconds > 0 {
                    Some(crate::widgets_system::format_unix_strftime_tz(
                        vf,
                        snapshot.unix_seconds,
                        cfg_text("timezone", ""),
                        snapshot.clock_utc_offset_secs,
                    ))
                } else {
                    None
                }
            } else {
                None
            };
            let stacked_clock = axes.vertical
                && kind == "clock"
                && (vertical_clock_format.is_some()
                    || label.is_some_and(|text| {
                        crate::widgets_system::split_vertical_clock_tokens(text).len() >= 2
                    }));
            let compact_vertical = axes.vertical && kind == "media" && icon_slot.is_some();
            let title_scroll = cfg_text("title_scroll", "none");
            let hover_title_scroll =
                visible && matches!(kind, "active_window" | "media") && title_scroll == "on_hover";
            let is_widget_hovered = state.hovered.is_some_and(|(i, _)| *i == index);
            let scrolling_active = matches!(kind, "active_window" | "media")
                && (title_scroll == "always" || (title_scroll == "on_hover" && is_widget_hovered));
            let marquee_time_ms = if title_scroll == "on_hover" {
                snapshot
                    .marquee_hover_time_ms
                    .unwrap_or(snapshot.marquee_time_ms)
            } else {
                snapshot.marquee_time_ms
            };
            let configured_max_len = config
                .and_then(|c| c.find_setting("max_length"))
                .and_then(|v| v.as_f64())
                .map(|v| (v as f32) * scale);
            let effective_max_len = configured_max_len.or(match kind {
                "active_window" => Some(240.0 * scale),
                "media" => Some(200.0 * scale),
                "network" => Some(160.0 * scale),
                "bluetooth" => Some(140.0 * scale),
                "privacy" => Some(160.0 * scale),
                _ => None,
            });
            let max_cross_w = if cap.enabled {
                (state.capsule_cross - 4.0).max(12.0)
            } else {
                (state.usable_cross - 4.0).max(12.0)
            };
            let icon_reserved = icon_slot.as_ref().map_or(0.0, |((w, _), _)| *w + gap);
            let max_text_len = effective_max_len.map(|len| (len - icon_reserved).max(1.0));
            let label_slots: Vec<((f32, f32), Ink)> = if stacked_clock {
                let source = vertical_clock_format
                    .as_deref()
                    .or(label)
                    .unwrap_or_default();
                let lines: Vec<String> = if source.contains('\n') {
                    source
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .collect()
                } else {
                    crate::widgets_system::split_vertical_clock_tokens(source)
                };
                lines
                    .into_iter()
                    .map(|part| {
                        let text = settings.text(&part, font_size, label_color);
                        let text = if text.size.0 > max_cross_w {
                            settings.text_ellipsized(&part, font_size, label_color, max_cross_w)
                        } else {
                            text
                        };
                        (text.size, Ink::Text(text))
                    })
                    .collect()
            } else if compact_vertical {
                Vec::new()
            } else if axes.vertical && matches!(kind, "active_window" | "media") {
                let default_ccw = state.config.position != "right";
                let ccw = if kind == "active_window" && flag("invert_rotation", false) {
                    !default_ccw
                } else {
                    default_ccw
                };
                label
                    .filter(|s| !s.is_empty())
                    .and_then(|label| {
                        let raw_text = settings.text(label, font_size, label_color);
                        let text = if !scrolling_active {
                            if let Some(max_len) = max_text_len.filter(|m| raw_text.size.0 > *m) {
                                settings.text_ellipsized(label, font_size, label_color, max_len)
                            } else {
                                raw_text
                            }
                        } else {
                            raw_text
                        };
                        let full_len = text.size.0.ceil().max(1.0);
                        let cross = text.size.1.ceil().max(1.0);
                        let visible_len = max_text_len.map_or(full_len, |m| full_len.min(m));
                        let overflow = (full_len - visible_len).max(0.0);
                        let offset_px = if scrolling_active && overflow > 0.5 {
                            marquee_offset_px(marquee_time_ms, overflow)
                        } else {
                            0.0
                        };
                        text.rasterize_rotated(ccw).map(|texture| {
                            (
                                (cross, visible_len),
                                Ink::VerticalText {
                                    texture,
                                    full_len,
                                    cross,
                                    ccw,
                                    offset_px,
                                },
                            )
                        })
                    })
                    .into_iter()
                    .collect()
            } else {
                label
                    .filter(|s| !s.is_empty())
                    .map(|label| {
                        let text = settings.text(label, font_size, label_color);
                        if axes.vertical {
                            if text.size.0 > max_cross_w {
                                let ellipsized = settings.text_ellipsized(
                                    label,
                                    font_size,
                                    label_color,
                                    max_cross_w,
                                );
                                (ellipsized.size, Ink::Text(ellipsized))
                            } else {
                                (text.size, Ink::Text(text))
                            }
                        } else if let Some(max_w) = max_text_len.filter(|m| text.size.0 > *m) {
                            if scrolling_active {
                                let overflow = (text.size.0 - max_w).max(0.0);
                                let offset_px = if overflow > 0.5 {
                                    marquee_offset_px(marquee_time_ms, overflow)
                                } else {
                                    0.0
                                };
                                ((max_w, text.size.1), Ink::ScrolledText { text, offset_px })
                            } else {
                                let ellipsized =
                                    settings.text_ellipsized(label, font_size, label_color, max_w);
                                (ellipsized.size, Ink::Text(ellipsized))
                            }
                        } else {
                            (text.size, Ink::Text(text))
                        }
                    })
                    .into_iter()
                    .collect()
            };
            let after = cfg_text(
                "glyph_position",
                if options.glyph_position == GlyphPosition::After {
                    "after"
                } else {
                    "before"
                },
            ) == "after";
            let ordered: Vec<((f32, f32), Ink)> = if after {
                label_slots.into_iter().chain(icon_slot).collect()
            } else {
                icon_slot.into_iter().chain(label_slots).collect()
            };
            for (size, ink) in ordered {
                let slot_gap = if stacked_clock { gap * 0.5 } else { gap };
                inline_slot(&mut slots, axes, size, ink, slot_gap, None);
            }
            let stack_pad = if stacked_clock && !slots.is_empty() {
                (4.0 * scale).round()
            } else {
                0.0
            };
            if stack_pad > 0.0 {
                for slot in &mut slots {
                    slot.start += stack_pad;
                }
            }
            for item in &view.sub_items {
                let sub = Some((item.id.as_str(), item.tooltip.as_str()));
                match &item.kind {
                    WidgetSubItemKind::Tray {
                        id,
                        attention,
                        prefer_native_icon,
                        ..
                    } => {
                        let nominal = config.map_or(f64::from(Style::BASE_GLYPH_SIZE), |c| {
                            c.get_double("icon_size", f64::from(Style::BASE_GLYPH_SIZE))
                        }) as f32;
                        let size = (nominal * scale).max(1.0);
                        let gap = bar.widget_spacing.max(0) as f32
                            + if flag("match_adjacent_spacing", false) && cap.enabled {
                                2.0 * cap.padding * scale
                            } else {
                                0.0
                            };
                        let resolved = if *prefer_native_icon {
                            Icon::resolve_native_first(
                                &format!("tray-pixmap:{id}"),
                                item.icon.as_deref(),
                                size,
                                state.resources,
                            )
                        } else {
                            Icon::resolve(
                                item.icon.as_deref().unwrap_or("apps"),
                                size,
                                state.resources,
                            )
                            .or_else(|| Icon::resolve("apps", size, state.resources))
                        };
                        if let Some(icon) = resolved {
                            inline_slot(
                                &mut slots,
                                axes,
                                (icon.size(), icon.size()),
                                Ink::Tray(icon, *attention),
                                gap,
                                sub,
                            );
                        }
                    }
                    WidgetSubItemKind::SpectrumBar { level } => {
                        inline_slot(
                            &mut slots,
                            axes,
                            axes.xy(gap, icon_size),
                            Ink::Spectrum(*level),
                            gap * 0.5,
                            None,
                        );
                    }
                    WidgetSubItemKind::ProgressBar { fraction, muted } => {
                        let bar_len = (44.0 * scale).round();
                        let bar_thick = (4.0 * scale).round().max(3.0);
                        inline_slot(
                            &mut slots,
                            axes,
                            axes.xy(bar_len, bar_thick),
                            Ink::Progress {
                                fraction: *fraction,
                                muted: *muted,
                            },
                            gap,
                            None,
                        );
                    }
                    WidgetSubItemKind::LockKey { active } => {
                        let tint = if *active {
                            color(palette, ColorSpec::Role(ColorRole::Primary))
                        } else {
                            color(palette, ColorSpec::Role(ColorRole::OnSurfaceVariant))
                        };
                        let text = settings.text(&item.label, font_size, tint);
                        inline_slot(&mut slots, axes, text.size, Ink::Text(text), gap, sub);
                    }
                    WidgetSubItemKind::Task { active, urgent, .. } => {
                        let tint = if *urgent {
                            color(palette, ColorSpec::Role(ColorRole::Error))
                        } else if *active {
                            color(palette, ColorSpec::Role(ColorRole::Primary))
                        } else {
                            label_color
                        };
                        let resolved_icon = item.icon.as_deref().and_then(|name| {
                            Icon::resolve(name, icon_size, state.resources).or_else(|| {
                                (kind == "taskbar" && axes.vertical)
                                    .then(|| {
                                        Icon::resolve("app-window", icon_size, state.resources)
                                    })
                                    .flatten()
                            })
                        });
                        if let Some(icon) = resolved_icon {
                            if kind == "screenshot" && !slots.is_empty() {
                                if let Some(last) = slots.last_mut() {
                                    last.sub = sub;
                                }
                            } else {
                                inline_slot(
                                    &mut slots,
                                    axes,
                                    (icon.size(), icon.size()),
                                    Ink::Icon(icon),
                                    gap,
                                    sub,
                                );
                                let show_title =
                                    flag("show_window_title", !flag("group_by_workspace", false));
                                if kind == "taskbar"
                                    && show_title
                                    && !axes.vertical
                                    && !item.label.is_empty()
                                {
                                    let max_task_w = 160.0 * scale;
                                    let text = settings.text(&item.label, font_size, tint);
                                    let text = if text.size.0 > max_task_w {
                                        settings.text_ellipsized(
                                            &item.label,
                                            font_size,
                                            tint,
                                            max_task_w,
                                        )
                                    } else {
                                        text
                                    };
                                    inline_slot(
                                        &mut slots,
                                        axes,
                                        text.size,
                                        Ink::Text(text),
                                        gap * 0.5,
                                        sub,
                                    );
                                }
                            }
                        } else if !item.label.is_empty() {
                            if axes.vertical && kind == "taskbar" {
                                if let Some(fallback_icon) =
                                    Icon::resolve("app-window", icon_size, state.resources)
                                {
                                    inline_slot(
                                        &mut slots,
                                        axes,
                                        (fallback_icon.size(), fallback_icon.size()),
                                        Ink::Icon(fallback_icon),
                                        gap,
                                        sub,
                                    );
                                }
                            } else {
                                let text = settings.text(&item.label, font_size, tint);
                                inline_slot(&mut slots, axes, text.size, Ink::Text(text), gap, sub);
                            }
                        }
                    }
                    WidgetSubItemKind::Workspace { .. } => {}
                }
            }
            let raw_len = slots
                .last()
                .map_or(0.0, |last| last.start + axes.main(last.size) + stack_pad);
            let len = if kind == "active_window" && !axes.vertical {
                let max_l = effective_max_len.unwrap_or(f32::INFINITY);
                let min_l = config
                    .and_then(|c| c.find_setting("min_length"))
                    .and_then(|v| v.as_f64())
                    .map_or(0.0, |v| (v as f32).max(0.0) * scale)
                    .min(max_l);
                raw_len.clamp(min_l, max_l)
            } else {
                raw_len
            };
            let cross = slots
                .iter()
                .map(|slot| axes.cross(slot.size))
                .fold(0.0, f32::max);
            let content = if slots.is_empty() {
                Content::Empty
            } else {
                Content::Inline(slots)
            };
            (content, len, cross, hover_title_scroll)
        } else {
            (Content::Empty, 0.0, 0.0, false)
        };
        let len = len.max(view.min_length.unwrap_or(0.0));
        visible &= len > 0.0 || view.expands_in_lane;
        let hover = interactive
            && kind != "workspaces"
            && kind != "tray"
            && kind != "audio-visualizer"
            && kind != "spacer"
            && (kind != "text" || view.wants_hover_highlight);
        Self {
            index,
            group: group.is_some() || !cap.group.is_empty(),
            cap,
            scale,
            len,
            cross,
            visible,
            content,
            view,
            interactive,
            hover,
            hover_title_scroll,
            foreground,
            icon_color,
            tooltip: flag("show_tooltip", options.show_tooltip && bar.show_tooltip),
            grow: view.expands_in_lane,
            no_gap: view.no_gap_around_me,
            anchor: flag("anchor", false),
        }
    }

    fn has_ink(&self) -> bool {
        self.cross > 0.0 && self.len > 0.0
    }

    fn paint(
        &self,
        ops: &mut Vec<PaintOp>,
        hits: &mut Vec<ParityBarHit>,
        state: &PaintState<'_>,
        rect: Rect,
        clip: Rect,
    ) {
        let axes = state.axes;
        let (start, cross) = axes.position(rect);
        let middle = cross + axes.cross((rect.width, rect.height)) * 0.5;
        let hovered = state
            .hovered
            .filter(|(index, _)| *index == self.index)
            .and_then(|(_, sub)| sub.as_deref());
        let hovered = self.interactive.then_some(hovered).flatten();
        let sub_hit = |hits: &mut Vec<ParityBarHit>, rect, id: &str, tooltip: Option<String>| {
            if self.interactive {
                if let Some(rect) = clip_rect(rect, clip) {
                    hits.push(ParityBarHit {
                        rect,
                        widget: self.index,
                        sub_item: Some(id.to_owned()),
                        tooltip: if self.tooltip { tooltip } else { None },
                    });
                }
            }
        };
        match &self.content {
            Content::Workspaces(layout) => {
                for (rect, item, tooltip) in layout.paint(
                    ops,
                    axes,
                    rect,
                    state.resources.palette,
                    hovered,
                    self.foreground,
                ) {
                    sub_hit(hits, rect, &item.id, tooltip);
                }
            }
            Content::Inline(slots) => {
                let used = slots
                    .last()
                    .map_or(0.0, |last| last.start + axes.main(last.size));
                let extra = (self.len - used).max(0.0) * 0.5;
                for slot in slots {
                    let slot_start = start + (extra + slot.start).round();
                    let len = axes.main(slot.size);
                    let slot_cross = axes.cross(slot.size);
                    let slot_rect = axes.rect(
                        slot_start,
                        cross + (middle - cross - slot_cross * 0.5).round(),
                        len,
                        slot_cross,
                    );
                    slot.paint(
                        ops,
                        slot_rect,
                        state,
                        self.icon_color,
                        slot.sub.is_some_and(|(id, _)| hovered == Some(id)),
                    );
                    if let Some((id, tooltip)) = slot.sub {
                        sub_hit(
                            hits,
                            slot_rect,
                            id,
                            (!tooltip.is_empty()).then(|| tooltip.to_owned()),
                        );
                    }
                }
            }
            Content::Empty => {}
        }
    }
}

struct Run<'a> {
    members: Vec<(f32, Member<'a>)>,
    padding: f32,
    width: f32,
    cross: f32,
    grouped: bool,
    cap: WidgetBarCapsuleSpec,
    scale: f32,
    ink: bool,
    accordion: bool,
    accordion_expanded: bool,
    group_key: usize,
    reveal_len: f32,
    content_offset: f32,
}

impl<'a> Run<'a> {
    fn new(
        mut members: Vec<Member<'a>>,
        spacing: f32,
        hovered: Option<&(usize, Option<String>)>,
        frame: BarFrame<'_>,
        palette: &Palette,
    ) -> Option<Self> {
        let first = members.first()?;
        let group_key = first.index;
        let cap = first.cap.clone();
        let scale = first.scale;
        let grouped = members.len() > 1;
        let acrylic = color(palette, cap.fill).a * cap.opacity > 0.0
            || cap
                .border
                .is_some_and(|c| color(palette, c).a > 0.0 && cap.border_width > 0.0);
        let ink = cap.enabled && acrylic && members.iter().any(|m| m.visible && m.has_ink());
        let padding = if ink {
            cap.padding.max(0.0) * scale
        } else {
            0.0
        };
        members.retain(|m| m.visible);
        if members.is_empty() {
            return None;
        }
        let accordion = ink && grouped && cap.accordion && members.len() > 1;
        let accordion_start = accordion && cap.accordion_direction == BarAccordionDirection::Start;
        if accordion_start {
            members.rotate_left(1);
        }
        let accordion_expanded = accordion
            && hovered.is_some_and(|(index, _)| members.iter().any(|m| *index == m.index));
        let inner_gap = cap.widget_spacing.unwrap_or(spacing).max(0.0);
        let mut cursor = 0.0;
        let mut cross: f32 = 0.0;
        let mut laid_out = Vec::with_capacity(members.len());
        for member in members {
            if let Some((_, prev)) = laid_out.last() {
                let prev: &Member<'_> = prev;
                if !prev.no_gap && !member.no_gap {
                    cursor += inner_gap;
                }
            }
            let start = cursor;
            cursor += member.len;
            cross = cross.max(member.cross);
            laid_out.push((start, member));
        }
        let full_main = cursor;
        let (reveal_len, width, content_offset) = if accordion {
            let visible_idx = if accordion_start {
                laid_out.len() - 1
            } else {
                0
            };
            let vis_main = laid_out[visible_idx].1.len;
            let progress = frame
                .values()
                .find(|(id, _)| *id == group_key)
                .map(|(_, p)| p)
                .or(frame.motion.accordion_progress)
                .unwrap_or(if accordion_expanded { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0);
            let reveal = (vis_main + (full_main - vis_main) * progress).ceil();
            let shell_w = reveal + 2.0 * padding;
            let offset = if accordion_start {
                shell_w - padding - full_main
            } else {
                padding
            };
            (reveal, shell_w, offset)
        } else {
            (full_main, full_main + 2.0 * padding, padding)
        };
        Some(Self {
            members: laid_out,
            padding,
            width,
            cross,
            cap,
            scale,
            grouped,
            ink,
            accordion,
            accordion_expanded,
            group_key,
            reveal_len,
            content_offset,
        })
    }

    fn grow(&self) -> bool {
        !self.grouped && self.members.first().is_some_and(|(_, m)| m.grow)
    }
    fn no_gap(&self) -> bool {
        !self.ink && !self.grouped && self.members.first().is_some_and(|(_, m)| m.no_gap)
    }
}

struct Lane<'a> {
    runs: Vec<(f32, Run<'a>)>,
    len: f32,
}

impl<'a> Lane<'a> {
    fn new(
        members: Vec<Member<'a>>,
        spacing: f32,
        hovered: Option<&(usize, Option<String>)>,
        frame: BarFrame<'_>,
        palette: &Palette,
    ) -> Self {
        let mut members = members.into_iter().peekable();
        let mut runs: Vec<(f32, Run<'a>)> = Vec::new();
        let mut cursor = 0.0;
        while let Some(first) = members.next() {
            let mut same = vec![first];
            while members.peek().is_some_and(|m| {
                let first = &same[0];
                first.group
                    && m.group
                    && first.cap.enabled
                    && m.cap.enabled
                    && !m.anchor
                    && !first.anchor
                    && m.cap.group == first.cap.group
            }) {
                if let Some(next) = members.next() {
                    same.push(next);
                }
            }
            if let Some(run) = Run::new(same, spacing, hovered, frame, palette) {
                if runs
                    .last()
                    .is_some_and(|(_, last)| !last.no_gap() && !run.no_gap())
                {
                    cursor += spacing;
                }
                let start = cursor;
                cursor += run.width;
                runs.push((start, run));
            }
        }
        Self { runs, len: cursor }
    }

    fn grows(&self) -> bool {
        self.runs.iter().any(|(_, run)| run.grow())
    }

    fn shrink_to_fit(&mut self, max_space: f32, axes: Axes) {
        if axes.vertical || max_space <= 0.0 || self.len <= max_space {
            return;
        }
        let excess = self.len - max_space;
        let mut total_avail = 0.0_f32;
        for (_, run) in &self.runs {
            for (_, member) in &run.members {
                let min_w = 24.0 * member.scale;
                if let Content::Inline(slots) = &member.content {
                    for slot in slots {
                        if matches!(
                            slot.ink,
                            Ink::Text(_) | Ink::ScrolledText { offset_px: 0.0, .. }
                        ) {
                            total_avail += (slot.size.0 - min_w).max(0.0);
                        }
                    }
                }
            }
        }
        if total_avail <= 0.5 {
            return;
        }
        let ratio = (excess / total_avail).min(1.0);
        let mut run_shift = 0.0_f32;
        for (run_start, run) in &mut self.runs {
            *run_start -= run_shift;
            let mut member_shift = 0.0_f32;
            for (member_offset, member) in &mut run.members {
                *member_offset -= member_shift;
                let min_w = 24.0 * member.scale;
                if let Content::Inline(slots) = &mut member.content {
                    let mut slot_shift = 0.0_f32;
                    for slot in slots.iter_mut() {
                        slot.start -= slot_shift;
                        let shrinkable = matches!(
                            slot.ink,
                            Ink::Text(_) | Ink::ScrolledText { offset_px: 0.0, .. }
                        );
                        if !shrinkable {
                            continue;
                        }
                        let avail = (slot.size.0 - min_w).max(0.0);
                        let cut = (avail * ratio).ceil().min(avail);
                        if cut <= 0.0 {
                            continue;
                        }
                        let next_w = (slot.size.0 - cut).max(1.0);
                        let actual_cut = slot.size.0 - next_w;
                        slot.size.0 = next_w;
                        match &mut slot.ink {
                            Ink::Text(bt) => {
                                bt.size.0 = next_w;
                                bt.payload.ellipsis = true;
                            }
                            Ink::ScrolledText { text, .. } => {
                                text.size.0 = next_w;
                                text.payload.ellipsis = true;
                            }
                            _ => {}
                        }
                        slot_shift += actual_cut;
                    }
                    if slot_shift > 0.0 {
                        member.len = (member.len - slot_shift).max(0.0);
                        member_shift += slot_shift;
                    }
                }
            }
            if member_shift > 0.0 {
                run.width = (run.width - member_shift).max(0.0);
                run_shift += member_shift;
            }
        }
        self.len = (self.len - run_shift).max(0.0);
    }

    fn stretch(&mut self, space: f32) {
        let growers = self.runs.iter().filter(|(_, run)| run.grow()).count();
        if growers == 0 || space <= self.len {
            return;
        }
        let each = (space - self.len) / growers as f32;
        let mut offset = 0.0;
        for (start, run) in &mut self.runs {
            *start += offset;
            if run.grow() {
                run.width += each;
                if let Some((_, member)) = run.members.first_mut() {
                    member.len += each;
                }
                offset += each;
            }
        }
        self.len = space;
    }

    fn anchor(&self) -> Option<f32> {
        self.runs.iter().find_map(|(start, run)| {
            run.members
                .iter()
                .find(|(_, m)| m.anchor)
                .map(|(offset, m)| start + run.padding + offset + m.len * 0.5)
        })
    }

    fn paint_backgrounds(
        &self,
        ops: &mut Vec<PaintOp>,
        state: &PaintState<'_>,
        start: f32,
        cross: f32,
        thickness: f32,
    ) {
        let axes = state.axes;
        let palette = state.resources.palette;
        for (offset, run) in &self.runs {
            if !run.ink {
                continue;
            }
            let shell_main = start + offset.round();
            let shell_cross = state.capsule_cross;
            let shell_cross_start = cross + ((thickness - shell_cross) * 0.5).round();
            let shell = axes.rect(shell_main, shell_cross_start, run.width, shell_cross);
            let radius = run.cap.radius.map_or(f32::INFINITY, |r| r * run.scale);
            let fill = color(palette, run.cap.fill).multiply_alpha(run.cap.opacity.clamp(0.0, 1.0));
            let border = run.cap.border.map(|c| {
                (
                    color(palette, c),
                    (run.cap.border_width * run.scale).max(0.0),
                )
            });
            pill(ops, shell, radius, fill, border);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        ops: &mut Vec<PaintOp>,
        hits: &mut Vec<ParityBarHit>,
        state: &PaintState<'_>,
        clip: Rect,
        start: f32,
        cross: f32,
        thickness: f32,
        edge_start: bool,
        edge_end: bool,
    ) {
        self.paint_foreground(
            ops, hits, state, clip, start, cross, thickness, edge_start, edge_end, true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_foreground(
        &self,
        ops: &mut Vec<PaintOp>,
        hits: &mut Vec<ParityBarHit>,
        state: &PaintState<'_>,
        clip: Rect,
        start: f32,
        cross: f32,
        thickness: f32,
        edge_start: bool,
        edge_end: bool,
        draw_capsules: bool,
    ) {
        let axes = state.axes;
        let palette = state.resources.palette;
        let (clip_start, _) = axes.position(clip);
        let clip_end = clip_start + axes.main((clip.width, clip.height));
        for (run_index, (offset, run)) in self.runs.iter().enumerate() {
            let shell_main = start + offset.round();
            let shell_cross = if run.ink {
                state.capsule_cross
            } else {
                run.cross
            };
            let shell_cross_start = cross + ((thickness - shell_cross) * 0.5).round();
            let shell = axes.rect(shell_main, shell_cross_start, run.width, shell_cross);
            let radius = run.cap.radius.map_or(f32::INFINITY, |r| r * run.scale);
            if draw_capsules && run.ink {
                let fill =
                    color(palette, run.cap.fill).multiply_alpha(run.cap.opacity.clamp(0.0, 1.0));
                let border = run.cap.border.map(|c| {
                    (
                        color(palette, c),
                        (run.cap.border_width * run.scale).max(0.0),
                    )
                });
                pill(ops, shell, radius, fill, border);
            }
            let reveal_window = if run.accordion {
                clip_rect(
                    axes.rect(
                        shell_main + run.padding,
                        shell_cross_start,
                        run.reveal_len,
                        shell_cross,
                    ),
                    clip,
                )
            } else {
                None
            };
            let member_clip = reveal_window.unwrap_or(clip);
            if let Some(rclip) = reveal_window {
                ops.push(PaintOp::PushClip {
                    rect: render_rect(rclip),
                    radius: 0.0,
                });
            }
            let interactive: Vec<_> = run
                .members
                .iter()
                .enumerate()
                .filter(|(_, (_, m))| m.interactive && m.has_ink())
                .collect();
            let mut hit_index = 0_usize;
            for (member_index, (member_offset, member)) in run.members.iter().enumerate() {
                let main = shell_main + run.content_offset + member_offset.round();
                let end = main + member.len;
                let accordion_pointer_allowed = !run.accordion
                    || run.accordion_expanded
                    || (main >= shell_main + run.padding - 0.5
                        && end <= shell_main + run.padding + run.reveal_len + 0.5);
                let inner_cross = if run.ink {
                    (shell_cross - run.cross) * 0.5
                } else {
                    0.0
                };
                let member_cross =
                    shell_cross_start + inner_cross + ((run.cross - member.cross) * 0.5).round();
                let rect = axes.rect(main, member_cross, member.len, member.cross);
                let pad = run.cap.padding * member.scale;
                let ghost_pad = if member.hover && state.config.hover_highlight {
                    pad
                } else {
                    0.0
                };
                let mut hit_start = main - ghost_pad;
                let mut hit_end = end + ghost_pad;
                if run.grouped && member.interactive && member.has_ink() {
                    let pad = state.config.widget_capsule_padding * member.scale;
                    let to_main = |offset: f32| shell_main + run.content_offset + offset.round();
                    let prev = hit_index
                        .checked_sub(1_usize)
                        .and_then(|i| interactive.get(i));
                    let next = interactive.get(hit_index + 1);
                    let mut before = prev.map_or(pad, |(_, (at, m))| {
                        pad.min((main - to_main(*at) - m.len).max(0.0) * 0.5)
                    });
                    let mut after = next.map_or(pad, |(_, (at, _))| {
                        pad.min((to_main(*at) - end).max(0.0) * 0.5)
                    });
                    if interactive.len() > 1 {
                        if prev.is_none() {
                            before = after;
                        }
                        if next.is_none() {
                            after = before;
                        }
                    }
                    hit_start = if run.ink {
                        (main - before).max(shell_main)
                    } else {
                        main - before
                    };
                    hit_end = if run.ink {
                        (end + after).min(shell_main + run.width)
                    } else {
                        end + after
                    };
                    hit_index += 1;
                } else if run.ink && !run.grouped {
                    hit_start = shell_main;
                    hit_end = shell_main + run.width;
                }
                if edge_start && run_index == 0 && member_index == 0 {
                    hit_start = clip_start;
                }
                if edge_end
                    && run_index + 1 == self.runs.len()
                    && member_index + 1 == run.members.len()
                {
                    hit_end = clip_end;
                }
                if member.interactive && member.has_ink() && accordion_pointer_allowed {
                    if let Some(rect) = clip_rect(
                        axes.rect(hit_start, cross, hit_end - hit_start, thickness),
                        member_clip,
                    ) {
                        hits.push(ParityBarHit {
                            rect,
                            widget: member.index,
                            sub_item: None,
                            tooltip: (member.tooltip && !member.view.tooltip.is_empty())
                                .then(|| member.view.tooltip.clone()),
                        });
                    }
                }
                if state.motion.hover_pill.is_none()
                    && accordion_pointer_allowed
                    && member.hover
                    && member.cap.hover_highlight
                    && state.config.hover_highlight
                    && state
                        .hovered
                        .is_some_and(|(i, sub)| *i == member.index && sub.is_none())
                {
                    let (hover, radius) = if run.ink && run.grouped {
                        let inset = GROUP_HOVER_CROSS_INSET * run.scale;
                        let pad = state.config.widget_capsule_padding * run.scale;
                        let from = (main - pad).max(shell_main);
                        let to = (end + pad).min(shell_main + run.width);
                        (
                            axes.rect(
                                from,
                                shell_cross_start + inset,
                                to - from,
                                shell_cross - 2.0 * inset,
                            ),
                            (radius_for(shell, radius) - inset).max(0.0),
                        )
                    } else if run.ink {
                        (shell, radius)
                    } else {
                        (
                            axes.rect(
                                main - pad,
                                cross + (thickness - state.capsule_cross) * 0.5,
                                member.len + 2.0 * pad,
                                state.capsule_cross,
                            ),
                            radius,
                        )
                    };
                    pill(
                        ops,
                        hover,
                        radius,
                        member
                            .foreground
                            .with_alpha(HOVER_ALPHA * state.motion.hover_alpha.clamp(0.0, 1.0)),
                        None,
                    );
                }
                if accordion_pointer_allowed {
                    member.paint(ops, hits, state, rect, member_clip);
                } else {
                    let mut dummy_hits = Vec::new();
                    member.paint(ops, &mut dummy_hits, state, rect, member_clip);
                }
            }
            if reveal_window.is_some() {
                ops.push(PaintOp::PopClip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::{BarEvent, TrayItemSnapshot, WorkspaceSnapshot};
    use crate::widget_gesture::Gesture;
    use crate::widgets_rich::create_rich_widget;
    use crate::widgets_shell::create_shell_widget;
    use crate::widgets_system::create_system_widget;
    use kaze_config::config_types::{make_capsule_group_token, CapsuleBorder};
    use kaze_config::widget_setting_value::WidgetSettingValue;

    fn put(config: &mut WidgetConfig, name: &str, value: WidgetSettingValue) {
        config.settings.insert(name.to_owned(), value);
    }

    fn button(config: &BarConfig, name: &str, glyph: &str, visible: bool) -> Box<dyn BarWidget> {
        let mut widget = WidgetConfig::default();
        put(
            &mut widget,
            "glyph",
            WidgetSettingValue::String(glyph.into()),
        );
        put(&mut widget, "enabled", WidgetSettingValue::Bool(visible));
        create_shell_widget(name, "custom_button", config, Some(&widget)).expect("custom button")
    }

    fn rects(scene: &Scene) -> Vec<(kaze_render::Rect, RectStyle)> {
        scene
            .paint_scene
            .as_ref()
            .expect("paint scene")
            .ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Rect { rect, style, .. } => Some((*rect, *style)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn launcher_and_clock_group_keep_oracle_glyphs_and_padding() {
        let config = BarConfig {
            thickness: 38,
            padding: 8,
            background_opacity: 0.0,
            capsule_thickness: 0.75,
            start_widgets: vec![make_capsule_group_token("left")],
            center_widgets: vec![make_capsule_group_token("middle")],
            widget_capsule_groups: vec![
                BarCapsuleGroupStyle {
                    id: "left".into(),
                    members: vec!["launcher".into()],
                    padding: 7.0,
                    ..BarCapsuleGroupStyle::default()
                },
                BarCapsuleGroupStyle {
                    id: "middle".into(),
                    members: vec![
                        "clock".into(),
                        "notifications".into(),
                        "control-center".into(),
                    ],
                    padding: 7.0,
                    widget_spacing: Some(6),
                    ..BarCapsuleGroupStyle::default()
                },
            ],
            ..BarConfig::default()
        };
        let shell = |name| create_shell_widget(name, name, &config, None).expect(name);
        let start = [shell("launcher")];
        let center = [
            create_system_widget("clock", "clock", &config, None).expect("clock"),
            shell("notifications"),
            shell("control-center"),
        ];
        let snapshot = BarSnapshot {
            clock: "02:21".into(),
            ..BarSnapshot::default()
        };
        let render = |configs: &BTreeMap<String, WidgetConfig>| {
            paint_configured_bar_scene(
                &config,
                (1920, 38),
                &start,
                &center,
                &[],
                &snapshot,
                &ThemeStyle::dark_default(),
                None,
                configs,
            )
            .0
        };
        let scene = render(&BTreeMap::new());
        let boxes = rects(&scene);
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[0].0.width, 30.0);
        let mut glyphs = Vec::new();
        let mut clock = None;
        for op in &scene.paint_scene.as_ref().expect("paint scene").ops {
            match op {
                PaintOp::Glyph { rect, payload, .. } => glyphs.push((*rect, payload.name.as_str())),
                PaintOp::Text { rect, payload, .. } if payload.text == snapshot.clock => {
                    clock = Some(*rect);
                }
                _ => {}
            }
        }
        let clock = clock.expect("clock label");
        assert_eq!(boxes[1].0.width, clock.width + 58.0);
        assert_eq!(boxes[1].0.x + boxes[1].0.width * 0.5, 960.0);
        assert_eq!(clock.x - boxes[1].0.x, 7.0);
        assert_eq!(
            glyphs.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
            ["search", "bell", "kaze-shell"]
        );
        assert_eq!(glyphs[0].0.x - boxes[0].0.x, 7.0);
        assert_eq!(glyphs[1].0.x - (clock.x + clock.width), 6.0);
        assert_eq!(glyphs[2].0.x - (glyphs[1].0.x + glyphs[1].0.width), 6.0);

        let mut launcher = WidgetConfig::default();
        put(
            &mut launcher,
            "glyph",
            WidgetSettingValue::String("apps".into()),
        );
        let custom = render(&BTreeMap::from([("launcher".into(), launcher)]));
        assert!(custom
            .paint_scene
            .expect("custom scene")
            .ops
            .iter()
            .any(|op| matches!(op, PaintOp::Glyph { payload, .. } if payload.name == "apps")));
    }

    #[test]
    fn transparent_islands_resolve_width_gap_radius_border_and_anchor() {
        let group = |id: &str, members: &[&str], padding| BarCapsuleGroupStyle {
            id: id.into(),
            members: members.iter().map(|s| (*s).to_owned()).collect(),
            padding,
            radius: Some(9.0),
            opacity: 0.5,
            widget_spacing: Some(2),
            border_width: 2.0,
            border: CapsuleBorder::Color(ColorSpec::Role(ColorRole::Primary)),
            ..BarCapsuleGroupStyle::default()
        };
        let config = BarConfig {
            thickness: 40,
            margin_edge: 8,
            background_opacity: 0.0,
            padding: 4,
            capsule_thickness: 0.75,
            start_widgets: vec![make_capsule_group_token("island_left")],
            center_widgets: vec![make_capsule_group_token("island")],
            end_widgets: vec![make_capsule_group_token("island_right")],
            widget_capsule_groups: vec![
                group("island_left", &["a", "hidden", "b"], 4.0),
                group("island", &["c"], 3.0),
                group("island_right", &["d"], 4.0),
            ],
            ..BarConfig::default()
        };
        let start = [
            button(&config, "a", "search", true),
            button(&config, "hidden", "wifi", false),
            button(&config, "b", "power", true),
        ];
        let center = [button(&config, "c", "bell", true)];
        let end = [button(&config, "d", "settings", true)];
        let theme = ThemeStyle::dark_default();
        let configs = BTreeMap::new();
        let snapshot = BarSnapshot::default();
        let palette = Palette::dark_default();
        let resources = BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        };
        let (scene, hits) = paint_configured_bar_scene_with_resources(
            &config,
            (321, 40),
            &start,
            &center,
            &end,
            &snapshot,
            &theme,
            None,
            &configs,
            &resources,
        );
        let boxes = rects(&scene);
        assert_eq!(
            boxes.iter().map(|(r, _)| *r).collect::<Vec<_>>(),
            [
                kaze_render::Rect::new(4.0, 5.0, 42.0, 30.0),
                kaze_render::Rect::new(149.5, 5.0, 22.0, 30.0),
                kaze_render::Rect::new(293.0, 5.0, 24.0, 30.0),
            ]
        );
        for (_, chrome) in boxes {
            assert_eq!(chrome.radii, Radii::uniform(9.0));
            assert_eq!(chrome.border_width, 2.0);
            assert_eq!(
                chrome.border_color,
                ControlPalette(&palette).color(UiRole::Primary)
            );
            assert_eq!(
                chrome.fill,
                FillStyle::Solid(
                    ControlPalette(&palette)
                        .color(UiRole::SurfaceContainer)
                        .multiply_alpha(0.5)
                )
            );
        }
        let bounds: Vec<_> = hits
            .iter()
            .map(|h| (h.widget, h.rect.x, h.rect.width))
            .collect();
        assert_eq!(
            bounds,
            [
                (0, 7.0, 18.0),
                (2, 25.0, 18.0),
                (3, 149.5, 22.0),
                (4, 293.0, 24.0)
            ]
        );
        let glyph_ops: Vec<_> = scene
            .paint_scene
            .as_ref()
            .expect("paint scene")
            .ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Glyph { rect, payload, .. } => Some((rect.width, payload.size)),
                _ => None,
            })
            .collect();
        assert_eq!(
            glyph_ops,
            [(Style::BASE_GLYPH_SIZE, Style::BASE_GLYPH_SIZE); 4]
        );
        let raster =
            kaze_render::render_paint_scene(scene.paint_scene.as_ref().expect("paint scene"))
                .expect("raster");
        assert_eq!(raster.pixel(80, 20).expect("dead zone").alpha(), 0);
        assert!(raster.pixel(150, 20).expect("capsule edge").alpha() > 0);
        let (hovered_default, _) = paint_configured_bar_scene_with_resources(
            &config,
            (321, 40),
            &start,
            &center,
            &end,
            &snapshot,
            &theme,
            Some(&(2, None)),
            &configs,
            &resources,
        );
        assert!(!rects(&hovered_default).iter().any(|(r, s)| {
            r.x == 20.0
                && r.y == 7.0
                && r.width == 26.0
                && r.height == 26.0
                && s.fill
                    == FillStyle::Solid(
                        ControlPalette(&palette)
                            .color(UiRole::OnSurface)
                            .with_alpha(HOVER_ALPHA),
                    )
        }));
        let mut hover_config = config.clone();
        hover_config.hover_highlight = true;
        let (hovered, _) = paint_configured_bar_scene_with_resources(
            &hover_config,
            (321, 40),
            &start,
            &center,
            &end,
            &snapshot,
            &theme,
            Some(&(2, None)),
            &configs,
            &resources,
        );
        assert!(rects(&hovered).iter().any(|(r, s)| {
            r.x == 20.0
                && r.y == 7.0
                && r.width == 26.0
                && r.height == 26.0
                && s.fill
                    == FillStyle::Solid(
                        ControlPalette(&palette)
                            .color(UiRole::OnSurface)
                            .with_alpha(HOVER_ALPHA),
                    )
        }));
    }

    #[test]
    fn focus_hint_pill_dots_and_workspace_hits_share_layout() {
        let config = BarConfig {
            background_opacity: 0.0,
            padding: 0,
            margin_edge: 8,
            ..BarConfig::default()
        };
        let mut ws_config = WidgetConfig::default();
        put(
            &mut ws_config,
            "style",
            WidgetSettingValue::String("focus_hint".into()),
        );
        put(
            &mut ws_config,
            "show_labels",
            WidgetSettingValue::Bool(false),
        );
        put(
            &mut ws_config,
            "capsule_radius",
            WidgetSettingValue::Float(6.0),
        );
        let workspace = create_shell_widget("workspaces", "workspaces", &config, Some(&ws_config))
            .expect("workspace widget");
        let widgets = [workspace];
        let configs = BTreeMap::from([("workspaces".into(), ws_config)]);
        let snapshot = BarSnapshot {
            workspaces: vec![
                WorkspaceSnapshot {
                    id: 1,
                    name: "main".into(),
                    active: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 2,
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 3,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 4,
                    alerted: true,
                    ..WorkspaceSnapshot::default()
                },
            ],
            ..BarSnapshot::default()
        };
        let theme = ThemeStyle::dark_default();
        let palette = Palette::dark_default();
        let resources = BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        };
        for vertical in [false, true] {
            let config = BarConfig {
                position: if vertical { "left" } else { "top" }.into(),
                ..config.clone()
            };
            let size = if vertical { (38, 200) } else { (200, 38) };
            let (scene, hits) = paint_configured_bar_scene_with_resources(
                &config,
                size,
                &widgets,
                &[],
                &[],
                &snapshot,
                &theme,
                None,
                &configs,
                &resources,
            );
            let boxes = rects(&scene);
            let axes = Axes { vertical };
            assert_eq!(boxes.len(), 4);
            assert_eq!(
                axes.main((boxes[0].0.width, boxes[0].0.height)),
                Style::BASE_GLYPH_SIZE * 2.2
            );
            assert_eq!(
                axes.cross((boxes[0].0.width, boxes[0].0.height)),
                Style::BASE_GLYPH_SIZE
            );
            assert_eq!(boxes[0].1.radii, Radii::uniform(6.0));
            assert_eq!(
                boxes[0].1.fill,
                FillStyle::Solid(ControlPalette(&palette).color(UiRole::Primary))
            );
            for (i, ((rect, chrome), expected_alpha)) in boxes[1..]
                .iter()
                .zip([1.0, Style::DISABLED_ALPHA, 1.0])
                .enumerate()
            {
                assert_eq!((rect.width, rect.height), (4.0, 4.0));
                assert_eq!(chrome.radii, Radii::uniform(2.0));
                let role = if i == 2 {
                    UiRole::Error
                } else {
                    UiRole::Secondary
                };
                assert_eq!(
                    chrome.fill,
                    FillStyle::Solid(
                        ControlPalette(&palette)
                            .color(role)
                            .multiply_alpha(expected_alpha)
                    )
                );
            }
            let sub_hits: Vec<_> = hits.iter().filter(|h| h.sub_item.is_some()).collect();
            assert_eq!(sub_hits.len(), 4);
            for (i, (hit, (ink, _))) in sub_hits.iter().zip(boxes).enumerate() {
                assert_eq!(
                    axes.main((hit.rect.width, hit.rect.height)),
                    axes.main((ink.width, ink.height))
                );
                assert_eq!(
                    axes.main((hit.rect.x, hit.rect.y)),
                    axes.main((ink.x, ink.y))
                );
                assert_eq!(
                    axes.cross((hit.rect.width, hit.rect.height)),
                    Style::BASE_GLYPH_SIZE
                );
                let id = hit.sub_item.as_deref().expect("workspace id");
                assert_eq!(
                    widgets[0].on_sub_item_gesture(id, Gesture::Left, hit.rect.x, hit.rect.y),
                    Some(BarEvent::SwitchWorkspace(i as i32 + 1))
                );
            }
            assert!(!scene
                .paint_scene
                .as_ref()
                .expect("paint scene")
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { .. })));
        }
    }

    #[test]
    fn opaque_bar_concavity_follows_docked_edge_and_margin() {
        let palette = Palette::dark_default();
        let positions = ["top", "bottom", "left", "right"];
        let inner = [
            [false, false, true, true],
            [true, true, false, false],
            [false, true, true, false],
            [true, false, false, true],
        ];
        for (position, expected) in positions.into_iter().zip(inner) {
            for ends in [0, 3] {
                let bar = BarConfig {
                    position: position.into(),
                    thickness: 38,
                    border_width: 2.0,
                    margin_ends: kaze_config::config_types::LengthSpec::from_pixels(ends),
                    radius_top_left: 8,
                    radius_top_right: 8,
                    radius_bottom_right: 8,
                    radius_bottom_left: 8,
                    ..BarConfig::default()
                };
                let (width, height) = if matches!(position, "left" | "right") {
                    (46, 100)
                } else {
                    (100, 46)
                };
                let (chrome, content) = bar_geometry(
                    &bar,
                    &palette,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: width as f32,
                        height: height as f32,
                    },
                );
                let corners = [
                    chrome.corners.tl,
                    chrome.corners.tr,
                    chrome.corners.br,
                    chrome.corners.bl,
                ];
                let radii = [
                    chrome.radii.tl,
                    chrome.radii.tr,
                    chrome.radii.br,
                    chrome.radii.bl,
                ];
                for (i, concave) in expected.into_iter().enumerate() {
                    let concave = if ends == 0 { concave } else { !concave };
                    assert_eq!(corners[i] == CornerShape::Concave, concave);
                    assert_eq!(radii[i], if concave && ends != 0 { 3.0 } else { 8.0 });
                }
                let axis = Axes {
                    vertical: matches!(position, "left" | "right"),
                };
                assert_eq!(
                    axis.cross((content.width, content.height)),
                    if ends == 0 { 38.0 } else { 46.0 }
                );
                assert_eq!(
                    axis.main((content.width, content.height)),
                    100.0 - (2 * ends) as f32
                );
                assert_eq!(chrome.border_width, 2.0);
                let (scene, _) = paint_configured_bar_scene(
                    &bar,
                    (width, height),
                    &[],
                    &[],
                    &[],
                    &BarSnapshot::default(),
                    &ThemeStyle::dark_default(),
                    None,
                    &BTreeMap::new(),
                );
                let boxes = rects(&scene);
                assert_eq!(boxes.len(), 1);
                assert_eq!(boxes[0].1.corners, chrome.corners);
                let raster = kaze_render::render_paint_scene(
                    scene.paint_scene.as_ref().expect("paint scene"),
                )
                .expect("raster");
                assert_eq!(
                    raster
                        .pixel(width / 2, height / 2)
                        .expect("bar center")
                        .alpha(),
                    255
                );
            }
        }
    }

    #[test]
    fn clock_cap_centers_and_tray_subitems_keep_attention_and_hit_order() {
        let bar = BarConfig {
            background_opacity: 0.0,
            margin_edge: 8,
            padding: 4,
            widget_spacing: 4,
            ..BarConfig::default()
        };
        let clock = create_system_widget("clock", "clock", &bar, None).expect("clock");
        let tray = create_rich_widget("tray", "tray", &bar, None).expect("tray");
        let snapshot = BarSnapshot {
            clock: "02:21".into(),
            tray_items: vec![
                TrayItemSnapshot {
                    id: "one".into(),
                    icon_name: "settings".into(),
                    tooltip: "One".into(),
                    ..TrayItemSnapshot::default()
                },
                TrayItemSnapshot {
                    id: "two".into(),
                    icon_name: "bell".into(),
                    attention: true,
                    ..TrayItemSnapshot::default()
                },
            ],
            ..BarSnapshot::default()
        };
        let theme = ThemeStyle::dark_default();
        let (scene, hits) = paint_configured_bar_scene(
            &bar,
            (200, 38),
            &[],
            &[clock],
            &[tray],
            &snapshot,
            &theme,
            None,
            &BTreeMap::new(),
        );
        let center_text = scene
            .paint_scene
            .as_ref()
            .expect("paint scene")
            .ops
            .iter()
            .find_map(|op| {
                if let PaintOp::Text { rect, payload, .. } = op {
                    Some((rect, payload))
                } else {
                    None
                }
            })
            .expect("clock text");
        assert_eq!(center_text.1.baseline_mode, TextBaselineMode::CapCentered);
        assert_eq!(center_text.0.x + center_text.0.width * 0.5, 100.0);
        assert_eq!(center_text.1.text, "02:21");
        let tray: Vec<_> = hits.iter().filter(|hit| hit.widget == 1).collect();
        assert_eq!(tray.len(), 3);
        assert_eq!(tray[0].sub_item, None);
        assert_eq!(tray[1].tooltip.as_deref(), Some("One"));
        assert_eq!(tray[2].sub_item.as_deref(), Some("two"));
        assert_eq!(
            tray[2].rect.x - tray[1].rect.x,
            Style::BASE_GLYPH_SIZE + 4.0
        );
        let dot = rects(&scene);
        assert_eq!(dot.len(), 1);
        assert_eq!(
            dot[0].0.x + dot[0].0.width,
            tray[2].rect.x + tray[2].rect.width
        );
        assert_eq!(dot[0].0.y, tray[2].rect.y);
        assert_eq!(dot[0].0.width, TRAY_ATTENTION_DOT_SIZE);
    }

    #[test]
    fn vertical_rail_and_narrow_horizontal_bar_never_overflow_text() {
        let vbar = BarConfig {
            position: "left".into(),
            thickness: 42,
            padding: 6,
            widget_spacing: 6,
            border_width: 2.0,
            background_opacity: 1.0,
            ..BarConfig::default()
        };
        let mut explicit_lbl = WidgetConfig::default();
        put(
            &mut explicit_lbl,
            "show_label",
            WidgetSettingValue::Bool(true),
        );
        let start = [
            create_system_widget("vclock", "clock", &vbar, None).expect("vclock"),
            create_system_widget("net", "network", &vbar, None).expect("net"),
            create_system_widget("vol", "volume", &vbar, None).expect("vol"),
            create_system_widget("bat", "battery", &vbar, None).expect("bat"),
            create_system_widget("net_verbose", "network", &vbar, Some(&explicit_lbl))
                .expect("verbose net"),
        ];
        let snap = BarSnapshot {
            clock: "12:34".into(),
            network_connected: true,
            network_kind: "wifi".into(),
            network_ssid: "VeryLongHomeNetworkName5GHz".into(),
            network_signal: 85,
            volume_percent: 100,
            battery_percent: Some(85),
            active_window_title:
                "Mozilla Firefox - Extremely Long Document Title That Would Overflow Any Bar".into(),
            active_window_class: "firefox".into(),
            media_has_player: true,
            media_playing: true,
            media_artist: "Very Long Artist Name".into(),
            media_title: "Very Long Track Title (Remastered Edition 2026)".into(),
            ..BarSnapshot::default()
        };
        let cfgs = BTreeMap::from([("net_verbose".into(), explicit_lbl)]);
        let (vscene, _) = paint_configured_bar_scene(
            &vbar,
            (42, 900),
            &start,
            &[],
            &[],
            &snap,
            &ThemeStyle::dark_default(),
            None,
            &cfgs,
        );
        let vops = &vscene.paint_scene.as_ref().expect("vscene").ops;
        let text_ops: Vec<_> = vops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Text { rect, payload, .. } => Some((rect, payload)),
                _ => None,
            })
            .collect();
        assert!(text_ops.iter().any(|(_, p)| p.text == "12"));
        assert!(text_ops.iter().any(|(_, p)| p.text == "34"));
        assert!(!text_ops.iter().any(|(_, p)| p.text == "100%"));
        assert!(!text_ops.iter().any(|(_, p)| p.text == "85%"));
        for (rect, payload) in &text_ops {
            assert!(
                rect.x >= 0.0 && rect.x + rect.width <= 42.0,
                "vertical text '{}' overflowed 42px rail: {:?}",
                payload.text,
                rect
            );
        }
        assert!(text_ops
            .iter()
            .any(|(_, p)| p.text == "VeryLongHomeNetworkName5GHz" && p.ellipsis));

        let hbar = BarConfig {
            position: "top".into(),
            thickness: 38,
            padding: 6,
            widget_spacing: 6,
            background_opacity: 1.0,
            ..BarConfig::default()
        };
        let h_start =
            [create_shell_widget("active_window", "active_window", &hbar, None).expect("aw")];
        let h_center = [
            create_system_widget("clock", "clock", &hbar, None).expect("clock"),
            create_rich_widget("media", "media", &hbar, None).expect("media"),
        ];
        let h_end = [
            create_system_widget("net", "network", &hbar, None).expect("net"),
            create_system_widget("vol", "volume", &hbar, None).expect("vol"),
        ];
        let (hscene, _) = paint_configured_bar_scene(
            &hbar,
            (420, 38),
            &h_start,
            &h_center,
            &h_end,
            &snap,
            &ThemeStyle::dark_default(),
            None,
            &BTreeMap::new(),
        );
        let hops = &hscene.paint_scene.as_ref().expect("hscene").ops;
        let mut saw_ellipsized = false;
        for op in hops {
            if let PaintOp::Text { rect, payload, .. } = op {
                assert!(
                    rect.x >= 0.0 && rect.x + rect.width <= 420.5,
                    "horizontal text '{}' overflowed 420px bar: {:?}",
                    payload.text,
                    rect
                );
                if payload.ellipsis {
                    saw_ellipsized = true;
                }
            }
        }
        assert!(saw_ellipsized);
    }

    #[test]
    fn vertical_active_window_renders_icon_and_rotated_title_with_invert_rotation() {
        let vbar = BarConfig {
            position: "left".into(),
            thickness: 48,
            padding: 8,
            widget_spacing: 8,
            background_opacity: 1.0,
            ..BarConfig::default()
        };
        let mut aw_cfg = WidgetConfig::default();
        put(
            &mut aw_cfg,
            "display",
            WidgetSettingValue::String("icon_and_text".into()),
        );
        put(
            &mut aw_cfg,
            "invert_rotation",
            WidgetSettingValue::Bool(true),
        );
        put(&mut aw_cfg, "icon_size", WidgetSettingValue::Integer(16));
        put(&mut aw_cfg, "max_length", WidgetSettingValue::Integer(220));
        put(
            &mut aw_cfg,
            "show_empty_label",
            WidgetSettingValue::Bool(true),
        );
        put(
            &mut aw_cfg,
            "empty_label",
            WidgetSettingValue::String("Desktop".into()),
        );
        let aw = create_shell_widget("active_window", "active_window", &vbar, Some(&aw_cfg))
            .expect("active_window");
        let center = [aw];
        let cfgs = BTreeMap::from([("active_window".into(), aw_cfg)]);
        let snap = BarSnapshot {
            active_window_title: "Caelestia Shell Workspace".into(),
            active_window_class: "firefox".into(),
            ..BarSnapshot::default()
        };
        let (scene, hits) = paint_configured_bar_scene(
            &vbar,
            (48, 800),
            &[],
            &center,
            &[],
            &snap,
            &ThemeStyle::dark_default(),
            None,
            &cfgs,
        );
        assert!(!hits.is_empty());
        let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
        let has_glyph = ops.iter().any(|op| matches!(op, PaintOp::Glyph { .. }));
        let has_rotated_image = ops
            .iter()
            .any(|op| matches!(op, PaintOp::Image { rect, .. } if rect.height > rect.width));
        assert!(has_glyph, "expected active window icon on vertical bar");
        assert!(
            has_rotated_image,
            "expected rotated title image alongside icon on vertical bar"
        );

        let empty_snap = BarSnapshot::default();
        let (empty_scene, _) = paint_configured_bar_scene(
            &vbar,
            (48, 800),
            &[],
            &center,
            &[],
            &empty_snap,
            &ThemeStyle::dark_default(),
            None,
            &cfgs,
        );
        let empty_ops = &empty_scene.paint_scene.as_ref().expect("empty scene").ops;
        assert!(empty_ops.iter().any(|op| matches!(
            op,
            PaintOp::Glyph { payload, .. } if payload.name == "device-desktop"
        )));
        assert!(empty_ops
            .iter()
            .any(|op| matches!(op, PaintOp::Image { rect, .. } if rect.height > rect.width)));

        let mut hover_cfg = cfgs.get("active_window").expect("aw cfg").clone();
        put(
            &mut hover_cfg,
            "title_scroll",
            WidgetSettingValue::String("on_hover".into()),
        );
        put(
            &mut hover_cfg,
            "max_length",
            WidgetSettingValue::Integer(140),
        );
        let hover_aw =
            create_shell_widget("active_window", "active_window", &vbar, Some(&hover_cfg))
                .expect("active_window");
        let hover_center = [hover_aw];
        let hover_cfgs = BTreeMap::from([("active_window".into(), hover_cfg)]);
        let long_snap = BarSnapshot {
            active_window_title:
                "Mozilla Firefox - Very Long Page Title That Should Ellipsize Vertically".into(),
            active_window_class: "firefox".into(),
            ..BarSnapshot::default()
        };
        let (idle_scene, _) = paint_configured_bar_scene(
            &vbar,
            (48, 800),
            &[],
            &hover_center,
            &[],
            &long_snap,
            &ThemeStyle::dark_default(),
            None,
            &hover_cfgs,
        );
        let (hovered_scene, _) = paint_configured_bar_scene(
            &vbar,
            (48, 800),
            &[],
            &hover_center,
            &[],
            &long_snap,
            &ThemeStyle::dark_default(),
            Some(&(0, None)),
            &hover_cfgs,
        );
        let tex_h = |s: &Scene| {
            s.paint_scene
                .as_ref()
                .expect("paint")
                .ops
                .iter()
                .find_map(|op| match op {
                    PaintOp::Image { texture, .. } if texture.height > texture.width => {
                        Some(texture.height)
                    }
                    _ => None,
                })
                .expect("rotated text texture")
        };
        let idle_h = tex_h(&idle_scene);
        let hovered_h = tex_h(&hovered_scene);
        assert!(
            idle_h <= 125 && hovered_h > idle_h + 60,
            "expected idle vertical title ellipsized ({idle_h}) and hovered full length ({hovered_h})"
        );
    }

    #[test]
    fn accordion_preserves_layout_clips_reveal_and_suppresses_hidden_hits() {
        let config = BarConfig {
            thickness: 38,
            padding: 8,
            background_opacity: 0.0,
            capsule_thickness: 0.76,
            start_widgets: vec![make_capsule_group_token("acc")],
            widget_capsule_groups: vec![BarCapsuleGroupStyle {
                id: "acc".into(),
                members: vec!["a".into(), "b".into(), "c".into()],
                padding: 6.0,
                accordion: true,
                accordion_direction: BarAccordionDirection::Start,
                ..BarCapsuleGroupStyle::default()
            }],
            ..BarConfig::default()
        };
        let start = [
            button(&config, "a", "search", true),
            button(&config, "b", "wifi", true),
            button(&config, "c", "power", true),
        ];
        let theme = ThemeStyle::dark_default();
        let palette = Palette::dark_default();
        let resources = BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        };
        let (collapsed_scene, collapsed_hits) =
            paint_configured_bar_scene_with_resources_and_motion(
                &config,
                (400, 38),
                &start,
                &[],
                &[],
                &BarSnapshot::default(),
                &theme,
                None,
                &BTreeMap::new(),
                &resources,
                BarMotion {
                    accordion_progress: Some(0.0),
                    ..BarMotion::default()
                },
            );
        let (mid_scene, mid_hits) = paint_configured_bar_scene_with_resources_and_motion(
            &config,
            (400, 38),
            &start,
            &[],
            &[],
            &BarSnapshot::default(),
            &theme,
            Some(&(0, None)),
            &BTreeMap::new(),
            &resources,
            BarMotion {
                accordion_progress: Some(0.5),
                ..BarMotion::default()
            },
        );
        let (expanded_scene, expanded_hits) = paint_configured_bar_scene_with_resources_and_motion(
            &config,
            (400, 38),
            &start,
            &[],
            &[],
            &BarSnapshot::default(),
            &theme,
            Some(&(0, None)),
            &BTreeMap::new(),
            &resources,
            BarMotion {
                accordion_progress: Some(1.0),
                ..BarMotion::default()
            },
        );
        assert_eq!(collapsed_hits.len(), 1);
        assert_eq!(collapsed_hits[0].widget, 0);
        assert!(expanded_hits.len() == 3);
        let collapsed_w = rects(&collapsed_scene)[0].0.width;
        let mid_w = rects(&mid_scene)[0].0.width;
        let expanded_w = rects(&expanded_scene)[0].0.width;
        assert!(collapsed_w < mid_w && mid_w < expanded_w);
        assert!(!mid_hits.is_empty());
        assert!(collapsed_scene
            .paint_scene
            .as_ref()
            .expect("collapsed scene")
            .ops
            .iter()
            .any(|op| matches!(op, PaintOp::PushClip { .. })));
    }

    #[test]
    fn bar_surface_chrome_reserves_concave_bulge_and_shadow_bleed_with_body_input_rect() {
        let config = BarConfig {
            position: "top".into(),
            thickness: 34,
            margin_edge: 0,
            margin_ends: kaze_config::config_types::LengthSpec::from_pixels(0),
            concave_edge_corners: true,
            radius_top_left: 12,
            radius_top_right: 12,
            radius_bottom_left: 12,
            radius_bottom_right: 12,
            shadow: true,
            background_opacity: 1.0,
            ..BarConfig::default()
        };
        let shadow = ShadowStyle::default();
        let chrome = compute_bar_surface_chrome(&config, shadow, 1920, 1080, 0);
        assert_eq!(chrome.concave_bulge, 12);
        assert_eq!(chrome.surface_width, 1920);
        assert_eq!(
            chrome.surface_height,
            (34 + 12 + chrome.bleed.bottom) as u32
        );
        assert_eq!(chrome.input_rect, Some((0, 0, 1920, 34)));
        let palette = Palette::dark_default();
        let resources = BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        };
        let (scene, _) = paint_configured_bar_scene_with_resources_and_motion(
            &config,
            (chrome.surface_width, chrome.surface_height),
            &[],
            &[],
            &[],
            &BarSnapshot::default(),
            &ThemeStyle::dark_default(),
            None,
            &BTreeMap::new(),
            &resources,
            BarMotion {
                bar_outer: Some(chrome.outer_rect),
                shadow: Some(shadow),
                ..BarMotion::default()
            },
        );
        let box_ops = rects(&scene);
        assert_eq!(box_ops.len(), 2);
        assert_eq!(box_ops[0].1.softness, Style::SURFACE_SHADOW_BLUR);
        assert!(box_ops[0].1.cutout.is_some());
        assert_eq!(box_ops[1].1.insets.bottom, 12.0);
    }
}
