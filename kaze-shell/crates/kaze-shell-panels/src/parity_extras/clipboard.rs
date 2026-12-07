use super::*;
use kaze_render::core::styles::{ImageFitMode, ImageStyle};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextBaselineMode, TextWrap};

#[derive(Clone, Debug, Default)]
pub struct ClipboardEntry<'a> {
    pub title: &'a str,
    pub mime: &'a str,
    pub text: &'a str,
    pub metadata: &'a str,
    pub pinned: bool,
    pub image: Option<&'a Texture>,
}

impl ClipboardEntry<'_> {
    fn image_mime(&self) -> bool {
        self.mime.starts_with("image/")
    }

    fn name(&self) -> &str {
        if !self.title.is_empty() {
            self.title
        } else if self.image_mime() {
            self.mime
        } else {
            self.text.lines().next().unwrap_or(self.mime)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClipboardState<'a> {
    pub entries: &'a [ClipboardEntry<'a>],
    pub query: &'a str,
    pub input: Option<&'a TextInput>,
    pub cursor: Option<usize>,
    pub now_ms: u64,
    pub selected: Option<usize>,
    pub list_offset: f32,
    pub preview_offset: f32,
    pub row_backgrounds: bool,
    pub confirming_delete: Option<usize>,
    pub confirming_clear: bool,
    pub paused: bool,
    pub selected_color_rgba: Option<[u8; 4]>,
    pub selected_url: bool,
    pub selected_path: bool,
    pub selected_multiline: bool,
    pub interaction: Interaction<'a>,
}

