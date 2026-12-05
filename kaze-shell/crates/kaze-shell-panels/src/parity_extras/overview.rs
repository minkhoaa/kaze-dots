use super::*;
use kaze_render::core::styles::Radii;
use kaze_ui::kit_controls::{ButtonVariant, TextInput, TextInputStyle};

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
            let pad = px(Style::PANEL_PADDING);
            let gap = px(Style::SPACE_SM);
            let inner = inset(bounds, pad, pad);
            let bar_h = px(Style::CONTROL_HEIGHT);
            let close_w = if style.runtime.close_buttons {
                bar_h
            } else {
                0.0
            };
            let search_w = (inner.width - if close_w > 0.0 { close_w + gap } else { 0.0 }).max(1.0);
            let mut input = state.search_input.cloned().unwrap_or_else(|| {
                let mut ti = TextInput::new(state.search);
                ti.focus(true, state.now_ms);
                ti
            });
            if input.placeholder.is_empty() {
                input.placeholder = "Type to filter workspaces or launch\u{2026}".to_owned();
            }
            let mut search_state = draw.input.control("overview-search");
            search_state.focused = true;
            input.draw(
                canvas,
                "overview-search",
                rect(inner.x, inner.y, search_w, bar_h),
                TextInputStyle {
                    font_family: &style.font_family,
                    clear_button: !state.search.is_empty(),
                    clear_hovered: draw.input.hovered == Some("overview-search/clear"),
                    surface_opacity: style.card_opacity,
                    ..TextInputStyle::default()
                },
                search_state,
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
            let filtered: Vec<(usize, &OverviewWorkspaceCard<'_>)> = state
                .workspaces
                .iter()
                .enumerate()
                .filter(|(_, ws)| {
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
            for (pos, (orig_idx, ws)) in filtered.into_iter().enumerate() {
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
                let selected = orig_idx == state.selected_workspace;
                let (border_role, border_w) = if ws.active {
                    (Primary, px(Style::EMPHASIZED_BORDER_WIDTH))
                } else if selected || ws_ctrl.focused {
                    (Secondary, px(Style::FOCUS_RING_WIDTH))
                } else if ws_ctrl.hovered {
                    (Hover, px(Style::BORDER_WIDTH))
                } else {
                    (OutlineVariant, px(Style::BORDER_WIDTH))
                };
                color_frame(
                    canvas,
                    cell,
                    Style::RADIUS_LG,
                    SurfaceContainer,
                    style.card_opacity,
                    Some((canvas.color(border_role), border_w)),
                );
                canvas.hit(&ws_id, cell, ws_ctrl);
                let ws_inner = inset(cell, px(Style::SPACE_SM), px(Style::SPACE_SM));
                let head_h = px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                draw.label(
                    canvas,
                    ws.name,
                    Style::FONT_SIZE_BODY,
                    700,
                    if ws.active { Primary } else { OnSurface },
                )
                .draw(canvas, rect(ws_inner.x, ws_inner.y, ws_inner.width, head_h));
                if ws.urgent {
                    let dot = px(8.0);
                    canvas.rect(
                        rect(right(ws_inner) - dot, ws_inner.y + px(4.0), dot, dot),
                        dot * 0.5,
                        canvas.color(Error),
                    );
                }
                let win_area = rect(
                    ws_inner.x,
                    ws_inner.y + head_h + px(Style::SPACE_XS),
                    ws_inner.width,
                    (bottom(ws_inner) - ws_inner.y - head_h - px(Style::SPACE_XS)).max(0.0),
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
                let wgap = px(Style::SPACE_XS);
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
                    let wctrl = draw.input.control(&wid);
                    let win_selected = selected && state.focused_window == Some(wi);
                    let border = if win.focused || win_selected {
                        Some((canvas.color(Primary), px(Style::FOCUS_RING_WIDTH)))
                    } else if wctrl.hovered {
                        Some((canvas.color(Hover), px(Style::BORDER_WIDTH)))
                    } else {
                        Some((canvas.color(OutlineVariant), px(Style::BORDER_WIDTH)))
                    };
                    canvas.frame(
                        wcard,
                        Radii::uniform(canvas.theme.radius(Style::RADIUS_MD)),
                        canvas.color(Surface),
                        border,
                    );
                    canvas.hit(&wid, wcard, wctrl);
                    let win_inner = inset(wcard, px(Style::SPACE_XS), px(Style::SPACE_XS));
                    draw.label(
                        canvas,
                        if win.title.is_empty() {
                            win.app_id
                        } else {
                            win.title
                        },
                        Style::FONT_SIZE_CAPTION,
                        if win.focused || win_selected {
                            700
                        } else {
                            400
                        },
                        OnSurface,
                    )
                    .draw(canvas, win_inner);
                }
            }
        },
    )
}
