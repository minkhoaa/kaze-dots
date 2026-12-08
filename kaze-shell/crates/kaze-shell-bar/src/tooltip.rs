use kaze_render::core::styles::{ColorF, FillStyle, Mat3, Radii, RectStyle};
use kaze_render::core::Rect as RenderRect;
use kaze_render::scene::graph::{TextAlign, TextBaselineMode, TextPayload, TextWrap};
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::Label;
use kaze_ui::kit_layout::{ColorRole, Palette};
use kaze_ui::widget::Widget;
use kaze_ui::{DrawList, Rect, ThemeStyle, UiRoot, WidgetKind};

pub const XDG_ANCHOR_NONE: u32 = 0;
pub const XDG_ANCHOR_TOP: u32 = 1;
pub const XDG_ANCHOR_BOTTOM: u32 = 2;
pub const XDG_ANCHOR_LEFT: u32 = 3;
pub const XDG_ANCHOR_RIGHT: u32 = 4;

pub const XDG_GRAVITY_NONE: u32 = 0;
pub const XDG_GRAVITY_TOP: u32 = 1;
pub const XDG_GRAVITY_BOTTOM: u32 = 2;
pub const XDG_GRAVITY_LEFT: u32 = 3;
pub const XDG_GRAVITY_RIGHT: u32 = 4;

