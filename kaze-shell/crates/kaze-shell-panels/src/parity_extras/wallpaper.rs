use super::*;
use crate::wallpaper_panel::{fill_mode_label, parse_solid_color_hex};
use kaze_render::core::styles::{ImageFitMode, ImageStyle};
use kaze_render::core::Texture;
use kaze_ui::kit_controls::{Segment, Segmented, Toggle, ToggleSize};

#[derive(Clone, Debug, Default)]
pub struct WallpaperTile<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub thumbnail: Option<&'a Texture>,
    pub color: Option<ColorF>,
    pub active: bool,
    pub favorite: bool,
    pub directory: bool,
    pub loading: bool,
}

const WALLPAPER_PANEL_WIDTH: f32 = 980.0;
const WALLPAPER_PANEL_HEIGHT: f32 = 700.0;
const COLUMNS: usize = 5;
const TILE_CAPTION: f32 = Style::SPACE_XS + Style::FONT_SIZE_CAPTION * 1.4;
const UNFAVORITED_STAR_COLOR: ColorF = ColorF::rgba(1.0, 1.0, 1.0, 0.94);

#[derive(Clone, Debug)]
pub struct WallpaperState<'a> {
    pub tiles: &'a [WallpaperTile<'a>],
    pub filter: &'a str,
    pub input: Option<&'a TextInput>,
    pub cursor: Option<usize>,
    pub now_ms: u64,
    pub flatten: bool,
    pub can_navigate_up: bool,
    pub current_subdir: &'a str,
    pub monitor: &'a str,
    pub palette_name: &'a str,
    pub source: usize,
    pub crop: &'a str,
    pub mode: usize,
    pub sort_glyph: &'a str,
    pub selected: Option<usize>,
    pub current_favorite: bool,
    pub favorites_only: bool,
    pub show_names: bool,
    pub scroll_offset: f32,
    pub grid_pointer: Option<Point>,
    pub monitor_menu_open: bool,
    pub monitor_options: &'a [&'a str],
    pub palette_menu_open: bool,
    pub palette_options: &'a [&'a str],
    pub color_picker_open: bool,
    pub color_presets: &'a [&'a str],
    pub popup_progress: Option<f32>,
    pub interaction: Interaction<'a>,
}

impl WallpaperState<'_> {
    pub fn row_stride(ui_scale: f32, show_names: bool) -> f32 {
        let scale = positive(ui_scale);
        let caption = if show_names {
            0.0
        } else {
            scale * TILE_CAPTION
        };
        scale * (180.0 * 0.78) - caption + scale * Style::SPACE_MD
    }

    pub fn content_extent(count: usize, ui_scale: f32, show_names: bool) -> f32 {
        let stride = Self::row_stride(ui_scale, show_names);
        let gap = positive(ui_scale) * Style::SPACE_MD;
        (count.div_ceil(COLUMNS) as f32 * stride - gap).max(0.0)
    }

    pub fn last_wheel_row(
        count: usize,
        ui_scale: f32,
        show_names: bool,
        viewport_height: f32,
    ) -> usize {
        let extent = Self::content_extent(count, ui_scale, show_names);
        let stride = Self::row_stride(ui_scale, show_names);
        ((extent - viewport_height).max(0.0) / stride).ceil() as usize
    }

    pub fn complete_caption_rows(
        style: &ExtraStyle,
        show_names: bool,
        viewport_height: f32,
    ) -> Option<usize> {
        if !show_names {
            return None;
        }
        let gap = positive(style.ui_scale) * Style::SPACE_MD;
        let stride = Self::row_stride(style.ui_scale, true);
        Some(((viewport_height + gap) / stride).floor().max(1.0) as usize)
    }
}

impl Default for WallpaperState<'_> {
    fn default() -> Self {
        Self {
            tiles: &[],
            filter: "",
            input: None,
            cursor: None,
            now_ms: 0,
            flatten: false,
            can_navigate_up: false,
            current_subdir: "",
            monitor: "ALL",
            palette_name: "Kanagawa",
            source: 0,
            crop: "Crop",
            mode: 0,
            sort_glyph: "sort-a-z",
            selected: None,
            current_favorite: false,
            favorites_only: false,
            show_names: true,
            scroll_offset: 0.0,
            grid_pointer: None,
            monitor_menu_open: false,
            monitor_options: &[],
            palette_menu_open: false,
            palette_options: &[],
            color_picker_open: false,
            color_presets: &[],
            popup_progress: None,
            interaction: Interaction::default(),
        }
    }
}