pub fn render_clipboard_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &ClipboardState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    render_popup(
        palette,
        style,
        px(720.0),
        px(560.0),
        panel_frame(style),
        |canvas, bounds| {
            let inner = inset(bounds, px(Style::PANEL_PADDING), px(Style::PANEL_PADDING));
            let gap = px(Style::SPACE_SM);
            let left_w = ((inner.width - gap) * 0.4).round();
            let sidebar = inset(rect(inner.x, inner.y, left_w, inner.height), gap, gap);
            let preview = inset(
                rect(
                    inner.x + left_w + gap,
                    inner.y,
                    inner.width - left_w - gap,
                    inner.height,
                ),
                gap,
                gap,
            );
            let toolbar = px(Style::CONTROL_HEIGHT_SM);
            draw.label(
                canvas,
                "Clipboard",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(canvas, rect(sidebar.x, sidebar.y, sidebar.width, toolbar));
            let pause_x = if !state.entries.is_empty() {
                draw.icon(
                    canvas,
                    "clear",
                    "trash",
                    rect(right(sidebar) - toolbar, sidebar.y, toolbar, toolbar),
                    ButtonVariant::Danger,
                    Style::FONT_SIZE_BODY,
                );
                right(sidebar) - 2.0 * toolbar - gap
            } else {
                right(sidebar) - toolbar
            };
            draw.icon(
                canvas,
                "pause-toggle",
                if state.paused {
                    "player-play"
                } else {
                    "player-pause"
                },
                rect(pause_x, sidebar.y, toolbar, toolbar),
                if state.paused {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Tonal
                },
                Style::FONT_SIZE_BODY,
            );
            let search = rect(
                sidebar.x,
                sidebar.y + toolbar + gap,
                sidebar.width,
                px(Style::CONTROL_HEIGHT),
            );
            draw.search_with_state(
                canvas,
                search,
                state.input,
                state.query,
                state.cursor,
                "Filter clipboard\u{2026}",
                true,
                true,
                state.now_ms,
            );
            let mut list_top = bottom(search) + gap;
            if state.paused {
                let banner_h = px(Style::CONTROL_HEIGHT_SM);
                let banner = rect(sidebar.x, list_top, sidebar.width, banner_h);
                color_frame(
                    canvas,
                    banner,
                    Style::RADIUS_MD,
                    ColorRole::SurfaceContainerHigh,
                    style.card_opacity,
                    Some((canvas.color(ColorRole::Primary), px(Style::BORDER_WIDTH))),
                );
                draw.label(
                    canvas,
                    "History paused",
                    Style::FONT_SIZE_CAPTION,
                    700,
                    ColorRole::Primary,
                )
                .draw(canvas, inset(banner, px(Style::SPACE_SM), 0.0));
                list_top = bottom(banner) + gap;
            }
            if state.confirming_clear {
                let conf_h = px(Style::CONTROL_HEIGHT_SM * 2.0 + Style::SPACE_SM);
                let conf = rect(sidebar.x, list_top, sidebar.width, conf_h);
                color_frame(
                    canvas,
                    conf,
                    Style::RADIUS_MD,
                    ColorRole::SurfaceContainerHigh,
                    style.card_opacity,
                    Some((canvas.color(ColorRole::Error), px(Style::BORDER_WIDTH))),
                );
                let ci = inset(conf, px(Style::SPACE_XS), px(Style::SPACE_XS));
                let row_h = px(Style::CONTROL_HEIGHT_SM - 2.0);
                draw.label(
                    canvas,
                    "Clear clipboard history?",
                    Style::FONT_SIZE_CAPTION,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(canvas, rect(ci.x, ci.y, ci.width, row_h));
                let bw = ((ci.width - 2.0 * px(Style::SPACE_XS)) / 3.0).max(1.0);
                let by = bottom(ci) - row_h;
                for (i, (id, label, variant)) in [
                    ("clear-cancel", "Cancel", ButtonVariant::Tonal),
                    ("clear-keep-pinned", "Keep Pinned", ButtonVariant::Tonal),
                    ("clear-confirm", "Clear All", ButtonVariant::Danger),
                ]
                .into_iter()
                .enumerate()
                {
                    draw.button(
                        canvas,
                        Button {
                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                            ..Button::new(id, label, variant)
                        },
                        rect(ci.x + i as f32 * (bw + px(Style::SPACE_XS)), by, bw, row_h),
                    );
                }
                list_top = bottom(conf) + gap;
            } else if let Some(del_idx) = state.confirming_delete {
                let conf_h = px(Style::CONTROL_HEIGHT_SM * 2.0 + Style::SPACE_SM);
                let conf = rect(sidebar.x, list_top, sidebar.width, conf_h);
                color_frame(
                    canvas,
                    conf,
                    Style::RADIUS_MD,
                    ColorRole::SurfaceContainerHigh,
                    style.card_opacity,
                    Some((canvas.color(ColorRole::Error), px(Style::BORDER_WIDTH))),
                );
                let ci = inset(conf, px(Style::SPACE_XS), px(Style::SPACE_XS));
                let row_h = px(Style::CONTROL_HEIGHT_SM - 2.0);
                draw.label(
                    canvas,
                    "Delete this entry?",
                    Style::FONT_SIZE_CAPTION,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(canvas, rect(ci.x, ci.y, ci.width, row_h));
                let bw = ((ci.width - px(Style::SPACE_XS)) * 0.5).max(1.0);
                let by = bottom(ci) - row_h;
                draw.button(
                    canvas,
                    Button {
                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                        ..Button::new("delete-cancel", "Cancel", ButtonVariant::Tonal)
                    },
                    rect(ci.x, by, bw, row_h),
                );
                draw.button(
                    canvas,
                    Button {
                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                        ..Button::new(
                            &format!("delete-confirm:{del_idx}"),
                            "Delete",
                            ButtonVariant::Danger,
                        )
                    },
                    rect(ci.x + bw + px(Style::SPACE_XS), by, bw, row_h),
                );
                list_top = bottom(conf) + gap;
            }
            let list = rect(
                sidebar.x,
                list_top,
                sidebar.width,
                (bottom(sidebar) - list_top).max(0.0),
            );
            let filter = state.query.to_lowercase();
            let filtered: Vec<usize> = state
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| {
                    (filter.is_empty()
                        || entry.name().to_lowercase().contains(&filter)
                        || entry.text.to_lowercase().contains(&filter))
                    .then_some(i)
                })
                .collect();
            let selected = state
                .selected
                .filter(|i| filtered.contains(i))
                .or_else(|| filtered.first().copied());
            if filtered.is_empty() {
                let message = if state.entries.is_empty() {
                    "Clipboard history is empty"
                } else {
                    "No matching entries"
                };
                let label = draw.label(
                    canvas,
                    message,
                    Style::FONT_SIZE_CAPTION,
                    400,
                    ColorRole::OnSurfaceVariant,
                );
                let h = label.measure(canvas, Some(list.width)).height;
                label.draw(canvas, rect(list.x, list.y, list.width, h));
            } else {
                let h = px(46.0);
                let row_gap = px(Style::SPACE_XS);
                let stride = h + row_gap;
                draw.scroll(
                    canvas,
                    "history-scrollbar",
                    list,
                    stride * filtered.len() as f32 - row_gap,
                    state.list_offset,
                    |canvas, offset| {
                        canvas.hit("history", list, ControlState::default());
                        let first = (offset / stride).floor() as usize;
                        let count = (list.height / stride).ceil() as usize + 1;
                        for (pos, &i) in filtered.iter().enumerate().skip(first).take(count) {
                            let row =
                                rect(list.x, list.y + pos as f32 * stride - offset, list.width, h);
                            history_row(
                                canvas,
                                draw,
                                row,
                                i,
                                &state.entries[i],
                                selected == Some(i),
                                state.row_backgrounds,
                            );
                        }
                    },
                );
            }
            let entry = selected.and_then(|index| state.entries.get(index));
            let mut action_x = right(preview) - toolbar;
            if style.runtime.close_buttons {
                draw.icon(
                    canvas,
                    "close",
                    "x",
                    rect(action_x, preview.y, toolbar, toolbar),
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
            } else {
                action_x += toolbar + gap;
            }
            if let (Some(i), Some(entry)) = (selected, entry) {
                for (action, glyph, variant) in [
                    ("delete", "trash", ButtonVariant::Danger),
                    (
                        "pin",
                        if entry.pinned { "unpin" } else { "pin" },
                        if entry.pinned {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Tonal
                        },
                    ),
                    ("copy", "copy", ButtonVariant::Tonal),
                ] {
                    action_x -= toolbar + gap;
                    draw.icon(
                        canvas,
                        &format!("{action}:{i}"),
                        glyph,
                        rect(action_x, preview.y, toolbar, toolbar),
                        variant,
                        Style::FONT_SIZE_BODY,
                    );
                }
            }
            draw.label(
                canvas,
                "Clipboard Entry",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(
                canvas,
                rect(preview.x, preview.y, action_x - preview.x - gap, toolbar),
            );
            let mut y = preview.y + toolbar + 2.0 * gap;
            if let Some(entry) = entry.filter(|entry| !entry.metadata.is_empty()) {
                let label = draw.label(
                    canvas,
                    entry.metadata,
                    Style::FONT_SIZE_CAPTION,
                    400,
                    ColorRole::OnSurfaceVariant,
                );
                let h = label.measure(canvas, Some(preview.width)).height;
                label.draw(
                    canvas,
                    rect(preview.x, preview.y + toolbar + gap, preview.width, h),
                );
                y += h;
            }
            if let Some(i) = selected {
                if state.selected_color_rgba.is_some()
                    || state.selected_url
                    || state.selected_path
                    || state.selected_multiline
                {
                    let chip_h = px(Style::CONTROL_HEIGHT_SM);
                    let mut chip_x = preview.x;
                    if let Some([r, g, b, a]) = state.selected_color_rgba {
                        let swatch_w = px(28.0);
                        canvas.frame(
                            rect(chip_x, y, swatch_w, chip_h),
                            Radii::uniform(canvas.theme.radius(Style::RADIUS_SM)),
                            ColorF::rgba(
                                f32::from(r) / 255.0,
                                f32::from(g) / 255.0,
                                f32::from(b) / 255.0,
                                f32::from(a) / 255.0,
                            ),
                            Some((
                                canvas.color(ColorRole::OutlineVariant),
                                px(Style::BORDER_WIDTH),
                            )),
                        );
                        chip_x += swatch_w + gap;
                    }
                    if state.selected_url {
                        let bw = px(88.0);
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                ..Button::new(
                                    &format!("open-url:{i}"),
                                    "Open URL",
                                    ButtonVariant::Tonal,
                                )
                            },
                            rect(chip_x, y, bw, chip_h),
                        );
                        chip_x += bw + gap;
                    }
                    if state.selected_path {
                        let bw = px(92.0);
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                ..Button::new(
                                    &format!("open-path:{i}"),
                                    "Open Path",
                                    ButtonVariant::Tonal,
                                )
                            },
                            rect(chip_x, y, bw, chip_h),
                        );
                        chip_x += bw + gap;
                    }
                    if state.selected_multiline {
                        let bw = px(98.0);
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                ..Button::new(
                                    &format!("copy-singleline:{i}"),
                                    "Single Line",
                                    ButtonVariant::Tonal,
                                )
                            },
                            rect(chip_x, y, bw, chip_h),
                        );
                    }
                    y += chip_h + gap;
                }
            }
            paint_preview(
                canvas,
                draw,
                rect(preview.x, y, preview.width, bottom(preview) - y),
                entry,
                state.preview_offset,
                !filter.is_empty() && !state.entries.is_empty(),
            );
        },
    )
}

