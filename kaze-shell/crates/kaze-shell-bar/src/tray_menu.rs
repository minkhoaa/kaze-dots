use kaze_render::core::styles::{ColorF, FillStyle, Mat3, Radii, RectStyle};
use kaze_render::scene::graph::{GlyphPayload, TextAlign, TextBaselineMode, TextPayload, TextWrap};
use kaze_render::{PaintOp, PaintScene, Scene};
use kaze_ui::widget::Widget;
use kaze_ui::{
    concentric_radius, is_dark_surface, kds_hairline_decorative, kds_specular_top, DrawList,
    LayoutPreset, Palette, Point, Rect, ThemeStyle, UiRoot, WidgetKind, DEFAULT_UI_FONT_FAMILY,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuItem {
    Entry {
        id: i32,
        label: String,
        enabled: bool,
        checked: Option<bool>,
        children: Vec<TrayMenuItem>,
    },
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuView {
    pub items: Vec<TrayMenuItem>,
}

struct FlatRow {
    rect: Rect,
    id: i32,
    label: String,
    enabled: bool,
    checked: Option<bool>,
    depth: usize,
    separator: bool,
}

pub struct TrayMenu {
    pub root: UiRoot,
    pub size: (u32, u32),
    pub entries: Vec<(Rect, i32, bool)>,
    rows: Vec<FlatRow>,
}

impl TrayMenu {
    pub fn new(view: &TrayMenuView, width: u32, style: &ThemeStyle) -> Self {
        let mut root = UiRoot::new();
        let mut entries = Vec::new();
        let mut rows = Vec::new();
        let width_f = width.max(144) as f32;
        const PAD: f32 = 6.0;
        const ROW_GAP: f32 = 2.0;
        const ROW_H: f32 = 32.0;
        let mut y = PAD;
        fn insert(
            items: &[TrayMenuItem],
            root: &mut UiRoot,
            entries: &mut Vec<(Rect, i32, bool)>,
            rows: &mut Vec<FlatRow>,
            y: &mut f32,
            width: f32,
            depth: usize,
        ) {
            for item in items {
                match item {
                    TrayMenuItem::Separator => {
                        let sep_rect = Rect {
                            x: PAD + 8.0,
                            y: *y + 3.0,
                            width: (width - 2.0 * (PAD + 8.0)).max(1.0),
                            height: 1.0,
                        };
                        let id = root.insert(Widget::new(WidgetKind::Separator));
                        root.set_rect(id, sep_rect);
                        rows.push(FlatRow {
                            rect: sep_rect,
                            id: 0,
                            label: String::new(),
                            enabled: false,
                            checked: None,
                            depth,
                            separator: true,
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
                        let rect = Rect {
                            x: PAD,
                            y: *y,
                            width: (width - 2.0 * PAD).max(1.0),
                            height: ROW_H,
                        };
                        let widget_id = root.insert(Widget::new(if *enabled {
                            WidgetKind::Button(label.clone())
                        } else {
                            WidgetKind::Label(label.clone())
                        }));
                        root.set_rect(widget_id, rect);
                        entries.push((rect, *menu_id, *enabled));
                        rows.push(FlatRow {
                            rect,
                            id: *menu_id,
                            label: label.clone(),
                            enabled: *enabled,
                            checked: *checked,
                            depth,
                            separator: false,
                        });
                        *y += ROW_H + ROW_GAP;
                        insert(children, root, entries, rows, y, width, depth + 1);
                    }
                }
            }
        }
        insert(
            &view.items,
            &mut root,
            &mut entries,
            &mut rows,
            &mut y,
            width_f,
            0,
        );
        let _ = style;
        let total_h = (y - if rows.is_empty() { 0.0 } else { ROW_GAP } + PAD).max(40.0);
        Self {
            root,
            size: (width_f.ceil() as u32, total_h.ceil() as u32),
            entries,
            rows,
        }
    }

    pub fn hit_menu_id(&self, x: f32, y: f32) -> Option<i32> {
        let pt = Point { x, y };
        self.entries
            .iter()
            .find_map(|(rect, id, enabled)| (*enabled && rect.contains(pt)).then_some(*id))
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> Scene {
        self.scene_for_preset(style, LayoutPreset::Island, None)
    }

    pub fn scene_for_preset(
        &mut self,
        style: &ThemeStyle,
        preset: LayoutPreset,
        hovered_id: Option<i32>,
    ) -> Scene {
        let palette = Palette::from_theme_style(style);
        let geom = preset.geometry();
        let outer_r = geom.card_radius.min(12.0);
        let inner_r = concentric_radius(outer_r, 6.0);
        let surface_c = ColorF::rgba(
            palette.surface_container_high.r,
            palette.surface_container_high.g,
            palette.surface_container_high.b,
            0.96,
        );
        let dark = is_dark_surface(surface_c);
        let border_c = kds_hairline_decorative(&palette);
        let specular_c = kds_specular_top(&palette);
        let text_c = ColorF::rgba(
            palette.on_surface.r,
            palette.on_surface.g,
            palette.on_surface.b,
            1.0,
        );
        let muted_c = ColorF::rgba(
            palette.on_surface_variant.r,
            palette.on_surface_variant.g,
            palette.on_surface_variant.b,
            0.65,
        );
        let accent_c = ColorF::rgba(palette.primary.r, palette.primary.g, palette.primary.b, 1.0);
        let hover_c = ColorF::rgba(
            palette.hover.r,
            palette.hover.g,
            palette.hover.b,
            palette.hover.a,
        );
        let mut ops = Vec::new();
        ops.push(PaintOp::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32),
            style: RectStyle {
                fill: FillStyle::Solid(surface_c),
                radii: Radii::uniform(outer_r),
                border_color: border_c,
                border_width: 1.0,
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        if specular_c.a > 0.0 && self.size.0 > 8 {
            let inset_x = outer_r.max(2.0);
            let span = (self.size.0 as f32 - 2.0 * inset_x).max(0.0);
            if span >= 2.0 {
                ops.push(PaintOp::Rect {
                    rect: kaze_render::Rect::new(inset_x, 1.0, span, 1.0),
                    style: RectStyle {
                        fill: FillStyle::Solid(specular_c),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
        }
        for row in &self.rows {
            if row.separator {
                ops.push(PaintOp::Rect {
                    rect: kaze_render::Rect::new(
                        row.rect.x,
                        row.rect.y,
                        row.rect.width,
                        row.rect.height,
                    ),
                    style: RectStyle {
                        fill: FillStyle::Solid(ColorF::rgba(
                            border_c.r, border_c.g, border_c.b, 0.16,
                        )),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
                continue;
            }
            let hovered = row.enabled && hovered_id == Some(row.id);
            let checked = row.checked == Some(true);
            if hovered {
                ops.push(PaintOp::Rect {
                    rect: kaze_render::Rect::new(
                        row.rect.x,
                        row.rect.y,
                        row.rect.width,
                        row.rect.height,
                    ),
                    style: RectStyle {
                        fill: FillStyle::Solid(hover_c),
                        radii: Radii::uniform(inner_r),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            } else if checked {
                ops.push(PaintOp::Rect {
                    rect: kaze_render::Rect::new(
                        row.rect.x,
                        row.rect.y,
                        row.rect.width,
                        row.rect.height,
                    ),
                    style: RectStyle {
                        fill: FillStyle::Solid(accent_c.with_alpha(if dark { 0.12 } else { 0.10 })),
                        radii: Radii::uniform(inner_r),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            let indent = (row.depth.min(6) as f32) * 12.0;
            let mut text_x = row.rect.x + 10.0 + indent;
            if checked {
                ops.push(PaintOp::Glyph {
                    rect: kaze_render::Rect::new(
                        text_x,
                        row.rect.y + (row.rect.height - 14.0) * 0.5,
                        14.0,
                        14.0,
                    ),
                    payload: GlyphPayload {
                        name: "check".to_owned(),
                        size: 12.0,
                        color: accent_c,
                    },
                    transform: Mat3::identity(),
                });
                text_x += 18.0;
            } else if row.checked == Some(false) {
                text_x += 18.0;
            }
            let text_w = (row.rect.x + row.rect.width - 8.0 - text_x).max(1.0);
            ops.push(PaintOp::Text {
                rect: kaze_render::Rect::new(text_x, row.rect.y, text_w, row.rect.height),
                payload: TextPayload {
                    text: row.label.clone(),
                    font_family: DEFAULT_UI_FONT_FAMILY.to_owned(),
                    font_size: 13.0,
                    font_weight: 500,
                    italic: false,
                    color: if row.enabled { text_c } else { muted_c },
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
        Scene::from_paint_scene(PaintScene {
            width: self.size.0,
            height: self.size.1,
            scale: 1.0,
            ops,
        })
    }
}