pub fn render_wallpaper_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &WallpaperState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    render_popup(
        palette,
        style,
        px(WALLPAPER_PANEL_WIDTH),
        px(WALLPAPER_PANEL_HEIGHT),
        panel_frame(style),
        |canvas, bounds| {
            let panel_pad = px(if expressive {
                Style::PANEL_PADDING + Style::SPACE_XS
            } else {
                Style::PANEL_PADDING
            });
            let inner = inset(bounds, panel_pad, panel_pad);
            let gap = px(if expressive { 10.0 } else { Style::SPACE_SM });
            let side = px(Style::CONTROL_HEIGHT_SM);
            let end = right(inner);
            let y = inner.y;
            let title = draw.label(
                canvas,
                "Wallpaper",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            );
            let title_width = title.measure(canvas, None).width;
            title.draw(canvas, rect(inner.x, y, title_width, side));
            let mut search_x = inner.x + title_width + gap;
            if state.can_navigate_up {
                draw.icon(
                    canvas,
                    "navigate-up",
                    "arrow-left",
                    rect(search_x, y, side, side),
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
                search_x += side + gap;
            }
            let sort_glyph = if state.sort_glyph.is_empty() {
                "sort-a-z"
            } else {
                state.sort_glyph
            };
            let mut x = end;
            for (id, glyph) in [
                ("close", "close"),
                ("refresh", "refresh"),
                ("sort", sort_glyph),
                ("color", "color-picker"),
                ("random", "arrows-shuffle"),
            ] {
                x -= side;
                draw.icon(
                    canvas,
                    id,
                    glyph,
                    rect(x, y, side, side),
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
                x -= gap;
            }
            x -= px(136.0);
            select(
                canvas,
                draw,
                "monitor",
                state.monitor,
                rect(x, y, px(136.0), side),
            );
            x -= gap + px(40.0);
            let flatten_ctrl = draw.input.control("flatten");
            if expressive {
                let geom = ToggleSize::Md.geometry(
                    Point { x, y: y + px(4.0) },
                    canvas.theme,
                    if state.flatten { 1.0 } else { 0.0 },
                    canvas.rtl,
                );
                let (track_role, thumb_role) = if state.flatten {
                    (ColorRole::Primary, ColorRole::OnPrimary)
                } else if flatten_ctrl.hovered {
                    (ColorRole::Hover, ColorRole::OnSurface)
                } else {
                    (
                        ColorRole::SurfaceContainerHighest,
                        ColorRole::OnSurfaceVariant,
                    )
                };
                canvas.rect(
                    geom.track,
                    geom.track.height * 0.5,
                    canvas.color(track_role),
                );
                canvas.rect(geom.thumb, geom.thumb.width * 0.5, canvas.color(thumb_role));
                canvas.hit("flatten", geom.track, flatten_ctrl);
            } else {
                Toggle::new(ToggleSize::Md, state.flatten).draw(
                    canvas,
                    "flatten",
                    Point { x, y: y + px(4.0) },
                    flatten_ctrl,
                );
            }
            let flatten = draw.label(
                canvas,
                "Flatten",
                Style::FONT_SIZE_BODY,
                400,
                ColorRole::OnSurfaceVariant,
            );
            let w = flatten.measure(canvas, None).width;
            let flatten_left = x - gap - w;
            flatten.draw(canvas, rect(flatten_left, y, w, side));
            let search_avail = (flatten_left - gap - search_x).max(px(64.0));
            let search_w = search_avail.min(px(184.0));
            draw.search_with_state(
                canvas,
                rect(search_x, y, search_w, side),
                state.input,
                state.filter,
                state.cursor,
                "Filter...",
                true,
                !state.filter.is_empty(),
                state.now_ms,
            );

            let y = y + side + gap;
            let modes = ["Dark", "Light", "Auto"];
            let sources = ["Built-In", "Wallpaper", "Custom"];
            let mode_w = segments_width(canvas, draw, &modes);
            let source_w = segments_width(canvas, draw, &sources);
            segments(
                canvas,
                draw,
                "theme-mode",
                &modes,
                state.mode,
                rect(end - mode_w, y, mode_w, side),
            );
            let crop_x = end - mode_w - gap - px(100.0);
            select(
                canvas,
                draw,
                "crop",
                fill_mode_label(state.crop),
                rect(crop_x, y, px(100.0), side),
            );
            segments(
                canvas,
                draw,
                "palette-source",
                &sources,
                state.source,
                rect(inner.x, y, source_w, side),
            );
            let mut x = inner.x + source_w + gap;
            let fav_w = if expressive {
                (draw
                    .label(
                        canvas,
                        "Favorites",
                        Style::FONT_SIZE_BODY,
                        600,
                        ColorRole::OnSurface,
                    )
                    .measure(canvas, None)
                    .width
                    + px(24.0))
                .max(px(88.0))
            } else {
                px(84.0)
            };
            if !state.palette_name.is_empty() {
                let max_palette_w = (crop_x - gap - fav_w - gap - side - gap - x)
                    .min(px(160.0))
                    .max(px(64.0));
                let palette_w = (draw
                    .label(
                        canvas,
                        state.palette_name,
                        Style::FONT_SIZE_BODY,
                        400,
                        ColorRole::OnSurface,
                    )
                    .measure(canvas, None)
                    .width
                    + 2.0 * gap)
                    .clamp(px(80.0).min(max_palette_w), max_palette_w);
                draw.button(
                    canvas,
                    Button {
                        align: TextAlign::Start,
                        padding_x: Some(gap),
                        ..Button::new("palette", state.palette_name, ButtonVariant::Tonal)
                    },
                    rect(x, y, palette_w, side),
                );
                x += palette_w + gap;
            }
            draw.icon(
                canvas,
                "favorite-current",
                if state.current_favorite {
                    "star-filled"
                } else {
                    "star"
                },
                rect(x, y, side, side),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            x += side + gap;
            let fav_variant = if state.favorites_only {
                ButtonVariant::TabActive
            } else {
                ButtonVariant::Tonal
            };
            draw.button(
                canvas,
                Button::new("favorites-filter", "Favorites", fav_variant),
                rect(x, y, fav_w.min((crop_x - gap - x).max(px(48.0))), side),
            );
            let top = y + side + gap;
            paint_grid(
                canvas,
                draw,
                rect(inner.x, top, inner.width, bottom(inner) - top),
                state,
            );
            let popup_p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
            let draw_wp_popup = |canvas: &mut ControlCanvas<'_>| {
                if state.monitor_menu_open {
                    let items = if state.monitor_options.is_empty() {
                        &["ALL"][..]
                    } else {
                        state.monitor_options
                    };
                    paint_dropdown_popover(
                        canvas,
                        draw,
                        inner,
                        rect(
                            right(inner) - px(260.0),
                            inner.y + side + gap,
                            px(200.0),
                            px(220.0),
                        ),
                        "Target Monitor",
                        items,
                        state.monitor,
                        "monitor-select",
                    );
                } else if state.palette_menu_open {
                    paint_dropdown_popover(
                        canvas,
                        draw,
                        inner,
                        rect(inner.x, y + side + gap, px(220.0), px(260.0)),
                        "Color Palette",
                        state.palette_options,
                        state.palette_name,
                        "palette-select",
                    );
                } else if state.color_picker_open {
                    let presets = if state.color_presets.is_empty() {
                        &[
                            "#1E1E2E", "#1F1F28", "#282828", "#2E3440", "#0F172A", "#1E293B",
                            "#18181B", "#262626", "#312E81", "#14532D", "#7F1D1D", "#0C4A6E",
                        ][..]
                    } else {
                        state.color_presets
                    };
                    paint_color_popover(
                        canvas,
                        draw,
                        inner,
                        rect(
                            right(inner) - px(240.0),
                            inner.y + side + gap,
                            px(220.0),
                            px(180.0),
                        ),
                        presets,
                    );
                }
            };
            if (state.monitor_menu_open || state.palette_menu_open || state.color_picker_open)
                && popup_p < 0.999
            {
                let alpha = kaze_render::animation::Easing::EmphasizedDecel
                    .sample((popup_p * 1.3).clamp(0.0, 1.0));
                canvas.opacity(alpha, |canvas| {
                    canvas.translated(0.0, -12.0 * (1.0 - popup_p), draw_wp_popup);
                });
            } else {
                draw_wp_popup(canvas);
            }
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_dropdown_popover(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    backdrop: Rect,
    bounds: Rect,
    heading: &str,
    options: &[&str],
    active: &str,
    prefix: &str,
) {
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    let pad = px(if expressive {
        Style::SPACE_MD
    } else {
        Style::SPACE_SM
    });
    let gap = px(if expressive { 6.0 } else { Style::SPACE_XS });
    let btn_h = px(Style::CONTROL_HEIGHT_SM);
    canvas.hit("menu-close", backdrop, ControlState::default());
    canvas.frame(
        bounds,
        Radii::uniform(canvas.theme.radius(if expressive {
            Style::RADIUS_XL + Style::SPACE_XS
        } else {
            Style::RADIUS_LG
        })),
        canvas.color(ColorRole::SurfaceContainerHigh),
        canvas
            .theme
            .popup_borders
            .then(|| (canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
    );
    let inner = inset(bounds, pad, pad);
    let head_h = px(Style::FONT_SIZE_CAPTION + Style::SPACE_SM);
    draw.label(
        canvas,
        heading,
        Style::FONT_SIZE_CAPTION,
        700,
        ColorRole::OnSurfaceVariant,
    )
    .draw(canvas, rect(inner.x, inner.y, inner.width, head_h));
    let mut cy = inner.y + head_h + gap;
    for opt in options {
        if cy + btn_h > bottom(inner) + 1.0 {
            break;
        }
        let id = format!("{prefix}:{opt}");
        let row_rect = rect(inner.x, cy, inner.width, btn_h);
        if expressive {
            let ctrl = draw.input.control(&id);
            let active_opt = *opt == active;
            let (bg, fg) = if active_opt {
                (Some(ColorRole::Primary), ColorRole::OnPrimary)
            } else if ctrl.pressed {
                (
                    Some(ColorRole::SecondaryContainer),
                    ColorRole::OnSecondaryContainer,
                )
            } else if ctrl.hovered || ctrl.focused {
                (
                    Some(ColorRole::SurfaceContainerHighest),
                    ColorRole::OnSurface,
                )
            } else {
                (None, ColorRole::OnSurface)
            };
            if let Some(role) = bg {
                canvas.rect(row_rect, btn_h * 0.5, canvas.color(role));
            }
            draw.label(
                canvas,
                opt,
                Style::FONT_SIZE_BODY,
                if active_opt { 700 } else { 500 },
                fg,
            )
            .draw(canvas, inset(row_rect, px(Style::SPACE_MD), 0.0));
            canvas.hit(&id, row_rect, ctrl);
        } else {
            draw.button(
                canvas,
                Button {
                    align: TextAlign::Start,
                    ..Button::new(
                        &id,
                        opt,
                        if *opt == active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
                row_rect,
            );
        }
        cy += btn_h + gap;
    }
}

fn paint_color_popover(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    backdrop: Rect,
    bounds: Rect,
    presets: &[&str],
) {
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    let pad = px(if expressive {
        Style::SPACE_MD
    } else {
        Style::SPACE_SM
    });
    let gap = px(if expressive { 6.0 } else { Style::SPACE_XS });
    canvas.hit("menu-close", backdrop, ControlState::default());
    canvas.frame(
        bounds,
        Radii::uniform(canvas.theme.radius(if expressive {
            Style::RADIUS_XL + Style::SPACE_XS
        } else {
            Style::RADIUS_LG
        })),
        canvas.color(ColorRole::SurfaceContainerHigh),
        canvas
            .theme
            .popup_borders
            .then(|| (canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
    );
    let inner = inset(bounds, pad, pad);
    let head_h = px(Style::FONT_SIZE_CAPTION + Style::SPACE_SM);
    draw.label(
        canvas,
        "Solid Color Wallpaper",
        Style::FONT_SIZE_CAPTION,
        700,
        ColorRole::OnSurfaceVariant,
    )
    .draw(canvas, rect(inner.x, inner.y, inner.width, head_h));
    let cols = 4;
    let sw = ((inner.width - gap * (cols - 1) as f32) / cols as f32).max(12.0);
    let sh = px(32.0);
    let top = inner.y + head_h + gap;
    for (idx, hex) in presets.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let swatch = rect(
            inner.x + col as f32 * (sw + gap),
            top + row as f32 * (sh + gap),
            sw,
            sh,
        );
        if bottom(swatch) > bottom(inner) {
            break;
        }
        let color_spec = if hex.starts_with("color:") {
            (*hex).to_owned()
        } else {
            format!("color:{hex}")
        };
        let fill = parse_solid_color_hex(&color_spec)
            .map(|(r, g, b)| {
                ColorF::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
            })
            .unwrap_or_else(|| canvas.color(ColorRole::Primary));
        let id = format!("color-preset:{hex}");
        let ctrl = draw.input.control(&id);
        let swatch_border = if ctrl.hovered || ctrl.focused {
            Some((
                canvas.color(ColorRole::Primary),
                if expressive {
                    px(Style::FOCUS_RING_WIDTH)
                } else {
                    Style::BORDER_WIDTH
                },
            ))
        } else {
            tonal_card_border(canvas, ColorRole::OutlineVariant, Style::BORDER_WIDTH)
        };
        canvas.frame(
            swatch,
            Radii::uniform(canvas.theme.radius(if expressive {
                Style::RADIUS_MD
            } else {
                Style::RADIUS_SM
            })),
            fill,
            swatch_border,
        );
        canvas.hit(&id, swatch, ctrl);
    }
}

fn select(canvas: &mut ControlCanvas<'_>, draw: Draw<'_>, id: &str, value: &str, bounds: Rect) {
    let expressive = draw.expressive();
    let state = draw.input.control(id);
    let paint = ButtonVariant::Tonal.colors(canvas.palette, canvas.theme, state, Some(true));
    let radii = if expressive {
        Radii::uniform(bounds.height * 0.5)
    } else {
        Radii::uniform(canvas.theme.radius(Style::RADIUS_MD))
    };
    canvas.frame(
        bounds,
        radii,
        paint.fill,
        (paint.border_width > 0.0).then_some((paint.border, paint.border_width)),
    );
    canvas.hit(id, bounds, state);
    let pad = draw.px(if expressive {
        Style::SPACE_MD
    } else {
        Style::SPACE_SM
    });
    let chevron = draw.px(Style::FONT_SIZE_CAPTION);
    let text_w = (bounds.width - pad * 2.5 - chevron).max(0.0);
    let mut text = draw.label(
        canvas,
        value,
        Style::FONT_SIZE_BODY,
        400,
        ColorRole::OnSurface,
    );
    text.color = Some(paint.content);
    text.draw(
        canvas,
        rect(bounds.x + pad, bounds.y, text_w, bounds.height),
    );
    canvas.glyph(
        rect(
            right(bounds) - pad - chevron,
            bounds.y,
            chevron,
            bounds.height,
        ),
        "chevron-down",
        chevron,
        paint.content,
    );
}

fn segments_width(canvas: &mut ControlCanvas<'_>, draw: Draw<'_>, values: &[&str]) -> f32 {
    let expressive = draw.expressive();
    let extra = if expressive { draw.px(12.0) } else { 0.0 };
    let weight = if expressive { 700 } else { 400 };
    values
        .iter()
        .map(|text| {
            draw.label(
                canvas,
                text,
                Style::FONT_SIZE_BODY,
                weight,
                ColorRole::OnSurface,
            )
            .measure(canvas, None)
            .width
                + draw.px(2.0 * Style::SPACE_SM)
        })
        .sum::<f32>()
        + extra
}

fn segments(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    id: &str,
    values: &[&str],
    selected: usize,
    bounds: Rect,
) {
    if draw.expressive() {
        let pad = draw.px(3.0);
        let body = inset(bounds, pad, pad);
        canvas.rect(
            bounds,
            bounds.height * 0.5,
            canvas
                .color(ColorRole::SurfaceContainer)
                .multiply_alpha(draw.style.card_opacity),
        );
        let widths: Vec<f32> = values
            .iter()
            .map(|text| {
                draw.label(
                    canvas,
                    text,
                    Style::FONT_SIZE_BODY,
                    600,
                    ColorRole::OnSurface,
                )
                .measure(canvas, None)
                .width
                    + draw.px(2.0 * Style::SPACE_SM)
            })
            .collect();
        let total: f32 = widths.iter().sum::<f32>().max(1.0);
        let mut x = body.x;
        for (i, (&text, raw_w)) in values.iter().zip(widths).enumerate() {
            let w = body.width * raw_w / total;
            let area = rect(x, body.y, w, body.height);
            let seg_id = format!("{id}/{i}");
            let ctrl = draw.input.control(&seg_id);
            let active = i == selected;
            let (bg, fg) = if active {
                (Some(ColorRole::Primary), ColorRole::OnPrimary)
            } else if ctrl.pressed {
                (
                    Some(ColorRole::PrimaryContainer),
                    ColorRole::OnPrimaryContainer,
                )
            } else if ctrl.hovered || ctrl.focused {
                (Some(ColorRole::Hover), ColorRole::OnHover)
            } else {
                (None, ColorRole::OnSurfaceVariant)
            };
            if let Some(role) = bg {
                canvas.rect(area, area.height * 0.5, canvas.color(role));
            }
            centered(draw.label(
                canvas,
                text,
                Style::FONT_SIZE_BODY,
                if active { 700 } else { 500 },
                fg,
            ))
            .draw(canvas, area);
            canvas.hit(&seg_id, area, ctrl);
            x += w;
        }
        return;
    }
    let items: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, &text)| Segment {
            state: draw.input.control(&format!("{id}/{i}")),
            ..Segment::new(text)
        })
        .collect();
    let mut control = Segmented::new(&items);
    control.compact = true;
    control.equal_widths = false;
    control.surface_opacity = draw.style.card_opacity;
    control.select(selected);
    let start = canvas.ops.len();
    control.draw(canvas, id, bounds);
    for op in &mut canvas.ops[start..] {
        if let kaze_render::PaintOp::Text { payload, .. } = op {
            payload.font_family.clone_from(&draw.style.font_family);
        }
    }
}

fn paint_grid(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    view: Rect,
    state: &WallpaperState<'_>,
) {
    let px = |n| draw.px(n);
    let query = state.filter.to_lowercase();
    let list: Vec<_> = state
        .tiles
        .iter()
        .enumerate()
        .filter(|(_, tile)| {
            (!state.favorites_only || (!tile.directory && tile.favorite))
                && (query.is_empty()
                    || tile.name.to_lowercase().contains(&query)
                    || tile.path.to_lowercase().contains(&query))
        })
        .collect();
    if list.is_empty() {
        canvas.hit("wallpaper-grid", view, ControlState::default());
        let message = if state.favorites_only {
            "No favorite wallpapers"
        } else {
            "No matching wallpapers"
        };
        let label = centered(draw.label(
            canvas,
            message,
            Style::FONT_SIZE_BODY,
            400,
            ColorRole::OnSurfaceVariant,
        ));
        let lh = label.measure(canvas, Some(view.width)).height;
        label.draw(
            canvas,
            rect(view.x, view.y + (view.height - lh) * 0.5, view.width, lh),
        );
        return;
    }
    let gap = px(Style::SPACE_MD);
    let caption = px(TILE_CAPTION);
    let w = (view.width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32;
    let stride = WallpaperState::row_stride(draw.style.ui_scale, state.show_names);
    let h = stride - gap;
    let extent = WallpaperState::content_extent(list.len(), draw.style.ui_scale, state.show_names);
    draw.scroll(
        canvas,
        "wallpaper-scrollbar",
        view,
        extent,
        state.scroll_offset,
        |canvas, offset| {
            canvas.hit("wallpaper-grid", view, ControlState::default());
            let first_row = (offset / stride).floor() as usize;
            let rows = (view.height / stride).ceil() as usize + 1;
            for (pos, &(index, tile)) in list
                .iter()
                .enumerate()
                .skip(first_row * COLUMNS)
                .take(rows * COLUMNS)
            {
                let x = view.x + (pos % COLUMNS) as f32 * (w + gap);
                let y = view.y + (pos / COLUMNS) as f32 * stride - offset;
                let cell = rect(x, y, w, h);
                let photo = inset(
                    rect(x, y, w, h - if state.show_names { caption } else { 0.0 }),
                    px(4.0),
                    px(4.0),
                );
                paint_tile(
                    canvas,
                    draw,
                    cell,
                    photo,
                    index,
                    tile,
                    state.selected == Some(index),
                    state.show_names,
                    state.grid_pointer.map(|p| Point {
                        x: view.x + p.x,
                        y: view.y + p.y,
                    }),
                );
            }
        },
    );
}

fn cover_thumbnail(path: &str, frame: Rect, scale: f32) -> Option<Texture> {
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return None;
    }
    let out_w = (frame.width * scale).ceil().max(1.0) as u32;
    let out_h = (frame.height * scale).ceil().max(1.0) as u32;
    kaze_render::load_cover_thumbnail(path, out_w, out_h)
}

#[allow(clippy::too_many_arguments)]
fn paint_tile(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    cell: Rect,
    photo: Rect,
    index: usize,
    tile: &WallpaperTile<'_>,
    selected: bool,
    show_names: bool,
    pointer: Option<Point>,
) {
    use ColorRole::*;
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    let id = format!("wallpaper:{index}");
    let size = px(if expressive {
        28.0
    } else {
        Style::CONTROL_HEIGHT_SM
    });
    let star_pad = if expressive { px(6.0) } else { 0.0 };
    let star_hit = |frame: Rect| {
        rect(
            right(frame) - size - star_pad,
            frame.y + star_pad,
            size,
            size,
        )
    };
    let mut control = draw.input.control(&id);
    if let Some(point) = pointer {
        control.hovered =
            cell.contains(point) && (tile.directory || !star_hit(photo).contains(point));
    }
    canvas.hit(&id, cell, control);
    let active = tile.active || selected || control.focused;
    let highlighted = active || control.hovered;
    let zoom = if active {
        1.04
    } else if control.hovered {
        1.025
    } else {
        1.0
    };
    let height = photo.height * zoom - if active { px(2.0) } else { 0.0 };
    let frame = center(photo, photo.width * zoom, height);
    let radius = canvas.theme.radius(if expressive {
        Style::RADIUS_LG + Style::SPACE_XS
    } else {
        Style::RADIUS_LG
    });
    let solid_color = tile.color.or_else(|| {
        parse_solid_color_hex(tile.path).map(|(r, g, b)| {
            ColorF::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
        })
    });
    let decoded = if tile.thumbnail.is_none()
        && !tile.loading
        && !tile.directory
        && solid_color.is_none()
        && !tile.path.is_empty()
    {
        cover_thumbnail(tile.path, photo, canvas.text_scale)
    } else {
        None
    };
    let border = canvas.color(if selected {
        Primary
    } else if tile.active || control.focused {
        if expressive {
            Primary
        } else {
            Secondary
        }
    } else if control.hovered {
        Hover
    } else {
        OutlineVariant
    });
    let bw = px(if highlighted {
        if expressive && !selected && !tile.active {
            Style::FOCUS_RING_WIDTH
        } else {
            Style::EMPHASIZED_BORDER_WIDTH
        }
    } else if canvas.theme.card_borders {
        Style::BORDER_WIDTH
    } else {
        0.0
    });
    if let Some(texture) = tile.thumbnail.or(decoded.as_ref()) {
        canvas.image(
            frame,
            texture,
            ImageStyle {
                fit_mode: ImageFitMode::Cover,
                radius,
                border_color: border,
                border_width: bw,
                ..ImageStyle::default()
            },
        );
    } else {
        canvas.frame(
            frame,
            Radii::uniform(radius),
            solid_color.unwrap_or_else(|| {
                canvas
                    .color(if expressive {
                        SurfaceContainerHigh
                    } else {
                        SurfaceContainer
                    })
                    .multiply_alpha(draw.style.card_opacity)
            }),
            (bw > 0.0).then_some((border, bw)),
        );
        if solid_color.is_none() {
            let glyph = if tile.directory {
                "folder"
            } else if tile.loading {
                "hourglass"
            } else {
                "photo"
            };
            let color = if tile.directory {
                canvas.color(Primary)
            } else {
                canvas.color(OnSurfaceVariant).multiply_alpha(0.5)
            };
            canvas.glyph(
                frame,
                glyph,
                frame.height * if tile.directory { 0.45 } else { 0.32 },
                color,
            );
        }
    }
    if !tile.directory {
        let star_id = format!("favorite:{index}");
        let hit = star_hit(if active { frame } else { photo });
        let mut state = draw.input.control(&star_id);
        if let Some(point) = pointer {
            state.hovered = hit.contains(point);
        }
        let glyph = if tile.favorite { "star-filled" } else { "star" };
        let fg = if tile.favorite || state.hovered {
            canvas.color(Primary)
        } else {
            UNFAVORITED_STAR_COLOR
        };
        let icon = px(Style::FONT_SIZE_BODY) * if expressive { 0.95 } else { zoom };
        if expressive {
            canvas.rect(
                hit,
                size * 0.5,
                canvas
                    .color(Shadow)
                    .multiply_alpha(if state.hovered || tile.favorite {
                        0.62
                    } else {
                        0.42
                    }),
            );
        } else {
            canvas.glyph(
                rect(hit.x, hit.y + px(1.0), size, size),
                glyph,
                icon,
                canvas.color(Shadow).multiply_alpha(0.58),
            );
        }
        canvas.glyph(hit, glyph, icon, fg);
        canvas.hit(&star_id, hit, state);
    }
    if show_names {
        let text = if tile.name.is_empty() {
            tile.path.rsplit('/').next().unwrap_or(tile.path)
        } else {
            tile.name
        };
        let role = if active {
            if expressive {
                Primary
            } else {
                Secondary
            }
        } else {
            OnSurfaceVariant
        };
        let label = centered(draw.label(
            canvas,
            text,
            Style::FONT_SIZE_CAPTION,
            if active && expressive { 700 } else { 400 },
            role,
        ));
        let height = label.measure(canvas, Some(photo.width)).height;
        label.draw(
            canvas,
            rect(
                photo.x,
                bottom(photo) + px(Style::SPACE_XS),
                photo.width,
                height,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn wallpaper_favorite_hit_stays_anchored_during_tile_hover() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let tiles = [WallpaperTile {
            path: "color:#203040",
            name: "Sample",
            ..WallpaperTile::default()
        }];
        for selected in [None, Some(0)] {
            let slot = |hovered| {
                let (_, hits) = render_wallpaper_parity(
                    &palette,
                    &style,
                    &WallpaperState {
                        tiles: &tiles,
                        selected,
                        interaction: Interaction {
                            hovered,
                            ..Interaction::default()
                        },
                        ..WallpaperState::default()
                    },
                );
                hits.iter()
                    .find(|hit| hit.id == "favorite:0")
                    .expect("favorite")
                    .rect
            };
            let resting = slot(None);
            assert_eq!(slot(Some("wallpaper:0")), resting);
            assert_eq!(slot(Some("favorite:0")), resting);
        }
    }

    #[test]
    fn wallpaper_toolbar_random_and_favorites_filter_render_without_overlap() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let tiles = [
            WallpaperTile {
                path: "/walls/nature",
                name: "nature",
                directory: true,
                favorite: true,
                ..WallpaperTile::default()
            },
            WallpaperTile {
                path: "/walls/kanagawa.png",
                name: "kanagawa",
                favorite: true,
                ..WallpaperTile::default()
            },
            WallpaperTile {
                path: "/walls/plain.png",
                name: "plain",
                favorite: false,
                ..WallpaperTile::default()
            },
        ];
        let (_, hits) = render_wallpaper_parity(
            &palette,
            &style,
            &WallpaperState {
                tiles: &tiles,
                can_navigate_up: true,
                favorites_only: true,
                palette_name: "Kanagawa Wave",
                ..WallpaperState::default()
            },
        );
        let toolbar_ids = [
            "navigate-up",
            "random",
            "favorites-filter",
            "favorite-current",
            "crop",
            "monitor",
            "sort",
            "color",
            "refresh",
            "close",
            "flatten",
            "palette",
        ];
        let mut rects = Vec::new();
        for id in toolbar_ids {
            let hit = hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing toolbar hit {id}"));
            assert!(
                hit.rect.x >= 0.0
                    && hit.rect.y >= 0.0
                    && hit.rect.x + hit.rect.width <= WALLPAPER_PANEL_WIDTH + 1.0
                    && hit.rect.y + hit.rect.height <= WALLPAPER_PANEL_HEIGHT + 1.0,
                "hit {id} out of bounds: {:?}",
                hit.rect
            );
            rects.push((id, hit.rect));
        }
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert!(
                    !rects_overlap(rects[i].1, rects[j].1),
                    "toolbar hits overlap: {} ({:?}) vs {} ({:?})",
                    rects[i].0,
                    rects[i].1,
                    rects[j].0,
                    rects[j].1
                );
            }
        }
        assert!(hits.iter().any(|h| h.id == "wallpaper:1"));
        assert!(!hits.iter().any(|h| h.id == "wallpaper:0"));
        assert!(!hits.iter().any(|h| h.id == "wallpaper:2"));
    }
}