fn history_row(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    row: Rect,
    index: usize,
    entry: &ClipboardEntry<'_>,
    selected: bool,
    row_backgrounds: bool,
) {
    use ColorRole::*;
    let id = format!("entry:{index}");
    let control = draw.input.control(&id);
    let base = if selected {
        Some((Primary, OnPrimary))
    } else if control.hovered || control.pressed {
        Some((Hover, OnHover))
    } else {
        None
    };
    if let Some((fill, _)) = base {
        color_frame(canvas, row, Style::RADIUS_MD, fill, 1.0, None);
    } else if row_backgrounds {
        color_frame(
            canvas,
            row,
            Style::RADIUS_MD,
            SurfaceContainer,
            draw.style.card_opacity,
            None,
        );
    }
    let thumb_size = draw.px(40.0);
    let thumb = rect(
        row.x + draw.px(Style::SPACE_SM),
        row.y + (row.height - thumb_size) * 0.5,
        thumb_size,
        thumb_size,
    );
    let lead = if entry.image_mime() {
        "photo"
    } else {
        "file-text"
    };
    if let Some(texture) = entry.image.filter(|_| entry.image_mime()) {
        canvas.image(
            thumb,
            texture,
            ImageStyle {
                radius: canvas.theme.radius(Style::RADIUS_SM),
                fit_mode: ImageFitMode::Cover,
                ..ImageStyle::default()
            },
        );
    } else {
        let role = base.map_or(
            if entry.image_mime() {
                Secondary
            } else {
                Primary
            },
            |(_, color)| color,
        );
        canvas.glyph(thumb, lead, draw.px(24.0), canvas.color(role));
    }
    let pad = draw.px(Style::SPACE_SM);
    let pin = draw.px(16.0);
    let x = right(thumb) + draw.px(Style::SPACE_MD);
    let width = right(row) - x - pad - if entry.pinned { pin + pad } else { 0.0 };
    let role = base.map_or(OnSurface, |(_, color)| color);
    let meta_role = base.map_or(OnSurfaceVariant, |(_, color)| color);
    let title = Label {
        baseline: TextBaselineMode::FixedHeight,
        ..draw.label(canvas, entry.name(), Style::FONT_SIZE_BODY, 600, role)
    };
    let meta = Label {
        baseline: TextBaselineMode::FixedHeight,
        ..draw.label(
            canvas,
            if entry.metadata.is_empty() {
                entry.mime
            } else {
                entry.metadata
            },
            Style::FONT_SIZE_CAPTION,
            400,
            meta_role,
        )
    };
    let top = row.y + draw.px(Style::SPACE_XS);
    let h = (row.height - 2.0 * draw.px(Style::SPACE_XS)) * 0.5;
    title.draw(canvas, rect(x, top, width, h));
    meta.draw(canvas, rect(x, top + h, width, h));
    if entry.pinned {
        canvas.glyph(
            rect(right(row) - pad - pin, row.y, pin, row.height),
            "pin",
            pin,
            canvas.color(meta_role),
        );
    }
    canvas.hit(&id, row, control);
}

