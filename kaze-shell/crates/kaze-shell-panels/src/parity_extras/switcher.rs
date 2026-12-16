use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SwitcherMode {
    #[default]
    Carousel,
    Compact,
    Grid,
    Icons,
}

#[derive(Clone, Debug, Default)]
pub struct SwitcherItem<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub thumbnail: Option<&'a Texture>,
    pub thumbnail_pending: bool,
    pub icon: Option<&'a Texture>,
    pub minimized: bool,
}

#[derive(Clone, Debug)]
pub struct SwitcherState<'a> {
    pub output_width: u32,
    pub output_height: u32,
    pub mode: SwitcherMode,
    pub items: &'a [SwitcherItem<'a>],
    pub selected: usize,
    pub selection_glide: Option<f32>,
    pub grid_first_row: usize,
    pub scroll_pointer: Option<Point>,
    pub show_count: bool,
    pub show_caption: bool,
    pub scope_label: Option<&'a str>,
    pub interaction: Interaction<'a>,
}

impl Default for SwitcherState<'_> {
    fn default() -> Self {
        Self {
            output_width: 1920,
            output_height: 1080,
            mode: SwitcherMode::Carousel,
            items: &[],
            selected: 0,
            selection_glide: None,
            grid_first_row: 0,
            scroll_pointer: None,
            show_count: true,
            show_caption: true,
            scope_label: None,
            interaction: Interaction::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Card {
    index: usize,
    bounds: Rect,
    depth: usize,
    side: isize,
    caption: bool,
}

struct Layout {
    width: f32,
    height: f32,
    count: Rect,
    strip: Rect,
    cards: Vec<Card>,
    px: f32,
}

struct Metrics {
    scale: f32,
    max_w: f32,
    max_h: f32,
    count_h: f32,
    count_w: f32,
    count_gap: f32,
    caption_h: f32,
    caption_gap: f32,
}

fn preview_height(width: f32, scale: f32) -> f32 {
    let pad = 2.0 * Style::SPACE_XS * scale;
    (width - pad).max(0.0) / Style::WINDOW_SWITCHER_PREVIEW_ASPECT + pad
}

fn layout_switcher(state: &SwitcherState<'_>, output: Rect, scale: f32, selected: usize) -> Layout {
    let margin = Style::CONTROL_HEIGHT_SM * scale;
    let metrics = Metrics {
        scale,
        max_w: (output.width - margin * 2.0).max(1.0),
        max_h: (output.height - margin * 2.0).max(1.0),
        count_h: if state.show_count {
            Style::CONTROL_HEIGHT_SM * scale
        } else {
            0.0
        },
        count_w: if state.show_count {
            Style::CONTROL_HEIGHT_LG * scale * 2.0
        } else {
            0.0
        },
        count_gap: if state.show_count {
            Style::SPACE_MD * scale
        } else {
            0.0
        },
        caption_h: if state.show_caption {
            Style::WINDOW_SWITCHER_CAPTION_HEIGHT * scale
        } else {
            0.0
        },
        caption_gap: if state.show_caption {
            Style::SPACE_MD * scale
        } else {
            0.0
        },
    };
    let n = state.items.len();
    match state.mode {
        SwitcherMode::Carousel | SwitcherMode::Compact => {
            strip_layout(state, &metrics, selected, n)
        }
        SwitcherMode::Grid => {
            grid_layout(state, &metrics, selected, n, (output.height * 0.7).max(1.0))
        }
        SwitcherMode::Icons => icons_layout(state, &metrics, selected, n),
    }
}

fn strip_layout(state: &SwitcherState<'_>, m: &Metrics, selected: usize, n: usize) -> Layout {
    let carousel = state.mode == SwitcherMode::Carousel;
    let mut visible = n.clamp(1, 5);
    let span = |visible: usize| {
        let pairs = visible / 2;
        (Style::WINDOW_SWITCHER_SELECTED_CARD_WIDTH
            + if pairs >= 1 {
                2.0 * (Style::WINDOW_SWITCHER_NEAR_CARD_WIDTH - Style::WINDOW_SWITCHER_CARD_OVERLAP)
            } else {
                0.0
            }
            + if pairs >= 2 {
                2.0 * (Style::WINDOW_SWITCHER_FAR_CARD_WIDTH - Style::WINDOW_SWITCHER_CARD_OVERLAP)
            } else {
                0.0
            })
            * m.scale
    };
    if carousel {
        while visible > 3
            && m.max_w / span(visible) < Style::WINDOW_SWITCHER_NARROW_LAYOUT_THRESHOLD
        {
            visible -= 1;
        }
    }
    let pad = if carousel {
        0.0
    } else {
        Style::SPACE_LG * m.scale
    };
    let gap = Style::SPACE_MD * m.scale;
    let gap_w = (visible - 1) as f32 * gap;
    let base = if carousel {
        Style::WINDOW_SWITCHER_SELECTED_CARD_WIDTH
    } else {
        Style::WINDOW_SWITCHER_COMPACT_CARD_WIDTH
    } * m.scale;
    let mut fit = if carousel {
        (m.max_w / span(visible)).min(1.0)
    } else {
        ((m.max_w - 2.0 * pad - gap_w).max(1.0) / (base * visible as f32)).min(1.0)
    };
    let available_h = (m.max_h - pad * 2.0 - m.count_h - m.count_gap).max(1.0);
    for _ in 0..if carousel { 2 } else { 1 } {
        let h = preview_height(base * fit, m.scale) + m.caption_gap + m.caption_h;
        fit *= (available_h / h).min(1.0);
    }
    let width = base * fit;
    let h = preview_height(width, m.scale);
    let strip_w = if carousel {
        span(visible) * fit
    } else {
        width * visible as f32 + gap_w
    };
    let strip_h = h + m.caption_gap + m.caption_h;
    let strip = rect(pad, pad + m.count_h + m.count_gap, strip_w, strip_h);
    let center_x = (strip_w - width) * 0.5;
    let near = Style::WINDOW_SWITCHER_NEAR_CARD_WIDTH * m.scale * fit;
    let far = Style::WINDOW_SWITCHER_FAR_CARD_WIDTH * m.scale * fit;
    let overlap = Style::WINDOW_SWITCHER_CARD_OVERLAP * m.scale * fit;
    let visible = visible.min(n);
    let cards = (0..visible)
        .map(|slot| {
            let center_slot = visible / 2;
            let side = slot as isize - center_slot as isize;
            let depth = side.unsigned_abs();
            let index = (selected + n - center_slot + slot) % n;
            let (x, w) = if carousel {
                match side {
                    -2 => (center_x - near - far + 2.0 * overlap, far),
                    -1 => (center_x - near + overlap, near),
                    0 => (center_x, width),
                    1 => (center_x + width - overlap, near),
                    _ => (center_x + width + near - 2.0 * overlap, far),
                }
            } else {
                (slot as f32 * (width + gap), width)
            };
            let caption = state.show_caption && (!carousel || depth == 0);
            let preview_h = preview_height(w, m.scale);
            let height = preview_h
                + if caption {
                    m.caption_h + m.caption_gap
                } else {
                    0.0
                };
            Card {
                index,
                bounds: rect(strip.x + x, strip.y + (h - preview_h) * 0.5, w, height),
                depth,
                side,
                caption,
            }
        })
        .collect();
    pack_layout(strip, pad, m.count_w, m.count_h, cards, m.scale, 0.0)
}

fn grid_layout(
    state: &SwitcherState<'_>,
    m: &Metrics,
    selected: usize,
    n: usize,
    max_h: f32,
) -> Layout {
    let cols = n.clamp(1, 5);
    let base = Style::WINDOW_SWITCHER_COMPACT_CARD_WIDTH * m.scale;
    let h = preview_height(base, m.scale) + m.caption_h;
    let pad = Style::SPACE_LG * m.scale;
    let gap = Style::SPACE_MD * m.scale;
    let desired_w = base * cols as f32 + gap * (cols - 1) as f32 + 2.0 * pad;
    let fit = (m.max_w / desired_w)
        .min(max_h / (h + 2.0 * pad + m.count_h + m.count_gap))
        .min(1.0);
    let (w, h, pad, gap) = (base * fit, h * fit, pad * fit, gap * fit);
    let max_rows = n.max(1).div_ceil(cols);
    let count_block = (m.count_h + m.count_gap) * fit;
    let rows = (((max_h - 2.0 * pad - count_block + gap) / (h + gap))
        .floor()
        .max(1.0) as usize)
        .min(max_rows);
    let first = state.grid_first_row.min(max_rows - rows);
    let selected_row = selected / cols;
    let first = first
        .min(selected_row)
        .max((selected_row + 1).saturating_sub(rows));
    let strip = rect(
        pad,
        pad + count_block,
        (w + gap) * cols as f32 - gap,
        (h + gap) * rows as f32 - gap,
    );
    let cards = (first * cols..((first + rows) * cols).min(n))
        .map(|index| {
            let row = index / cols;
            let row_count = cols.min(n - row * cols);
            let x = ((cols - row_count) as f32 * 0.5 + (index % cols) as f32) * (w + gap);
            let y = (row - first) as f32 * (h + gap);
            Card {
                index,
                bounds: rect(strip.x + x, strip.y + y, w, h),
                depth: usize::from(index != selected),
                side: 0,
                caption: state.show_caption,
            }
        })
        .collect();
    pack_layout(
        strip,
        pad,
        (m.count_w * fit).min(strip.width),
        m.count_h * fit,
        cards,
        m.scale * fit,
        0.0,
    )
}

fn icons_layout(state: &SwitcherState<'_>, m: &Metrics, selected: usize, n: usize) -> Layout {
    let pad = Style::SPACE_MD * m.scale;
    let gap = Style::SPACE_SM * m.scale;
    let base = Style::WINDOW_SWITCHER_ICON_CARD_SIZE * m.scale;
    let count_gap = if state.show_count { gap } else { 0.0 };
    let caption_space = if state.show_caption {
        Style::CONTROL_HEIGHT_SM * m.scale + gap
    } else {
        0.0
    };
    let cols = n.max(1).min(
        ((m.max_w - 2.0 * pad + gap) / (base + gap))
            .floor()
            .max(1.0) as usize,
    );
    let rows = n.max(1).div_ceil(cols);
    let desired_w = if n == 0 {
        4.0 * Style::CONTROL_HEIGHT_LG * m.scale
    } else {
        cols as f32 * (base + gap) - gap
    };
    let desired_h = rows as f32 * (base + gap) - gap;
    let fit = ((m.max_w - pad * 2.0).max(1.0) / desired_w)
        .min((m.max_h - pad * 2.0 - m.count_h - count_gap - caption_space).max(1.0) / desired_h)
        .min(1.0);
    let strip = rect(
        pad,
        pad + m.count_h + count_gap,
        desired_w * fit,
        desired_h * fit,
    );
    let size = base * fit;
    let stride = (base + gap) * fit;
    let cards = (0..n)
        .map(|index| Card {
            index,
            bounds: rect(
                strip.x + (index % cols) as f32 * stride,
                strip.y + (index / cols) as f32 * stride,
                size,
                size,
            ),
            depth: usize::from(index != selected),
            side: 0,
            caption: false,
        })
        .collect();
    pack_layout(
        strip,
        pad,
        m.count_w.min(strip.width),
        m.count_h,
        cards,
        m.scale,
        caption_space,
    )
}

fn pack_layout(
    strip: Rect,
    pad: f32,
    count_w: f32,
    count_h: f32,
    cards: Vec<Card>,
    scale: f32,
    footer: f32,
) -> Layout {
    let width = strip.width + 2.0 * pad;
    Layout {
        width,
        height: bottom(strip) + pad + footer,
        count: rect((width - count_w) * 0.5, pad, count_w, count_h),
        strip,
        cards,
        px: scale,
    }
}

fn translate(mut bounds: Rect, host: Rect) -> Rect {
    bounds.x += host.x;
    bounds.y += host.y;
    bounds
}

pub fn render_switcher_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &SwitcherState<'_>,
) -> ParitySurface {
    use ColorRole::*;
    let output = Size {
        width: state.output_width.max(1) as f32,
        height: state.output_height.max(1) as f32,
    };
    let bounds = rect(0.0, 0.0, output.width, output.height);
    let selected = state.selected % state.items.len().max(1);
    let mut layout = layout_switcher(state, bounds, positive(style.ui_scale), selected);
    let local_style = ExtraStyle {
        ui_scale: layout.px,
        ..style.clone()
    };
    let draw = Draw {
        style: &local_style,
        input: state.interaction,
    };
    let host = center(bounds, layout.width, layout.height);
    let boxed = state.mode != SwitcherMode::Carousel;
    let expressive = draw.expressive();
    let outline = |canvas: &ControlCanvas<'_>| {
        (
            canvas
                .color(OutlineVariant)
                .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
            Style::BORDER_WIDTH,
        )
    };
    render_surface(palette, &local_style, output, |canvas| {
        canvas.rect(
            bounds,
            0.0,
            canvas
                .color(Shadow)
                .multiply_alpha(Style::WINDOW_SWITCHER_DIM_OPACITY),
        );
        canvas.hit("cancel", bounds, ControlState::default());
        canvas.clipped(bounds, 0.0, |canvas| {
            if boxed {
                color_frame(
                    canvas,
                    host,
                    if expressive {
                        Style::RADIUS_XL + Style::SPACE_XS
                    } else {
                        Style::RADIUS_XL
                    },
                    Surface,
                    style.panel_opacity,
                    style.runtime.popup_borders.then(|| outline(canvas)),
                );
                canvas.hit("switcher", host, ControlState::default());
            }
            if state.items.is_empty() {
                if let Some(scope) = state.scope_label {
                    let pill_h = draw.px(Style::CONTROL_HEIGHT_SM);
                    let pill_w = (draw
                        .label(canvas, scope, Style::FONT_SIZE_CAPTION, 600, OnSurface)
                        .measure(canvas, None)
                        .width
                        + draw.px(24.0))
                    .clamp(
                        draw.px(64.0),
                        (host.width - draw.px(16.0)).max(draw.px(64.0)),
                    );
                    let pill_y = (host.y + host.height * 0.5 - pill_h - draw.px(6.0))
                        .max(host.y + draw.px(8.0));
                    let scope_rect =
                        rect(host.x + (host.width - pill_w) * 0.5, pill_y, pill_w, pill_h);
                    draw.button(
                        canvas,
                        Button {
                            font_size: Some(draw.px(Style::FONT_SIZE_CAPTION)),
                            ..Button::new("scope", scope, ButtonVariant::Tonal)
                        },
                        scope_rect,
                    );
                    let msg_y = bottom(scope_rect) + draw.px(Style::SPACE_SM);
                    let msg_h = (bottom(host) - msg_y).max(draw.px(24.0));
                    centered(draw.label(
                        canvas,
                        "No windows",
                        Style::FONT_SIZE_BODY,
                        400,
                        OnSurface,
                    ))
                    .draw(canvas, rect(host.x, msg_y, host.width, msg_h));
                } else {
                    centered(draw.label(
                        canvas,
                        "No windows",
                        Style::FONT_SIZE_BODY,
                        400,
                        OnSurface,
                    ))
                    .draw(canvas, host);
                }
                return;
            }
            if state.show_count {
                let badge = translate(layout.count, host);
                let label = format!("{} / {}", selected + 1, state.items.len());
                if let Some(scope) = state.scope_label {
                    let pair_gap = draw.px(Style::SPACE_XS);
                    let count_w = (draw
                        .label(
                            canvas,
                            &label,
                            Style::FONT_SIZE_CAPTION,
                            500,
                            OnSurfaceVariant,
                        )
                        .measure(canvas, None)
                        .width
                        + draw.px(20.0))
                    .max(draw.px(52.0));
                    let scope_button = Button {
                        font_size: Some(draw.px(Style::FONT_SIZE_CAPTION)),
                        ..Button::new("scope", scope, ButtonVariant::Tonal)
                    };
                    let scope_w = scope_button.measure(canvas).width.max(draw.px(56.0));
                    let max_pair = (host.width - draw.px(Style::SPACE_SM) * 2.0).max(1.0);
                    let total_w = (count_w + pair_gap + scope_w).min(max_pair);
                    let scale_fit = if count_w + pair_gap + scope_w > max_pair {
                        (max_pair - pair_gap).max(1.0) / (count_w + scope_w).max(1.0)
                    } else {
                        1.0
                    };
                    let cw = (count_w * scale_fit).max(1.0);
                    let sw = (scope_w * scale_fit).max(1.0);
                    let start_x = host.x + (host.width - total_w) * 0.5;
                    let count_rect = rect(start_x, badge.y, cw, badge.height);
                    let scope_rect = rect(start_x + cw + pair_gap, badge.y, sw, badge.height);
                    if expressive {
                        canvas.rect(
                            count_rect,
                            count_rect.height * 0.5,
                            canvas
                                .color(SurfaceContainerHigh)
                                .multiply_alpha(style.card_opacity),
                        );
                    } else {
                        color_frame(
                            canvas,
                            count_rect,
                            Style::RADIUS_MD,
                            Surface,
                            style.card_opacity,
                            style.runtime.card_borders.then(|| outline(canvas)),
                        );
                    }
                    centered(draw.label(
                        canvas,
                        &label,
                        Style::FONT_SIZE_CAPTION,
                        500,
                        OnSurfaceVariant,
                    ))
                    .draw(canvas, count_rect);
                    draw.button(canvas, scope_button, scope_rect);
                } else {
                    if expressive {
                        canvas.rect(
                            badge,
                            badge.height * 0.5,
                            canvas
                                .color(SurfaceContainerHigh)
                                .multiply_alpha(style.card_opacity),
                        );
                    } else {
                        color_frame(
                            canvas,
                            badge,
                            Style::RADIUS_MD,
                            Surface,
                            style.card_opacity,
                            style.runtime.card_borders.then(|| outline(canvas)),
                        );
                    }
                    centered(draw.label(
                        canvas,
                        &label,
                        Style::FONT_SIZE_CAPTION,
                        500,
                        OnSurfaceVariant,
                    ))
                    .draw(canvas, badge);
                }
            }
            layout
                .cards
                .sort_by_key(|card| std::cmp::Reverse(card.depth));
            let strip_glide_dx = state
                .selection_glide
                .filter(|_| state.items.len() > 1 && state.mode != SwitcherMode::Grid)
                .map_or(0.0, |glide| {
                    let n = state.items.len() as f32;
                    let mut diff = selected as f32 - glide;
                    if diff > n * 0.5 {
                        diff -= n;
                    } else if diff < -n * 0.5 {
                        diff += n;
                    }
                    diff.clamp(-1.5, 1.5) * 22.0 * layout.px
                });
            let clip_strip = state.mode == SwitcherMode::Grid || strip_glide_dx.abs() > 0.05;
            let mut card_draw = draw;
            let hovered;
            if let Some(position) = state.scroll_pointer {
                let mut point = Point {
                    x: position.x - host.x,
                    y: position.y - host.y,
                };
                let in_strip = !clip_strip || layout.strip.contains(point);
                if strip_glide_dx.abs() > 0.01 {
                    point.x -= strip_glide_dx;
                }
                hovered = layout.cards.iter().rev().find_map(|card| {
                    let areas = card_areas(draw, state.mode, *card);
                    if !in_strip || !(areas.frame.contains(point) || areas.caption.contains(point))
                    {
                        return None;
                    }
                    let target = if areas.close.contains(point) && state.mode != SwitcherMode::Icons
                    {
                        "close"
                    } else {
                        "window"
                    };
                    Some(format!("{target}:{}", card.index))
                });
                card_draw.input.hovered = hovered.as_deref();
            }
            let paint = |canvas: &mut ControlCanvas<'_>| {
                canvas.translated(strip_glide_dx, 0.0, |canvas| {
                    for card in layout.cards {
                        paint_switcher_card(
                            canvas,
                            card_draw,
                            state.mode,
                            Card {
                                bounds: translate(card.bounds, host),
                                ..card
                            },
                            &state.items[card.index],
                        );
                    }
                });
            };
            if clip_strip {
                canvas.clipped(translate(layout.strip, host), 0.0, paint);
            } else {
                paint(canvas);
            }
            if state.mode == SwitcherMode::Icons && state.show_caption {
                let cap = rect(
                    host.x,
                    host.y + bottom(layout.strip) + draw.px(Style::SPACE_SM),
                    host.width,
                    draw.px(Style::CONTROL_HEIGHT_SM),
                );
                centered(draw.label(
                    canvas,
                    state.items[selected].title,
                    Style::FONT_SIZE_CAPTION,
                    700,
                    OnSurface,
                ))
                .draw(canvas, inset(cap, draw.px(Style::SPACE_MD), 0.0));
            }
        });
    })
}

