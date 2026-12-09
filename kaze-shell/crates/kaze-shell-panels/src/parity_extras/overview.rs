use super::*;
use kaze_render::core::styles::Radii;
use kaze_ui::kit_controls::{ButtonVariant, TextInput};

#[derive(Clone, Copy, Debug, Default)]
pub struct OverviewWindowCard<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub app_id: &'a str,
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OverviewWorkspaceCard<'a> {
    pub id: i32,
    pub name: &'a str,
    pub active: bool,
    pub urgent: bool,
    pub windows: &'a [OverviewWindowCard<'a>],
}

#[derive(Clone, Debug)]
pub struct OverviewState<'a> {
    pub output_width: u32,
    pub output_height: u32,
    pub workspaces: &'a [OverviewWorkspaceCard<'a>],
    pub selected_workspace: usize,
    pub focused_window: Option<usize>,
    pub columns: usize,
    pub search: &'a str,
    pub search_input: Option<&'a TextInput>,
    pub now_ms: u64,
    pub interaction: Interaction<'a>,
}

impl Default for OverviewState<'_> {
    fn default() -> Self {
        Self {
            output_width: 1920,
            output_height: 1080,
            workspaces: &[],
            selected_workspace: 0,
            focused_window: None,
            columns: 3,
            search: "",
            search_input: None,
            now_ms: 0,
            interaction: Interaction::default(),
        }
    }
}