pub const XDG_CONSTRAINT_SLIDE_X: u32 = 1;
pub const XDG_CONSTRAINT_SLIDE_Y: u32 = 2;
pub const XDG_CONSTRAINT_FLIP_X: u32 = 4;
pub const XDG_CONSTRAINT_FLIP_Y: u32 = 8;
pub const XDG_CONSTRAINT_ALL: u32 =
    XDG_CONSTRAINT_SLIDE_X | XDG_CONSTRAINT_SLIDE_Y | XDG_CONSTRAINT_FLIP_X | XDG_CONSTRAINT_FLIP_Y;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl AnchorRect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width: width.max(1),
            height: height.max(1),
        }
    }

    pub fn from_rect(rect: Rect, origin: (i32, i32)) -> Self {
        Self::new(
            origin.0 + rect.x.round() as i32,
            origin.1 + rect.y.round() as i32,
            rect.width.round().max(1.0) as i32,
            rect.height.round().max(1.0) as i32,
        )
    }

    pub fn as_tuple(self) -> (i32, i32, i32, i32) {
        (self.x, self.y, self.width.max(1), self.height.max(1))
    }

    pub fn center_x(self) -> i32 {
        self.x + self.width / 2
    }

    pub fn center_y(self) -> i32 {
        self.y + self.height / 2
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipPlacement {
    Above,
    #[default]
    Below,
    Left,
    Right,
}

pub fn tooltip_placement_away_from_edge(edge: &str) -> TooltipPlacement {
    match edge {
        "bottom" => TooltipPlacement::Above,
        "left" => TooltipPlacement::Right,
        "right" => TooltipPlacement::Left,
        _ => TooltipPlacement::Below,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupPositioning {
    pub anchor_rect: AnchorRect,
    pub size: (u32, u32),
    pub anchor: u32,
    pub gravity: u32,
    pub constraint_adjustment: u32,
    pub offset: (i32, i32),
}

pub struct Tooltip {
    pub root: UiRoot,
    pub text: String,
    pub size: (u32, u32),
    opacity: f32,
}

impl Tooltip {
    pub fn new(text: impl Into<String>, x: f32, y: f32, _style: &ThemeStyle) -> Self {
        let text = text.into();
        let lines: Vec<&str> = if text.is_empty() {
            vec![""]
        } else {
            text.lines().collect()
        };
        let line_count = lines.len().max(1);
        let measured_w = with_exact_text(|engine| {
            lines
                .iter()
                .map(|line| {
                    let spec = Label {
                        size: 12.0,
                        weight: 600,
                        ..Label::new(line)
                    }
                    .spec(1.0, None);
                    engine.measure_text(&spec).width
                })
                .fold(0.0_f32, f32::max)
        });
        let width = (measured_w.ceil() + 20.0).clamp(36.0, 360.0) as u32;
        let height = if line_count <= 1 {
            28
        } else {
            (10 + line_count as u32 * 18).max(28)
        };
        let mut root = UiRoot::new();
        let bg = root.insert(Widget::new(WidgetKind::Button(text.clone())));
        root.set_rect(
            bg,
            Rect {
                x,
                y,
                width: width as f32,
                height: height as f32,
            },
        );
        Self {
            root,
            text,
            size: (width.max(1), height),
            opacity: 1.0,
        }
    }

    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn popup_positioning(
        edge: &str,
        anchor_rect: AnchorRect,
        size: (u32, u32),
        gap: i32,
    ) -> PopupPositioning {
        let gap = gap.max(0);
        let (anchor, gravity, offset) = match tooltip_placement_away_from_edge(edge) {
            TooltipPlacement::Above => (XDG_ANCHOR_TOP, XDG_GRAVITY_TOP, (0, -gap)),
            TooltipPlacement::Below => (XDG_ANCHOR_BOTTOM, XDG_GRAVITY_BOTTOM, (0, gap)),
            TooltipPlacement::Left => (XDG_ANCHOR_LEFT, XDG_GRAVITY_LEFT, (-gap, 0)),
            TooltipPlacement::Right => (XDG_ANCHOR_RIGHT, XDG_GRAVITY_RIGHT, (gap, 0)),
        };
        PopupPositioning {
            anchor_rect,
            size: (size.0.max(1), size.1.max(1)),
            anchor,
            gravity,
            constraint_adjustment: XDG_CONSTRAINT_ALL,
            offset,
        }
    }

    pub fn screen_anchor_rect(surface_origin: (i32, i32), local_rect: Rect) -> AnchorRect {
        AnchorRect::from_rect(local_rect, surface_origin)
    }

    pub fn dock_surface_origin(
        edge: &str,
        monitor_size: (u32, u32),
        dock_size: (u32, u32),
        margin_edge: i32,
        margin_ends: i32,
    ) -> (i32, i32) {
        let mw = monitor_size.0 as i32;
        let mh = monitor_size.1 as i32;
        let dw = dock_size.0 as i32;
        let dh = dock_size.1 as i32;
        let edge_pad = margin_edge.max(0);
        let ends_pad = margin_ends.max(0);
        match edge {
            "top" => ((mw - dw) / 2 + ends_pad, edge_pad),
            "left" => (edge_pad, (mh - dh) / 2 + ends_pad),
            "right" => (mw - dw - edge_pad, (mh - dh) / 2 + ends_pad),
            _ => ((mw - dw) / 2 + ends_pad, mh - dh - edge_pad),
        }
    }

    pub fn bar_surface_origin(
        edge: &str,
        monitor_size: (u32, u32),
        bar_size: (u32, u32),
        margin_edge: i32,
        margin_ends: i32,
    ) -> (i32, i32) {
        let mw = monitor_size.0 as i32;
        let mh = monitor_size.1 as i32;
        let bw = bar_size.0 as i32;
        let bh = bar_size.1 as i32;
        let edge_pad = margin_edge.max(0);
        let ends_pad = margin_ends.max(0);
        match edge {
            "bottom" => (ends_pad, mh - bh - edge_pad),
            "left" => (edge_pad, ends_pad),
            "right" => (mw - bw - edge_pad, ends_pad),
            _ => (ends_pad, edge_pad),
        }
    }

    pub fn layer_position(
        edge: &str,
        monitor_size: (u32, u32),
        screen_anchor: AnchorRect,
        tip_size: (u32, u32),
        gap: i32,
    ) -> (i32, i32) {
        let mw = monitor_size.0 as i32;
        let mh = monitor_size.1 as i32;
        let tw = tip_size.0 as i32;
        let th = tip_size.1 as i32;
        let max_x = (mw - tw - 8).max(8);
        let max_y = (mh - th - 8).max(8);
        let gap = gap.max(2);
        match tooltip_placement_away_from_edge(edge) {
            TooltipPlacement::Above => (
                (screen_anchor.center_x() - tw / 2).clamp(8, max_x),
                (screen_anchor.y - gap - th).clamp(8, max_y),
            ),
            TooltipPlacement::Below => (
                (screen_anchor.center_x() - tw / 2).clamp(8, max_x),
                (screen_anchor.y + screen_anchor.height + gap).clamp(8, max_y),
            ),
            TooltipPlacement::Left => (
                (screen_anchor.x - gap - tw).clamp(8, max_x),
                (screen_anchor.center_y() - th / 2).clamp(8, max_y),
            ),
            TooltipPlacement::Right => (
                (screen_anchor.x + screen_anchor.width + gap).clamp(8, max_x),
                (screen_anchor.center_y() - th / 2).clamp(8, max_y),
            ),
        }
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> Scene {
        self.scene_with_opacity(style, self.opacity)
    }

    pub fn scene_with_opacity(&mut self, style: &ThemeStyle, opacity: f32) -> Scene {
        let (w, h) = self.size;
        let opacity = opacity.clamp(0.0, 1.0);
        let palette = Palette::from_theme_style(style);
        let bg = palette.color(ColorRole::SurfaceContainerHigh);
        let border = palette.color(ColorRole::OutlineVariant);
        let fg = palette.color(ColorRole::OnSurface);
        let mut paint = PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops: Vec::new(),
        };
        if opacity <= 0.001 {
            return Scene::from_paint_scene(paint);
        }
        paint.ops.push(PaintOp::Rect {
            rect: RenderRect::new(
                0.5,
                0.5,
                (w as f32 - 1.0).max(1.0),
                (h as f32 - 1.0).max(1.0),
            ),
            style: RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(bg.r, bg.g, bg.b, 0.96 * opacity)),
                border_color: ColorF::rgba(border.r, border.g, border.b, border.a * opacity),
                border_width: 1.0,
                radii: Radii::uniform(10.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        let lines: Vec<&str> = if self.text.is_empty() {
            Vec::new()
        } else {
            self.text.lines().collect()
        };
        let line_count = lines.len().max(1);
        if line_count <= 1 {
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(10.0, 0.0, (w as f32 - 20.0).max(1.0), h as f32),
                payload: TextPayload {
                    text: self.text.clone(),
                    font_family: String::new(),
                    font_size: 12.0,
                    font_weight: 600,
                    italic: false,
                    color: ColorF::rgba(fg.r, fg.g, fg.b, fg.a * opacity),
                    align: TextAlign::Start,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: true,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
        } else {
            let line_h = ((h as f32 - 10.0) / line_count as f32).max(14.0);
            for (idx, line) in lines.into_iter().enumerate() {
                paint.ops.push(PaintOp::Text {
                    rect: RenderRect::new(
                        10.0,
                        5.0 + idx as f32 * line_h,
                        (w as f32 - 20.0).max(1.0),
                        line_h,
                    ),
                    payload: TextPayload {
                        text: line.to_owned(),
                        font_family: String::new(),
                        font_size: 12.0,
                        font_weight: if idx == 0 { 700 } else { 600 },
                        italic: false,
                        color: ColorF::rgba(
                            fg.r,
                            fg.g,
                            fg.b,
                            (if idx == 0 { fg.a } else { fg.a * 0.78 }) * opacity,
                        ),
                        align: TextAlign::Start,
                        wrap: TextWrap::None,
                        max_lines: 1,
                        ellipsis: true,
                        baseline_mode: TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::identity(),
                });
            }
        }
        Scene::from_paint_scene(paint)
    }
}