struct CardAreas {
    frame: Rect,
    preview: Rect,
    caption: Rect,
    close: Rect,
}

fn card_areas(draw: Draw<'_>, mode: SwitcherMode, card: Card) -> CardAreas {
    let px = |n| draw.px(n);
    let integrated = mode == SwitcherMode::Grid;
    let gap = if card.caption && !integrated {
        px(Style::SPACE_MD)
    } else {
        0.0
    };
    let caption_h = if card.caption {
        px(Style::WINDOW_SWITCHER_CAPTION_HEIGHT).min(card.bounds.height)
    } else {
        0.0
    };
    let preview_h = (card.bounds.height - gap - caption_h).max(0.0);
    let frame = rect(
        card.bounds.x,
        card.bounds.y,
        card.bounds.width,
        if integrated {
            card.bounds.height
        } else {
            preview_h
        },
    );
    let inset_c = px(Style::SPACE_XS);
    let preview = inset(
        rect(frame.x, frame.y, frame.width, preview_h),
        inset_c,
        inset_c,
    );
    let size = px(28.0).min(preview.width.min(preview.height));
    let box_ = rect(
        if card.side < 0 {
            preview.x + inset_c
        } else {
            right(preview) - size - inset_c
        },
        preview.y + inset_c,
        size,
        size,
    );
    CardAreas {
        frame,
        preview,
        caption: rect(frame.x, frame.y + preview_h + gap, frame.width, caption_h),
        close: box_,
    }
}