pub fn render_overview_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &OverviewState<'_>,
) -> ParitySurface {
    use ColorRole::*;
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let panel_w = px(960.0).min((state.output_width.max(320) as f32) * 0.85);
    let panel_h = px(580.0).min((state.output_height.max(240) as f32) * 0.82);
    render_popup(
        palette,
        style,
        panel_w,
        panel_h,
        panel_frame(style),
        |canvas, bounds| {
            let expressive = draw.expressive();
            let pad = px(if expressive {
                Style::PANEL_PADDING + Style::SPACE_XS
            } else {
                Style::PANEL_PADDING
            });
            let gap = px(if expressive {
                Style::SPACE_MD
            } else {
                Style::SPACE_SM
            });
            let inner = inset(bounds, pad, pad);
            let bar_h = px(Style::CONTROL_HEIGHT);
            let close_w = if style.runtime.close_buttons {
                bar_h
            } else {
                0.0
            };
            let search_w = (inner.width - if close_w > 0.0 { close_w + gap } else { 0.0 }).max(1.0);
            draw.search_field(
                canvas,
                "overview-search",
                rect(inner.x, inner.y, search_w, bar_h),
                state.search_input,
                state.search,
                None,
                "Type to filter workspaces or launch...",
                true,
                !state.search.is_empty(),
                state.now_ms,
            );
            if style.runtime.close_buttons {
                draw.icon(
                    canvas,
                    "close",
                    "x",
                    rect(right(inner) - bar_h, inner.y, bar_h, bar_h),
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
            }
            let grid_area = rect(
                inner.x,
                inner.y + bar_h + gap,
                inner.width,
                (bottom(inner) - inner.y - bar_h - gap).max(0.0),
            );
            let query = state.search.trim().to_lowercase();
            let filtered: Vec<&OverviewWorkspaceCard<'_>> = state
                .workspaces
                .iter()
                .filter(|ws| {
                    query.is_empty()
                        || ws.name.to_lowercase().contains(&query)
                        || ws.windows.iter().any(|w| {
                            w.title.to_lowercase().contains(&query)
                                || w.app_id.to_lowercase().contains(&query)
                        })
                })
                .collect();
            if filtered.is_empty() {
                centered(draw.label(
                    canvas,
                    "No matching workspaces",
                    Style::FONT_SIZE_BODY,
                    400,
                    OnSurfaceVariant,
                ))
                .draw(canvas, grid_area);
                return;
            }
            let cols = state.columns.max(1).min(filtered.len().max(1));
            let rows = filtered.len().div_ceil(cols).max(1);
            let cell_w = ((grid_area.width - gap * (cols - 1) as f32) / cols as f32).max(1.0);
            let cell_h = ((grid_area.height - gap * (rows - 1) as f32) / rows as f32).max(1.0);
            for (pos, ws) in filtered.into_iter().enumerate() {
                let col = pos % cols;
                let row = pos / cols;
                let cell = rect(
                    grid_area.x + col as f32 * (cell_w + gap),
                    grid_area.y + row as f32 * (cell_h + gap),
                    cell_w,
                    cell_h,
                );
                let ws_id = format!("overview-ws:{}", ws.id);
                let ws_ctrl = draw.input.control(&ws_id);
                let selected = pos == state.selected_workspace;
                let ws_border = if ws.active {
                    Some((
                        canvas.color(Primary),
                        px(if expressive {
                            Style::FOCUS_RING_WIDTH
                        } else {
                            Style::EMPHASIZED_BORDER_WIDTH
                        }),
                    ))
                } else if selected || ws_ctrl.focused {
                    Some((canvas.color(Secondary), px(Style::FOCUS_RING_WIDTH)))
                } else if ws_ctrl.hovered {
                    tonal_card_border(canvas, Hover, px(Style::BORDER_WIDTH))
                } else {
                    tonal_card_border(canvas, OutlineVariant, px(Style::BORDER_WIDTH))
                };
                let ws_fill = if expressive && (ws.active || selected || ws_ctrl.hovered) {
                    SurfaceContainerHigh
                } else {
                    SurfaceContainer
                };
                color_frame(
                    canvas,
                    cell,
                    if expressive {
                        Style::RADIUS_XL
                    } else {
                        Style::RADIUS_LG
                    },
                    ws_fill,
                    style.card_opacity,
                    ws_border,
                );
                canvas.hit(&ws_id, cell, ws_ctrl);
                let ws_pad = px(if expressive {
                    Style::SPACE_MD
                } else {
                    Style::SPACE_SM
                });
                let ws_inner = inset(cell, ws_pad, ws_pad);
                let head_h = px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                let mut right_edge = right(ws_inner);
                let head_gap = px(if expressive { 6.0 } else { Style::SPACE_XS });
                if ws.urgent {
                    let dot = px(8.0);
                    right_edge -= dot;
                    canvas.rect(
                        rect(right_edge, ws_inner.y + (head_h - dot) * 0.5, dot, dot),
                        dot * 0.5,
                        canvas.color(Error),
                    );
                    right_edge -= head_gap;
                }
                if pos < 9 {
                    let hint_text = format!("^{}", pos + 1);
                    let hint_label = draw.label(
                        canvas,
                        &hint_text,
                        Style::FONT_SIZE_MINI,
                        500,
                        OnSurfaceVariant,
                    );
                    let hint_w = hint_label.measure(canvas, None).width
                        + if expressive { px(10.0) } else { 0.0 };
                    right_edge -= hint_w;
                    if expressive {
                        let pill_h = px(16.0).min(head_h);
                        let pill = rect(
                            right_edge,
                            ws_inner.y + (head_h - pill_h) * 0.5,
                            hint_w,
                            pill_h,
                        );
                        canvas.rect(pill, pill_h * 0.5, canvas.color(SurfaceContainerHighest));
                        centered(hint_label).draw(canvas, pill);
                    } else {
                        hint_label.draw(canvas, rect(right_edge, ws_inner.y, hint_w, head_h));
                    }
                    right_edge -= head_gap;
                }
                if !ws.windows.is_empty() {
                    let count_text = format!("{}", ws.windows.len());
                    let count_role = if expressive && ws.active {
                        OnPrimaryContainer
                    } else {
                        OnSurfaceVariant
                    };
                    let count_label = centered(draw.label(
                        canvas,
                        &count_text,
                        Style::FONT_SIZE_MINI,
                        600,
                        count_role,
                    ));
                    let badge_h = px(if expressive { 18.0 } else { 16.0 }).min(head_h);
                    let badge_w = (count_label.measure(canvas, None).width + px(10.0)).max(badge_h);
                    right_edge -= badge_w;
                    let badge_rect = rect(
                        right_edge,
                        ws_inner.y + (head_h - badge_h) * 0.5,
                        badge_w,
                        badge_h,
                    );
                    canvas.rect(
                        badge_rect,
                        badge_h * 0.5,
                        canvas.color(if expressive && ws.active {
                            PrimaryContainer
                        } else if expressive {
                            SurfaceContainerHighest
                        } else {
                            SurfaceContainerHigh
                        }),
                    );
                    count_label.draw(canvas, badge_rect);
                    right_edge -= head_gap;
                }
                let name_w = (right_edge - ws_inner.x).max(0.0);
                draw.label(
                    canvas,
                    ws.name,
                    Style::FONT_SIZE_BODY,
                    700,
                    if ws.active { Primary } else { OnSurface },
                )
                .draw(canvas, rect(ws_inner.x, ws_inner.y, name_w, head_h));
                let win_top_gap = px(if expressive {
                    Style::SPACE_SM
                } else {
                    Style::SPACE_XS
                });
                let win_area = rect(
                    ws_inner.x,
                    ws_inner.y + head_h + win_top_gap,
                    ws_inner.width,
                    (bottom(ws_inner) - ws_inner.y - head_h - win_top_gap).max(0.0),
                );
                if ws.windows.is_empty() {
                    centered(draw.label(
                        canvas,
                        "Empty",
                        Style::FONT_SIZE_CAPTION,
                        400,
                        OnSurfaceVariant,
                    ))
                    .draw(canvas, win_area);
                    continue;
                }
                let wcols = (ws.windows.len() as f32).sqrt().ceil().max(1.0) as usize;
                let wrows = ws.windows.len().div_ceil(wcols).max(1);
                let wgap = px(if expressive { 6.0 } else { Style::SPACE_XS });
                let ww = ((win_area.width - wgap * (wcols - 1) as f32) / wcols as f32).max(1.0);
                let wh = ((win_area.height - wgap * (wrows - 1) as f32) / wrows as f32).max(1.0);
                for (wi, win) in ws.windows.iter().enumerate() {
                    let wc = wi % wcols;
                    let wr = wi / wcols;
                    let wcard = rect(
                        win_area.x + wc as f32 * (ww + wgap),
                        win_area.y + wr as f32 * (wh + wgap),
                        ww,
                        wh,
                    );
                    let wid = format!("overview-win:{}", win.id);
                    let close_id = format!("overview-win-close:{}", win.id);
                    let wctrl = draw.input.control(&wid);
                    let win_selected = selected && state.focused_window == Some(wi);
                    let close_hovered = draw.input.hovered == Some(close_id.as_str());
                    let emphasized = win.focused || win_selected;
                    let border = if emphasized {
                        Some((canvas.color(Primary), px(Style::FOCUS_RING_WIDTH)))
                    } else if wctrl.hovered || close_hovered {
                        tonal_card_border(canvas, Hover, px(Style::BORDER_WIDTH))
                    } else {
                        tonal_card_border(canvas, OutlineVariant, px(Style::BORDER_WIDTH))
                    };
                    let win_fill = if expressive {
                        if emphasized {
                            PrimaryContainer
                        } else if wctrl.hovered || close_hovered {
                            SurfaceContainerHighest
                        } else {
                            Surface
                        }
                    } else {
                        Surface
                    };
                    let win_text_role = if expressive && emphasized {
                        OnPrimaryContainer
                    } else {
                        OnSurface
                    };
                    canvas.frame(
                        wcard,
                        Radii::uniform(canvas.theme.radius(if expressive {
                            Style::RADIUS_LG
                        } else {
                            Style::RADIUS_MD
                        })),
                        canvas.color(win_fill),
                        border,
                    );
                    canvas.hit(&wid, wcard, wctrl);
                    let win_pad = px(if expressive {
                        Style::SPACE_SM
                    } else {
                        Style::SPACE_XS
                    });
                    let win_inner = inset(wcard, win_pad, win_pad);
                    let close_s = px(18.0);
                    let show_close = (win_selected || wctrl.hovered || close_hovered)
                        && wcard.width >= px(54.0)
                        && wcard.height >= px(28.0);
                    let title_w = if show_close {
                        (win_inner.width - close_s - px(Style::SPACE_XS)).max(0.0)
                    } else {
                        win_inner.width
                    };
                    draw.label(
                        canvas,
                        if win.title.is_empty() {
                            win.app_id
                        } else {
                            win.title
                        },
                        Style::FONT_SIZE_CAPTION,
                        if emphasized { 700 } else { 400 },
                        win_text_role,
                    )
                    .draw(
                        canvas,
                        rect(win_inner.x, win_inner.y, title_w, win_inner.height),
                    );
                    if show_close {
                        let close_rect =
                            rect(right(win_inner) - close_s, win_inner.y, close_s, close_s);
                        if expressive {
                            let close_ctrl = draw.input.control(&close_id);
                            let (bg, fg) = if close_hovered || close_ctrl.pressed {
                                (canvas.color(Error), canvas.color(OnError))
                            } else if emphasized {
                                (
                                    canvas.color(OnPrimaryContainer).multiply_alpha(0.14),
                                    canvas.color(OnPrimaryContainer),
                                )
                            } else {
                                (
                                    canvas.color(SurfaceContainerHigh),
                                    canvas.color(OnSurfaceVariant),
                                )
                            };
                            canvas.rect(close_rect, close_s * 0.5, bg);
                            canvas.glyph(close_rect, "x", px(Style::FONT_SIZE_MINI), fg);
                            canvas.hit(&close_id, close_rect, close_ctrl);
                        } else {
                            let close_variant = if close_hovered {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Ghost
                            };
                            draw.icon(
                                canvas,
                                &close_id,
                                "x",
                                close_rect,
                                close_variant,
                                Style::FONT_SIZE_MINI,
                            );
                        }
                    }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_renders_workspace_badges_and_window_close_hits_cleanly() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let wins = [OverviewWindowCard {
            id: "w1",
            title: "Terminal",
            app_id: "foot",
            focused: true,
        }];
        let workspaces = [
            OverviewWorkspaceCard {
                id: 1,
                name: "1: Code",
                active: true,
                urgent: true,
                windows: &wins,
            },
            OverviewWorkspaceCard {
                id: 2,
                name: "2: Web",
                active: false,
                urgent: false,
                windows: &[],
            },
        ];
        let (scene, hits) = render_overview_parity(
            &palette,
            &style,
            &OverviewState {
                workspaces: &workspaces,
                selected_workspace: 0,
                focused_window: Some(0),
                search: "Term",
                ..OverviewState::default()
            },
        );
        let clear_hit = hits
            .iter()
            .find(|h| h.id == "overview-search/clear")
            .expect("clear button hit");
        let ws_hit = hits
            .iter()
            .find(|h| h.id == "overview-ws:1")
            .expect("workspace hit");
        let win_pos = hits
            .iter()
            .position(|h| h.id == "overview-win:w1")
            .expect("window hit");
        let close_pos = hits
            .iter()
            .position(|h| h.id == "overview-win-close:w1")
            .expect("window close hit");
        assert!(close_pos > win_pos);
        let win_hit = &hits[win_pos];
        let close_hit = &hits[close_pos];
        assert!(
            clear_hit.rect.x >= 0.0
                && clear_hit.rect.x + clear_hit.rect.width <= scene.width as f32 + 1.0
        );
        assert!(
            ws_hit.rect.x >= 0.0 && ws_hit.rect.x + ws_hit.rect.width <= scene.width as f32 + 1.0
        );
        assert!(
            close_hit.rect.x >= win_hit.rect.x
                && close_hit.rect.x + close_hit.rect.width <= win_hit.rect.x + win_hit.rect.width
                && close_hit.rect.y >= win_hit.rect.y
                && close_hit.rect.y + close_hit.rect.height <= win_hit.rect.y + win_hit.rect.height
        );
    }
}
