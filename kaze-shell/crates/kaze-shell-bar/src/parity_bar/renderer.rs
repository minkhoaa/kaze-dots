use std::collections::BTreeMap;

use kaze_config::color_spec::{ColorRole, ColorSpec};
use kaze_config::config_types::{
    capsule_group_token_id, capsule_spec_from_group, find_bar_capsule_group_style,
    resolve_widget_bar_capsule_spec, resolve_widget_content_scale, resolve_widget_font_scale,
    BarAccordionDirection, BarCapsuleGroupStyle, BarConfig, WidgetBarCapsuleSpec, WidgetConfig,
};
use kaze_render::core::styles::{
    ColorF, CornerShape, CornerShapes, FillStyle, ImageFitMode, ImageStyle, Mat3, Radii,
    RectInsets, RectStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{GlyphPayload, TextBaselineMode, TextPayload};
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
}

impl Default for BarMotion {
    fn default() -> Self {
        Self {
            prev_workspace: None,
            workspace_progress: 1.0,
            hover_alpha: 1.0,
            hover_pill: None,
        }
    }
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
    let outer = Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    };
    let (chrome, body) = bar_geometry(config, resources.palette, outer);
    if config.background_opacity > 0.0 || chrome.border_width > 0.0 && chrome.border_color.a > 0.0 {
        rect_op(&mut scene.ops, outer, chrome);
    }
    let (body_main, body_cross) = axes.position(body);
    let body_len = axes.main((body.width, body.height));
    let cross = axes.cross((body.width, body.height));
    let main_pad = (config.padding.max(0) as f32).min(body_len * 0.5);
    let edge_hits = config.margin_ends.px() == 0;
    let spacing = config.widget_spacing.max(0) as f32;
    let capsule_cross = (cross * config.capsule_thickness)
        .round()
        .clamp(1.0, cross.max(1.0));
    let state = PaintState {
        axes,
        config,
        resources,
        capsule_cross,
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
        Lane::new(members, spacing, hovered, resources.palette)
    };
    let mut start_lane = build(start, &config.start_widgets, 0);
    let center_lane = build(center, &config.center_widgets, start.len());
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
    if let Some((hover_rect, alpha)) = motion.hover_pill {
        let a = (HOVER_ALPHA * alpha).clamp(0.0, 1.0);
        if a > 0.001 && hover_rect.width > 1.0 && hover_rect.height > 1.0 && config.hover_highlight
        {
            let inset = GROUP_HOVER_CROSS_INSET.max(3.0);
            let h_rect = Rect {
                x: hover_rect.x + 2.0,
                y: hover_rect.y + inset,
                width: (hover_rect.width - 4.0).max(2.0),
                height: (hover_rect.height - 2.0 * inset).max(2.0),
            };
            pill(
                &mut scene.ops,
                h_rect,
                f32::INFINITY,
                color(resources.palette, ColorSpec::Role(ColorRole::OnSurface)).with_alpha(a),
                None,
            );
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
        let thickness = config.thickness.max(0) as f32;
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
        let mut label = Label::new(text);
        label.family = self.font_family;
        label.size = nominal_size * self.font_scale;
        label.weight = self.font_weight;
        let mut spec = label.spec(1.0, None);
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
        BarText {
            size: (width.ceil(), height.round()),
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
    Workspaces(workspaces::Layout<'a>),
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
    Tray(Icon, bool),
    Spectrum(f32),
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
            Ink::Tray(icon, attention) => {
                if hovered && state.config.hover_highlight {
                    pill(ops, rect, f32::INFINITY, tint.with_alpha(HOVER_ALPHA), None);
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
            font_weight: font_weight.clamp(100, 1000) as u16,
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
        let icon_color = color(
            palette,
            cfg_color("icon_color")
                .or(options.icon_color)
                .or(cfg_color("color"))
                .or(options.color)
                .or(cap.foreground)
                .or(bar.widget_icon_color)
                .or(bar.widget_color)
                .unwrap_or(ColorSpec::Role(ColorRole::OnSurface)),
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
        let mut visible = view.visible && flag("enabled", true) && !hidden_by_state;
        let mut len = 0.0;
        let mut cross = 0.0;
        let mut content = Content::Empty;
        if visible && kind == "workspaces" {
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
            len = axes.main(layout.size());
            cross = axes.cross(layout.size());
            content = Content::Workspaces(layout);
        } else if visible {
            let mut slots = Vec::new();
            let icon_size = Style::BASE_GLYPH_SIZE * scale;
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
            let icon_name = icon_name
                .filter(|_| kind != "battery" || cfg_text("display_mode", "icon") != "none");
            let default_show_label = options.show_label && kind != "bluetooth";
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
            let label_slot = label.map(|label| {
                let text = settings.text(label, font_size, label_color);
                (text.size, Ink::Text(text))
            });
            let after = cfg_text(
                "glyph_position",
                if options.glyph_position == GlyphPosition::After {
                    "after"
                } else {
                    "before"
                },
            ) == "after";
            for (size, ink) in if after {
                [label_slot, icon_slot]
            } else {
                [icon_slot, label_slot]
            }
            .into_iter()
            .flatten()
            {
                inline_slot(&mut slots, axes, size, ink, gap, None);
            }
            for item in &view.sub_items {
                let sub = Some((item.id.as_str(), item.tooltip.as_str()));
                match &item.kind {
                    WidgetSubItemKind::Tray { attention, .. } => {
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
                        if let Some(icon) = Icon::resolve(
                            item.icon.as_deref().unwrap_or("apps"),
                            size,
                            state.resources,
                        )
                        .or_else(|| Icon::resolve("apps", size, state.resources))
                        {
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
                    WidgetSubItemKind::Task { active, urgent, .. } => {
                        let tint = if *urgent {
                            color(palette, ColorSpec::Role(ColorRole::Error))
                        } else if *active {
                            color(palette, ColorSpec::Role(ColorRole::Primary))
                        } else {
                            label_color
                        };
                        if let Some(icon) = item
                            .icon
                            .as_deref()
                            .and_then(|name| Icon::resolve(name, icon_size, state.resources))
                        {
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
                            }
                        } else if !item.label.is_empty() {
                            let text = settings.text(&item.label, font_size, tint);
                            inline_slot(&mut slots, axes, text.size, Ink::Text(text), gap, sub);
                        }
                    }
                    WidgetSubItemKind::Workspace { .. } => {}
                }
            }
            len = slots
                .last()
                .map_or(0.0, |last| last.start + axes.main(last.size));
            cross = slots
                .iter()
                .map(|slot| axes.cross(slot.size))
                .fold(0.0, f32::max);
            if !slots.is_empty() {
                content = Content::Inline(slots);
            }
        }
        len = len.max(view.min_length.unwrap_or(0.0));
        visible &= len > 0.0 || view.expands_in_lane;
        let hover = interactive
            && kind != "workspaces"
            && kind != "tray"
            && (view.wants_hover_highlight
                || matches!(
                    kind,
                    "volume" | "clock" | "network" | "bluetooth" | "battery" | "custom_button"
                ));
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
}

impl<'a> Run<'a> {
    fn new(
        mut members: Vec<Member<'a>>,
        spacing: f32,
        hovered: Option<&(usize, Option<String>)>,
        palette: &Palette,
    ) -> Option<Self> {
        let first = members.first()?;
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
        if ink && grouped && cap.accordion {
            if !hovered.is_some_and(|(index, _)| members.iter().any(|m| *index == m.index)) {
                members.truncate(1);
            } else if cap.accordion_direction == BarAccordionDirection::Start {
                members.rotate_left(1);
            }
        }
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
        Some(Self {
            members: laid_out,
            padding,
            width: cursor + 2.0 * padding,
            cross,
            cap,
            scale,
            grouped,
            ink,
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
            if let Some(run) = Run::new(same, spacing, hovered, palette) {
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
            if run.ink {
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
            let interactive: Vec<_> = run
                .members
                .iter()
                .enumerate()
                .filter(|(_, (_, m))| m.interactive && m.has_ink())
                .collect();
            let mut hit_index = 0_usize;
            for (member_index, (member_offset, member)) in run.members.iter().enumerate() {
                let main = shell_main + run.padding + member_offset.round();
                let end = main + member.len;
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
                    let to_main = |offset: f32| shell_main + run.padding + offset.round();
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
                if member.interactive && member.has_ink() {
                    if let Some(rect) = clip_rect(
                        axes.rect(hit_start, cross, hit_end - hit_start, thickness),
                        clip,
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
                member.paint(ops, hits, state, rect, clip);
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
        let (hovered, _) = paint_configured_bar_scene_with_resources(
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
}