fn paint_preview(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    card: Rect,
    entry: Option<&ClipboardEntry<'_>>,
    offset: f32,
    filtered: bool,
) {
    use ColorRole::*;
    let border = canvas
        .theme
        .card_borders
        .then(|| (canvas.color(OutlineVariant), Style::BORDER_WIDTH));
    color_frame(
        canvas,
        card,
        Style::RADIUS_XL,
        SurfaceContainer,
        draw.style.card_opacity,
        border,
    );
    let padding = draw.px(Style::CARD_PADDING) + border.map_or(0.0, |(_, width)| width);
    let view = inset(card, padding, padding);
    if let Some(entry) = entry.filter(|entry| entry.image_mime()) {
        let h = draw.px(280.0).min(view.height).max(0.0);
        let image = rect(view.x, view.y, view.width, h);
        if let Some(texture) = entry.image {
            canvas.image(
                image,
                texture,
                ImageStyle {
                    fit_mode: ImageFitMode::Contain,
                    radius: canvas.theme.radius(Style::RADIUS_LG),
                    ..ImageStyle::default()
                },
            );
        } else {
            canvas.glyph(
                image,
                "photo",
                draw.px(64.0),
                canvas.color(OnSurfaceVariant),
            );
        }
        return;
    }
    let Some(entry) = entry else {
        let message = if filtered {
            "No matching entries."
        } else {
            "No entries in the clipboard history."
        };
        let label = draw.label(
            canvas,
            message,
            Style::FONT_SIZE_BODY,
            400,
            OnSurfaceVariant,
        );
        let h = label.measure(canvas, Some(view.width)).height;
        label.draw(canvas, rect(view.x, view.y, view.width, h));
        return;
    };
    let content: String = entry.text.chars().take(8000).collect();
    let content = content
        .lines()
        .take(200)
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\t', "    ");
    let content = if content.is_empty() {
        entry.name()
    } else {
        &content
    };
    let label = draw
        .label(canvas, content, Style::FONT_SIZE_BODY, 400, OnSurface)
        .multiline(TextWrap::Word, 500, true);
    let h = label.measure(canvas, Some(view.width)).height;
    draw.scroll(canvas, "preview-scrollbar", view, h, offset, |canvas, y| {
        canvas.hit("preview", view, ControlState::default());
        label.draw(canvas, rect(view.x, view.y - y, view.width, h));
    });
}
