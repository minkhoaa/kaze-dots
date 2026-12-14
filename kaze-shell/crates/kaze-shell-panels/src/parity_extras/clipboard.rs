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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardFilter {
    #[default]
    All,
    Pinned,
    Images,
    Links,
}

impl ClipboardFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Pinned, Self::Images, Self::Links];

    pub fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Pinned => "pinned",
            Self::Images => "images",
            Self::Links => "links",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "pinned" => Some(Self::Pinned),
            "images" => Some(Self::Images),
            "links" => Some(Self::Links),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Pinned => "Pinned",
            Self::Images => "Images",
            Self::Links => "Links",
        }
    }

    pub fn cycle(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::All, true) | (Self::Images, false) => Self::Pinned,
            (Self::Pinned, true) | (Self::Links, false) => Self::Images,
            (Self::Images, true) | (Self::All, false) => Self::Links,
            (Self::Links, true) | (Self::Pinned, false) => Self::All,
        }
    }
}

fn is_link_text(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.chars().any(char::is_whitespace)
}

#[derive(Clone, Debug, Default)]
pub struct ClipboardState<'a> {
    pub entries: &'a [ClipboardEntry<'a>],
    pub query: &'a str,
    pub active_filter: ClipboardFilter,
    pub input: Option<&'a TextInput>,
    pub cursor: Option<usize>,
    pub now_ms: u64,
    pub selected: Option<usize>,
    pub list_offset: f32,
    pub history_pointer: Option<Point>,
    pub preview_offset: f32,
    pub row_backgrounds: bool,
    pub confirming_delete: Option<usize>,
    pub confirming_clear: bool,
    pub paused: bool,
    pub selected_color_rgba: Option<[u8; 4]>,
    pub selected_url: bool,
    pub selected_path: bool,
    pub selected_multiline: bool,
    pub has_image_action: bool,
    pub interaction: Interaction<'a>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClipboardPane {
    pub viewport: Rect,
    pub extent: f32,
    pub offset: f32,
}