fn paint_switcher_card(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    mode: SwitcherMode,
    card: Card,
    item: &SwitcherItem<'_>,
) {
    use ColorRole::*;
    let px = |n| draw.px(n);
    let id = format!("window:{}", card.index);
    let control = draw.input.control(&id);
    let selected = card.depth == 0;
    let icons = mode == SwitcherMode::Icons;
    let integrated = mode == SwitcherMode::Grid;
    let CardAreas {
        frame,
        preview,
        caption: badge,
        close: box_,
    } = card_areas(draw, mode, card);
    let expressive = draw.expressive();
    let card_radius_token = if expressive {
        Style::RADIUS_XL + Style::SPACE_XS
    } else {
        Style::RADIUS_XL
    };
    let radius = canvas.theme.radius(card_radius_token);
    if selected && draw.style.runtime.popup_shadows {
        shadow(canvas, draw.style, frame, radius, draw.style.card_opacity);
    }
    let frame_border = if selected {
        Some((
            canvas.color(Primary),
            if expressive {
                Style::FOCUS_RING_WIDTH
            } else {
                Style::EMPHASIZED_BORDER_WIDTH
            },
        ))
    } else if control.hovered {
        Some((
            canvas.color(Hover),
            if expressive {
                Style::FOCUS_RING_WIDTH
            } else {
                Style::EMPHASIZED_BORDER_WIDTH
            },
        ))
    } else if canvas.theme.card_borders {
        Some((
            canvas
                .color(OutlineVariant)
                .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
            Style::BORDER_WIDTH,
        ))
    } else {
        None
    };
    let card_fill = if expressive {
        if selected || control.hovered {
            SurfaceContainerHigh
        } else {
            SurfaceContainer
        }
    } else {
        Surface
    };
    color_frame(
        canvas,
        frame,
        card_radius_token,
        card_fill,
        draw.style.card_opacity,
        frame_border,
    );
    let pad = px(Style::SPACE_XS);
    let preview_r = (radius - pad).max(0.0);
    let thumb = if icons { None } else { item.thumbnail };
    canvas.rect(preview, preview_r, canvas.color(SurfaceContainer));
    if let Some(texture) = thumb {
        canvas.image(
            preview,
            texture,
            ImageStyle {
                fit_mode: ImageFitMode::Cover,
                radius: preview_r,
                ..ImageStyle::default()
            },
        );
    }
    let overlay = !icons && (thumb.is_some() || item.thumbnail_pending);
    let icon_scale = if icons {
        Style::WINDOW_SWITCHER_ICON_SCALE
    } else if overlay {
        Style::WINDOW_SWITCHER_PREVIEW_ICON_SCALE
    } else {
        Style::WINDOW_SWITCHER_FALLBACK_ICON_SCALE
    };
    let side = preview.width.min(preview.height) * icon_scale;
    let icon_box = if overlay {
        let gap = px(Style::SPACE_SM);
        rect(
            if card.side > 0 {
                right(preview) - gap - side
            } else {
                preview.x + gap
            },
            bottom(preview) - gap - side,
            side,
            side,
        )
    } else {
        center(preview, side, side)
    };
    if let Some(texture) = item.icon {
        canvas.image(
            icon_box,
            texture,
            ImageStyle {
                fit_mode: ImageFitMode::Contain,
                ..ImageStyle::default()
            },
        );
    } else {
        canvas.glyph(icon_box, "app-window", side, canvas.color(OnSurfaceVariant));
    }
    let close_id = format!("close:{}", card.index);
    let close_visible =
        (control.hovered || draw.input.hovered == Some(close_id.as_str())) && !icons;
    let close_size = box_.width;
    let inset_c = px(Style::SPACE_XS);
    let mut badge_x = preview.x + inset_c;
    if close_visible && card.side < 0 {
        badge_x += close_size + inset_c;
    }
    if item.minimized {
        let badge_w = px(40.0);
        let badge_h = px(22.0);
        let badge_rect = rect(badge_x, preview.y + inset_c, badge_w, badge_h);
        badge_x += badge_w + inset_c;
        if expressive {
            canvas.rect(
                badge_rect,
                badge_rect.height * 0.5,
                canvas.color(SecondaryContainer).multiply_alpha(0.95),
            );
        } else {
            color_frame(
                canvas,
                badge_rect,
                Style::RADIUS_LG,
                Surface,
                0.9,
                canvas.theme.card_borders.then(|| {
                    (
                        canvas.color(OutlineVariant).multiply_alpha(0.6),
                        Style::BORDER_WIDTH,
                    )
                }),
            );
        }
        centered(draw.label(
            canvas,
            "MIN",
            Style::FONT_SIZE_CAPTION - 2.0,
            700,
            if expressive {
                OnSecondaryContainer
            } else {
                Secondary
            },
        ))
        .draw(canvas, badge_rect);
        let mark_w = px(Style::SPACE_MD);
        let mark_h = px(Style::BORDER_WIDTH * 3.0);
        let mark = rect(
            preview.x + (preview.width - mark_w) * 0.5,
            bottom(preview) - px(Style::SPACE_SM) - mark_h,
            mark_w,
            mark_h,
        );
        canvas.rect(mark, mark_h * 0.5, canvas.color(Secondary));
    }
    if card.index < 9 && !icons {
        let num_s = px(20.0);
        if badge_x + num_s <= right(preview) - inset_c && preview.height >= num_s + inset_c {
            let num_rect = rect(badge_x, preview.y + inset_c, num_s, num_s);
            if expressive {
                canvas.rect(
                    num_rect,
                    num_s * 0.5,
                    canvas
                        .color(if selected {
                            PrimaryContainer
                        } else {
                            SurfaceContainerHigh
                        })
                        .multiply_alpha(0.94),
                );
            } else {
                color_frame(
                    canvas,
                    num_rect,
                    Style::RADIUS_MD,
                    Surface,
                    0.88,
                    canvas.theme.card_borders.then(|| {
                        (
                            canvas.color(OutlineVariant).multiply_alpha(0.6),
                            Style::BORDER_WIDTH,
                        )
                    }),
                );
            }
            let num_text = format!("{}", card.index + 1);
            centered(draw.label(
                canvas,
                &num_text,
                Style::FONT_SIZE_MINI,
                700,
                if selected {
                    if expressive {
                        OnPrimaryContainer
                    } else {
                        Primary
                    }
                } else {
                    OnSurfaceVariant
                },
            ))
            .draw(canvas, num_rect);
        }
    }
    if card.depth > 0 {
        canvas.rect(
            preview,
            preview_r,
            canvas.color(Shadow).multiply_alpha(
                Style::DISABLED_OUTLINE_ALPHA * if card.depth == 1 { 0.25 } else { 0.5 },
            ),
        );
    }
    canvas.hit(&id, frame, control);
    if close_visible {
        let size = close_size;
        if expressive {
            let close_ctrl = draw.input.control(&close_id);
            let (bg, fg) = if close_ctrl.hovered || close_ctrl.pressed {
                (canvas.color(Error), canvas.color(OnError))
            } else {
                (
                    canvas.color(SurfaceContainerHighest).multiply_alpha(0.95),
                    canvas.color(OnSurface),
                )
            };
            canvas.rect(box_, size * 0.5, bg);
            canvas.glyph(box_, "close", px(Style::FONT_SIZE_CAPTION), fg);
            canvas.hit(&close_id, box_, close_ctrl);
        } else {
            draw.icon(
                canvas,
                &close_id,
                "close",
                box_,
                ButtonVariant::Tonal,
                Style::FONT_SIZE_CAPTION,
            );
        }
    }
    if badge.height > 0.0 {
        if !integrated {
            if expressive {
                canvas.rect(
                    badge,
                    badge.height * 0.5,
                    canvas
                        .color(SurfaceContainer)
                        .multiply_alpha(draw.style.card_opacity),
                );
            } else {
                color_frame(
                    canvas,
                    badge,
                    Style::RADIUS_XL,
                    Surface,
                    draw.style.card_opacity,
                    canvas.theme.card_borders.then(|| {
                        (
                            canvas
                                .color(OutlineVariant)
                                .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
                            Style::BORDER_WIDTH,
                        )
                    }),
                );
            }
            canvas.hit(&id, badge, control);
        }
        let text = inset(badge, px(Style::SPACE_LG), 0.0);
        let title =
            centered(draw.label(canvas, item.title, Style::FONT_SIZE_CAPTION, 700, OnSurface));
        if item.subtitle.is_empty() {
            title.draw(canvas, text);
        } else {
            let line_gap = px(Style::WINDOW_SWITCHER_CAPTION_LINE_GAP);
            let title_h = title.measure(canvas, Some(text.width)).height;
            let subtitle = centered(draw.label(
                canvas,
                item.subtitle,
                Style::FONT_SIZE_MINI,
                400,
                OnSurfaceVariant,
            ));
            let subtitle_h = subtitle.measure(canvas, Some(text.width)).height;
            let stack = center(text, text.width, title_h + line_gap + subtitle_h);
            title.draw(canvas, rect(stack.x, stack.y, stack.width, title_h));
            subtitle.draw(
                canvas,
                rect(
                    stack.x,
                    stack.y + title_h + line_gap,
                    stack.width,
                    subtitle_h,
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switcher_left_close_does_not_cover_minimized_or_index_badges() {
        let mut items = vec![SwitcherItem::default(); 5];
        items[1].minimized = true;
        for mode in [SwitcherMode::Compact, SwitcherMode::Carousel] {
            let (scene, hits) = render_switcher_parity(
                &Palette::dark_default(),
                &ExtraStyle {
                    ui_scale: 1.5,
                    ..Default::default()
                },
                &SwitcherState {
                    mode,
                    items: &items,
                    selected: 2,
                    interaction: Interaction {
                        hovered: Some("window:1"),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            let close = hits
                .iter()
                .find(|hit| hit.id == "close:1")
                .expect("close button")
                .rect;
            let text_rect = |label: &str| {
                scene
                    .paint_scene
                    .as_ref()
                    .expect("scene")
                    .ops
                    .iter()
                    .find_map(|op| match op {
                        kaze_render::PaintOp::Text { rect, payload, .. }
                            if payload.text == label =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .expect("badge")
            };
            let minimized = text_rect("MIN");
            let index = text_rect("2");
            assert!(close.x + close.width <= minimized.x);
            assert!(minimized.x + minimized.width <= index.x);
        }
    }

    #[test]
    fn switcher_renders_scope_pill_and_index_badges_in_empty_and_non_empty_states() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let items = [
            SwitcherItem {
                title: "Terminal",
                subtitle: "foot",
                ..SwitcherItem::default()
            },
            SwitcherItem {
                title: "Browser",
                subtitle: "firefox",
                minimized: true,
                ..SwitcherItem::default()
            },
        ];
        let (scene, hits) = render_switcher_parity(
            &palette,
            &style,
            &SwitcherState {
                mode: SwitcherMode::Grid,
                items: &items,
                selected: 0,
                scope_label: Some("Workspace"),
                ..SwitcherState::default()
            },
        );
        let scope_hit = hits
            .iter()
            .find(|h| h.id == "scope")
            .expect("scope pill hit");
        assert!(
            scope_hit.rect.x >= 0.0
                && scope_hit.rect.x + scope_hit.rect.width <= scene.width as f32
        );
        let pill = scope_hit.rect;
        assert!(scene.paint_scene.as_ref().expect("switcher").ops.iter().any(|op|
            matches!(op, kaze_render::PaintOp::Text { rect, payload, .. }
                if payload.text == "Workspace" && rect.x >= pill.x && rect.x + rect.width <= pill.x + pill.width)
        ));
        assert!(hits.iter().any(|h| h.id == "window:0"));
        assert!(hits.iter().any(|h| h.id == "window:1"));

        let (_, empty_hits) = render_switcher_parity(
            &palette,
            &style,
            &SwitcherState {
                mode: SwitcherMode::Grid,
                items: &[],
                scope_label: Some("Workspace"),
                ..SwitcherState::default()
            },
        );
        assert!(empty_hits.iter().any(|h| h.id == "scope"));
    }
}