impl ClipboardPane {
    pub fn max_offset(self) -> f32 {
        (self.extent - self.viewport.height).max(0.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClipboardMetrics {
    pub history: ClipboardPane,
    pub preview: ClipboardPane,
    pub stride: f32,
    pub row_height: f32,
    pub scale: f32,
}

impl ClipboardMetrics {
    pub fn reveal_row(self, position: usize, current: f32) -> f32 {
        let y = self.stride * position as f32;
        let top = (y + self.row_height - self.history.viewport.height).min(y);
        current.clamp(top, y).clamp(0.0, self.history.max_offset())
    }
}

pub fn render_clipboard_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &ClipboardState<'_>,
) -> ParitySurface {
    render_clipboard_measured(palette, style, state).0
}

pub fn render_clipboard_measured(
    palette: &Palette,
    style: &ExtraStyle,
    state: &ClipboardState<'_>,
) -> (ParitySurface, ClipboardMetrics) {
    let mut metrics = ClipboardMetrics::default();
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let expressive = draw.expressive();
    let px = |n| draw.px(n);
    metrics.scale = px(1.0);
    let surface = render_popup(
        palette,
        style,
        px(720.0),
        px(560.0),
        panel_frame(style),
        |canvas, bounds| {
            let panel_pad = px(if expressive {
                Style::PANEL_PADDING + Style::SPACE_XS
            } else {
                Style::PANEL_PADDING
            });
            let inner = inset(bounds, panel_pad, panel_pad);
            let gap = px(if expressive { 10.0 } else { Style::SPACE_SM });
            let left_w = ((inner.width - gap) * 0.4).round();
            let pane_pad = px(if expressive {
                Style::SPACE_XS
            } else {
                Style::SPACE_SM
            });
            let sidebar = inset(
                rect(inner.x, inner.y, left_w, inner.height),
                pane_pad,
                pane_pad,
            );
            let preview = inset(
                rect(
                    inner.x + left_w + gap,
                    inner.y,
                    inner.width - left_w - gap,
                    inner.height,
                ),
                pane_pad,
                pane_pad,
            );
            let toolbar = px(Style::CONTROL_HEIGHT_SM);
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
            draw.label(
                canvas,
                "Clipboard",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(
                canvas,
                rect(
                    sidebar.x,
                    sidebar.y,
                    (pause_x - sidebar.x - gap).max(1.0),
                    toolbar,
                ),
            );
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
                "Filter clipboard...",
                true,
                true,
                state.now_ms,
            );
            let mut list_top = bottom(search) + gap;
            let chip_h = px(if expressive { 28.0 } else { 24.0 });
            let chip_gap = px(if expressive { 6.0 } else { 4.0 });
            let chip_w = ((sidebar.width - chip_gap * (ClipboardFilter::ALL.len() as f32 - 1.0))
                / ClipboardFilter::ALL.len() as f32)
                .max(1.0);
            for (idx, filt) in ClipboardFilter::ALL.into_iter().enumerate() {
                let chip_id = format!("clip-filter:{}", filt.id());
                let active = state.active_filter == filt;
                draw.button(
                    canvas,
                    Button {
                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                        padding_x: Some(px(Style::SPACE_XS)),
                        ..Button::new(
                            &chip_id,
                            filt.label(),
                            if active {
                                ButtonVariant::TabActive
                            } else {
                                ButtonVariant::Tonal
                            },
                        )
                    },
                    rect(
                        sidebar.x + idx as f32 * (chip_w + chip_gap),
                        list_top,
                        chip_w,
                        chip_h,
                    ),
                );
            }
            list_top += chip_h + gap;
            if state.paused {
                let banner_h = px(Style::CONTROL_HEIGHT_SM);
                let banner = rect(sidebar.x, list_top, sidebar.width, banner_h);
                if expressive {
                    canvas.rect(
                        banner,
                        banner_h * 0.5,
                        canvas
                            .color(ColorRole::PrimaryContainer)
                            .multiply_alpha(style.card_opacity),
                    );
                } else {
                    color_frame(
                        canvas,
                        banner,
                        Style::RADIUS_MD,
                        ColorRole::SurfaceContainerHigh,
                        style.card_opacity,
                        tonal_card_border(canvas, ColorRole::Primary, px(Style::BORDER_WIDTH)),
                    );
                }
                draw.label(
                    canvas,
                    "History paused",
                    Style::FONT_SIZE_CAPTION,
                    700,
                    if expressive {
                        ColorRole::OnPrimaryContainer
                    } else {
                        ColorRole::Primary
                    },
                )
                .draw(
                    canvas,
                    inset(
                        banner,
                        px(if expressive {
                            Style::SPACE_MD
                        } else {
                            Style::SPACE_SM
                        }),
                        0.0,
                    ),
                );
                list_top = bottom(banner) + gap;
            }
            if state.confirming_clear {
                let conf_pad = px(if expressive {
                    Style::SPACE_SM
                } else {
                    Style::SPACE_XS
                });
                let conf_h = px(Style::CONTROL_HEIGHT_SM * 2.0) + 2.0 * conf_pad;
                let conf = rect(sidebar.x, list_top, sidebar.width, conf_h);
                color_frame(
                    canvas,
                    conf,
                    if expressive {
                        Style::RADIUS_XL
                    } else {
                        Style::RADIUS_MD
                    },
                    if expressive {
                        ColorRole::ErrorContainer
                    } else {
                        ColorRole::SurfaceContainerHigh
                    },
                    style.card_opacity,
                    tonal_card_border(canvas, ColorRole::Error, px(Style::BORDER_WIDTH)),
                );
                let ci = inset(conf, conf_pad, conf_pad);
                let row_h = px(Style::CONTROL_HEIGHT_SM - 2.0);
                draw.label(
                    canvas,
                    "Clear clipboard history?",
                    Style::FONT_SIZE_CAPTION,
                    700,
                    if expressive {
                        ColorRole::OnErrorContainer
                    } else {
                        ColorRole::OnSurface
                    },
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
                    let btn_rect =
                        rect(ci.x + i as f32 * (bw + px(Style::SPACE_XS)), by, bw, row_h);
                    if expressive {
                        confirm_pill_button(
                            canvas,
                            draw,
                            id,
                            label,
                            variant == ButtonVariant::Danger,
                            btn_rect,
                        );
                    } else {
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                padding_x: Some(px(Style::SPACE_XS)),
                                ..Button::new(id, label, variant)
                            },
                            btn_rect,
                        );
                    }
                }
                list_top = bottom(conf) + gap;
            } else if let Some(del_idx) = state.confirming_delete {
                let conf_pad = px(if expressive {
                    Style::SPACE_SM
                } else {
                    Style::SPACE_XS
                });
                let conf_h = px(Style::CONTROL_HEIGHT_SM * 2.0) + 2.0 * conf_pad;
                let conf = rect(sidebar.x, list_top, sidebar.width, conf_h);
                color_frame(
                    canvas,
                    conf,
                    if expressive {
                        Style::RADIUS_XL
                    } else {
                        Style::RADIUS_MD
                    },
                    if expressive {
                        ColorRole::ErrorContainer
                    } else {
                        ColorRole::SurfaceContainerHigh
                    },
                    style.card_opacity,
                    tonal_card_border(canvas, ColorRole::Error, px(Style::BORDER_WIDTH)),
                );
                let ci = inset(conf, conf_pad, conf_pad);
                let row_h = px(Style::CONTROL_HEIGHT_SM - 2.0);
                draw.label(
                    canvas,
                    if state.entries.get(del_idx).is_some_and(|entry| entry.pinned) {
                        "Delete pinned entry?"
                    } else {
                        "Delete this entry?"
                    },
                    Style::FONT_SIZE_CAPTION,
                    700,
                    if expressive {
                        ColorRole::OnErrorContainer
                    } else {
                        ColorRole::OnSurface
                    },
                )
                .draw(canvas, rect(ci.x, ci.y, ci.width, row_h));
                let bw = ((ci.width - px(Style::SPACE_XS)) * 0.5).max(1.0);
                let by = bottom(ci) - row_h;
                let cancel_rect = rect(ci.x, by, bw, row_h);
                let del_rect = rect(ci.x + bw + px(Style::SPACE_XS), by, bw, row_h);
                let del_id = format!("delete-confirm:{del_idx}");
                if expressive {
                    confirm_pill_button(
                        canvas,
                        draw,
                        "delete-cancel",
                        "Cancel",
                        false,
                        cancel_rect,
                    );
                    confirm_pill_button(canvas, draw, &del_id, "Confirm delete", true, del_rect);
                } else {
                    draw.button(
                        canvas,
                        Button {
                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(px(Style::SPACE_XS)),
                            ..Button::new("delete-cancel", "Cancel", ButtonVariant::Tonal)
                        },
                        cancel_rect,
                    );
                    draw.button(
                        canvas,
                        Button {
                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(px(Style::SPACE_XS)),
                            ..Button::new(&del_id, "Confirm delete", ButtonVariant::Danger)
                        },
                        del_rect,
                    );
                }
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
                    let kind_ok = match state.active_filter {
                        ClipboardFilter::All => true,
                        ClipboardFilter::Pinned => entry.pinned,
                        ClipboardFilter::Images => entry.image_mime(),
                        ClipboardFilter::Links => !entry.image_mime() && is_link_text(entry.text),
                    };
                    (kind_ok
                        && (filter.is_empty()
                            || entry.name().to_lowercase().contains(&filter)
                            || entry.text.to_lowercase().contains(&filter)))
                    .then_some(i)
                })
                .collect();
            let selected = state
                .selected
                .filter(|i| filtered.contains(i))
                .or_else(|| filtered.first().copied());
            metrics.history.viewport = list;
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
                let h = px(if expressive { 50.0 } else { 46.0 });
                let row_gap = px(if expressive { 6.0 } else { Style::SPACE_XS });
                let stride = h + row_gap;
                metrics.stride = stride;
                metrics.row_height = h;
                metrics.history.extent = stride * filtered.len() as f32 - row_gap;
                draw.scroll(
                    canvas,
                    "history-scrollbar",
                    list,
                    metrics.history.extent,
                    state.list_offset,
                    |canvas, offset| {
                        metrics.history.offset = offset;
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
                                HistoryRowMeta {
                                    index: i,
                                    pos,
                                    selected: selected == Some(i),
                                    row_backgrounds: state.row_backgrounds,
                                    pointer: state.history_pointer.map(|p| Point {
                                        x: p.x + list.x,
                                        y: p.y + list.y,
                                    }),
                                },
                                &state.entries[i],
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
                let mut actions: Vec<(&str, &str, ButtonVariant)> = vec![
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
                ];
                if state.has_image_action && entry.image_mime() {
                    actions.push(("image-action", "photo", ButtonVariant::Tonal));
                }
                actions.push(("copy", "copy", ButtonVariant::Tonal));
                for (action, glyph, variant) in actions {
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
                        let swatch_w = px(if expressive { 32.0 } else { 28.0 });
                        canvas.frame(
                            rect(chip_x, y, swatch_w, chip_h),
                            Radii::uniform(if expressive {
                                chip_h * 0.5
                            } else {
                                canvas.theme.radius(Style::RADIUS_SM)
                            }),
                            ColorF::rgba(
                                f32::from(r) / 255.0,
                                f32::from(g) / 255.0,
                                f32::from(b) / 255.0,
                                f32::from(a) / 255.0,
                            ),
                            tonal_card_border(
                                canvas,
                                ColorRole::OutlineVariant,
                                px(Style::BORDER_WIDTH),
                            ),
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
                &mut metrics.preview,
                canvas,
                draw,
                rect(preview.x, y, preview.width, bottom(preview) - y),
                entry,
                state.preview_offset,
                !filter.is_empty() && !state.entries.is_empty(),
            );
        },
    );
    (surface, metrics)
}

fn confirm_pill_button(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    id: &str,
    label: &str,
    destructive: bool,
    bounds: Rect,
) {
    use ColorRole::*;
    let ctrl = draw.input.control(id);
    let (bg, fg) = if destructive {
        let base = canvas.color(Error);
        let text = canvas.color(OnError);
        let fill = if ctrl.pressed {
            base.lerp_srgb(text, 0.16)
        } else if ctrl.hovered {
            base.lerp_srgb(text, 0.08)
        } else {
            base
        };
        (fill, text)
    } else {
        let alpha = if ctrl.pressed {
            0.26
        } else if ctrl.hovered {
            0.22
        } else {
            0.14
        };
        (
            canvas.color(OnErrorContainer).multiply_alpha(alpha),
            canvas.color(OnErrorContainer),
        )
    };
    canvas.rect(bounds, bounds.height * 0.5, bg);
    let mut text = centered(draw.label(
        canvas,
        label,
        Style::FONT_SIZE_MINI,
        if destructive { 700 } else { 600 },
        OnSurface,
    ));
    text.color = Some(fg);
    text.draw(canvas, inset(bounds, draw.px(Style::SPACE_XS), 0.0));
    canvas.hit(id, bounds, ctrl);
}

#[derive(Clone, Copy)]
struct HistoryRowMeta {
    index: usize,
    pos: usize,
    selected: bool,
    row_backgrounds: bool,
    pointer: Option<Point>,
}

fn history_row(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    row: Rect,
    row_meta: HistoryRowMeta,
    entry: &ClipboardEntry<'_>,
) {
    use ColorRole::*;
    let HistoryRowMeta {
        index,
        pos,
        selected,
        row_backgrounds,
        pointer,
    } = row_meta;
    let expressive = draw.expressive();
    let id = format!("entry:{index}");
    let mut control = draw.input.control(&id);
    if let Some(point) = pointer {
        control.hovered = row.contains(point);
    }
    let base = if selected {
        if expressive {
            Some((PrimaryContainer, OnPrimaryContainer))
        } else {
            Some((Primary, OnPrimary))
        }
    } else if control.hovered || control.pressed {
        if expressive {
            Some((SurfaceContainerHigh, OnSurface))
        } else {
            Some((Hover, OnHover))
        }
    } else {
        None
    };
    let row_radius = if expressive {
        Style::RADIUS_LG
    } else {
        Style::RADIUS_MD
    };
    if let Some((fill, _)) = base {
        color_frame(canvas, row, row_radius, fill, 1.0, None);
    } else if row_backgrounds || expressive {
        color_frame(
            canvas,
            row,
            row_radius,
            if expressive && !row_backgrounds {
                SurfaceContainerLow
            } else {
                SurfaceContainer
            },
            draw.style.card_opacity,
            None,
        );
    }
    let thumb_size = draw.px(if expressive { 36.0 } else { 40.0 });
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
                radius: if expressive {
                    draw.px(10.0).min(thumb_size * 0.45)
                } else {
                    canvas.theme.radius(Style::RADIUS_SM)
                },
                fit_mode: ImageFitMode::Cover,
                ..ImageStyle::default()
            },
        );
    } else if expressive {
        let (badge_bg, badge_fg) = if selected {
            (Primary, OnPrimary)
        } else if entry.image_mime() {
            (SecondaryContainer, OnSecondaryContainer)
        } else {
            (SurfaceContainerHigh, Primary)
        };
        canvas.rect(thumb, thumb_size * 0.5, canvas.color(badge_bg));
        canvas.glyph(thumb, lead, draw.px(18.0), canvas.color(badge_fg));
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
    let shortcut_text = (pos < 9).then(|| format!("^{}", pos + 1));
    let shortcut_w = shortcut_text.as_deref().map_or(0.0, |txt| {
        draw.label(canvas, txt, Style::FONT_SIZE_MINI, 500, OnSurfaceVariant)
            .measure(canvas, None)
            .width
            + draw.px(if expressive { 10.0 } else { 4.0 })
    });
    let x = right(thumb) + draw.px(Style::SPACE_MD);
    let trailing = (if entry.pinned { pin + pad * 0.5 } else { 0.0 })
        + (if shortcut_w > 0.0 {
            shortcut_w + pad * 0.5
        } else {
            0.0
        });
    let width = (right(row) - x - pad - trailing).max(1.0);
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
    let mut tx = right(row) - pad;
    if let Some(ref txt) = shortcut_text {
        tx -= shortcut_w;
        let mut hint = draw.label(canvas, txt, Style::FONT_SIZE_MINI, 500, meta_role);
        if expressive {
            let pill_h = draw.px(18.0).min(row.height - draw.px(8.0));
            let pill = rect(tx, row.y + (row.height - pill_h) * 0.5, shortcut_w, pill_h);
            canvas.rect(
                pill,
                pill_h * 0.5,
                if selected {
                    canvas.color(OnPrimaryContainer).multiply_alpha(0.14)
                } else {
                    canvas.color(SurfaceContainerHigh)
                },
            );
            hint.color = Some(if selected {
                canvas.color(OnPrimaryContainer).multiply_alpha(0.85)
            } else {
                canvas.color(OnSurfaceVariant).multiply_alpha(0.8)
            });
            centered(hint).draw(canvas, pill);
        } else {
            hint.color = Some(if selected {
                canvas.color(OnPrimary).multiply_alpha(0.72)
            } else {
                canvas.color(OnSurfaceVariant).multiply_alpha(0.65)
            });
            centered(hint).draw(canvas, rect(tx, row.y, shortcut_w, row.height));
        }
        tx -= pad * 0.5;
    }
    if entry.pinned {
        tx -= pin;
        canvas.glyph(
            rect(tx, row.y, pin, row.height),
            "pin",
            pin,
            canvas.color(meta_role),
        );
    }
    canvas.hit(&id, row, control);
}

fn paint_preview(
    pane: &mut ClipboardPane,
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    card: Rect,
    entry: Option<&ClipboardEntry<'_>>,
    offset: f32,
    filtered: bool,
) {
    use ColorRole::*;
    let expressive = draw.expressive();
    let border = canvas
        .theme
        .card_borders
        .then(|| (canvas.color(OutlineVariant), Style::BORDER_WIDTH));
    color_frame(
        canvas,
        card,
        if expressive {
            Style::RADIUS_XL + Style::SPACE_XS
        } else {
            Style::RADIUS_XL
        },
        SurfaceContainer,
        draw.style.card_opacity,
        border,
    );
    let padding = draw.px(if expressive {
        Style::CARD_PADDING + Style::SPACE_XS
    } else {
        Style::CARD_PADDING
    }) + border.map_or(0.0, |(_, width)| width);
    let view = inset(card, padding, padding);
    pane.viewport = view;
    if let Some(entry) = entry.filter(|entry| entry.image_mime()) {
        let h = draw.px(280.0).min(view.height).max(0.0);
        let image = rect(view.x, view.y, view.width, h);
        if let Some(texture) = entry.image {
            canvas.image(
                image,
                texture,
                ImageStyle {
                    fit_mode: ImageFitMode::Contain,
                    radius: canvas.theme.radius(if expressive {
                        Style::RADIUS_XL
                    } else {
                        Style::RADIUS_LG
                    }),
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
    pane.extent = h;
    draw.scroll(canvas, "preview-scrollbar", view, h, offset, |canvas, y| {
        pane.offset = y;
        canvas.hit("preview", view, ControlState::default());
        label.draw(canvas, rect(view.x, view.y - y, view.width, h));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_filter_chips_and_shortcut_hints_render_without_overlap() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let entries = [
            ClipboardEntry {
                mime: "text/plain",
                text: "https://example.com",
                pinned: true,
                ..ClipboardEntry::default()
            },
            ClipboardEntry {
                mime: "text/plain",
                text: "hello world",
                pinned: false,
                ..ClipboardEntry::default()
            },
        ];
        let (scene, hits) = render_clipboard_parity(
            &palette,
            &style,
            &ClipboardState {
                entries: &entries,
                active_filter: ClipboardFilter::All,
                selected: Some(0),
                ..ClipboardState::default()
            },
        );
        let chip_ids = [
            "clip-filter:all",
            "clip-filter:pinned",
            "clip-filter:images",
            "clip-filter:links",
        ];
        let mut chip_rects = Vec::new();
        for id in chip_ids {
            let hit = hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing chip hit {id}"));
            assert!(hit.rect.x >= 0.0 && hit.rect.y >= 0.0);
            assert!(hit.rect.x + hit.rect.width <= scene.width as f32 + 0.5);
            assert!(hit.rect.y + hit.rect.height <= scene.height as f32 + 0.5);
            chip_rects.push(hit.rect);
        }
        for i in 0..chip_rects.len() {
            for j in (i + 1)..chip_rects.len() {
                let a = chip_rects[i];
                let b = chip_rects[j];
                let ox = a.x < b.x + b.width - 0.1 && a.x + a.width > b.x + 0.1;
                let oy = a.y < b.y + b.height - 0.1 && a.y + a.height > b.y + 0.1;
                assert!(!(ox && oy), "filter chip overlap between {i} and {j}");
            }
        }
        let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
        assert!(ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "^1")
        }));
        assert!(ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "^2")
        }));
    }
}

#[test]
fn wave2b_clipboard_measures_both_panes_and_clamps_dead_space() {
    let long = "wrapped line of preview text\n".repeat(180);
    let entries = vec![
        ClipboardEntry {
            mime: "text/plain",
            text: &long,
            ..Default::default()
        };
        60
    ];
    let measure = |entries: &[ClipboardEntry<'_>]| {
        render_clipboard_measured(
            &Palette::dark_default(),
            &ExtraStyle::default(),
            &ClipboardState {
                entries,
                selected: Some(0),
                list_offset: 99000.,
                preview_offset: 99000.,
                ..Default::default()
            },
        )
        .1
    };
    let m = measure(&entries);
    assert!(m.history.max_offset() > 0. && m.preview.max_offset() > 0.);
    for pane in [m.history, m.preview] {
        assert_eq!(pane.offset, pane.extent - pane.viewport.height);
    }
    assert_eq!(m.reveal_row(59, 0.), m.history.max_offset());
    let m = measure(&entries[..1]);
    assert_eq!(m.history.offset, 0.);
    assert!(m.preview.offset > 0.);
}
