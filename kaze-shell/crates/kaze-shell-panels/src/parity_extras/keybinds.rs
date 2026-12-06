use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct KeybindItem<'a> {
    pub group: &'a str,
    pub chord: &'a str,
    pub desc: &'a str,
}

#[derive(Clone, Debug, Default)]
pub struct KeybindsState<'a> {
    pub items: &'a [KeybindItem<'a>],
    pub query: &'a str,
    pub input: Option<&'a TextInput>,
    pub cursor: Option<usize>,
    pub now_ms: u64,
    pub scroll_offset: f32,
    pub interaction: Interaction<'a>,
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "super" | "alt" | "ctrl" | "shift" | "meta" | "mod"
    )
}

pub fn render_keybinds_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &KeybindsState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let panel_w = px(940.0).min(1160.0);
    let panel_h = px(620.0).min(640.0);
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
            let toolbar = px(Style::CONTROL_HEIGHT_SM);

            let needle = state.query.trim().to_ascii_lowercase();
            let filtered: Vec<&KeybindItem<'_>> = state
                .items
                .iter()
                .filter(|item| {
                    needle.is_empty()
                        || item.group.to_ascii_lowercase().contains(&needle)
                        || item.chord.to_ascii_lowercase().contains(&needle)
                        || item.desc.to_ascii_lowercase().contains(&needle)
                })
                .collect();

            let close_x = right(inner) - toolbar;
            draw.icon(
                canvas,
                "close",
                "x",
                rect(close_x, inner.y, toolbar, toolbar),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            let count_txt = if needle.is_empty() {
                format!("{} shortcuts", state.items.len())
            } else {
                format!("{} / {}", filtered.len(), state.items.len())
            };
            let badge_w = px(108.0);
            let badge = rect(
                close_x - gap - badge_w,
                inner.y + px(3.0),
                badge_w,
                toolbar - px(6.0),
            );
            canvas.rect(
                badge,
                canvas.theme.radius(Style::RADIUS_MD),
                canvas.color(ColorRole::SurfaceContainerHigh),
            );
            centered(draw.label(
                canvas,
                &count_txt,
                Style::FONT_SIZE_MINI,
                700,
                ColorRole::OnSurfaceVariant,
            ))
            .draw(canvas, badge);

            draw.label(
                canvas,
                "Keyboard Shortcuts",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(
                canvas,
                rect(
                    inner.x,
                    inner.y,
                    (badge.x - inner.x - gap).max(1.0),
                    toolbar,
                ),
            );

            let search = rect(
                inner.x,
                inner.y + toolbar + gap,
                inner.width,
                px(Style::CONTROL_HEIGHT),
            );
            draw.search_with_state(
                canvas,
                search,
                state.input,
                state.query,
                state.cursor,
                "Filter shortcuts by key, action, or group...",
                true,
                true,
                state.now_ms,
            );

            let footer_h = px(20.0);
            let body_y = bottom(search) + gap;
            let body_h = (bottom(inner) - body_y - footer_h - px(6.0)).max(1.0);
            let body = rect(inner.x, body_y, inner.width, body_h);

            if filtered.is_empty() {
                centered(draw.label(
                    canvas,
                    "No shortcuts match your filter",
                    Style::FONT_SIZE_BODY,
                    500,
                    ColorRole::OnSurfaceVariant,
                ))
                .draw(canvas, body);
            } else {
                let mut groups: Vec<(&str, Vec<&KeybindItem<'_>>)> = Vec::new();
                for item in filtered {
                    if let Some((_, list)) = groups.iter_mut().find(|(g, _)| *g == item.group) {
                        list.push(item);
                    } else {
                        groups.push((item.group, vec![item]));
                    }
                }

                let col_gap = px(Style::SPACE_MD);
                let card_pad = px(10.0);
                let head_h = px(22.0);
                let row_h = px(26.0);
                let row_gap = px(4.0);
                let gutter = OverlayScrollbar::gutter(px(1.0));
                let col_w = ((body.width - gutter - col_gap) * 0.5).floor().max(1.0);

                let mut col_heights = [0.0_f32; 2];
                let mut placements: Vec<(usize, f32, f32, usize)> =
                    Vec::with_capacity(groups.len());
                for (g_idx, (_, items)) in groups.iter().enumerate() {
                    let h = 2.0 * card_pad
                        + head_h
                        + px(6.0)
                        + items.len() as f32 * row_h
                        + items.len().saturating_sub(1) as f32 * row_gap;
                    let col = usize::from(col_heights[1] < col_heights[0]);
                    let y = col_heights[col];
                    placements.push((col, y, h, g_idx));
                    col_heights[col] += h + col_gap;
                }
                let extent = (col_heights[0].max(col_heights[1]) - col_gap).max(0.0);

                draw.scroll(
                    canvas,
                    "keybinds-scrollbar",
                    body,
                    extent,
                    state.scroll_offset,
                    |canvas, offset| {
                        let keycap_bg = canvas.color(ColorRole::SurfaceContainerHigh);
                        let keycap_border = canvas.color(ColorRole::OutlineVariant);
                        let mod_bg = canvas.color(ColorRole::Primary).multiply_alpha(0.18);
                        let mod_border = canvas.color(ColorRole::Primary).multiply_alpha(0.55);
                        let cap_r = canvas.theme.radius(Style::RADIUS_SM);
                        let cap_h = px(20.0);
                        let cap_pad = px(6.0);
                        let cap_gap = px(4.0);
                        let max_chord_w = (col_w * 0.50).min(px(210.0));

                        for &(col, y, h, g_idx) in &placements {
                            let cy = body.y + y - offset;
                            if cy + h < body.y || cy > bottom(body) {
                                continue;
                            }
                            let card = rect(body.x + col as f32 * (col_w + col_gap), cy, col_w, h);
                            color_frame(
                                canvas,
                                card,
                                Style::RADIUS_LG,
                                ColorRole::SurfaceContainer,
                                style.card_opacity,
                                style
                                    .runtime
                                    .card_borders
                                    .then_some((canvas.color(ColorRole::OutlineVariant), px(1.0))),
                            );
                            let ci = inset(card, card_pad, card_pad);
                            let (group_name, items) = &groups[g_idx];
                            let cnt_txt = format!("{}", items.len());
                            draw.label(
                                canvas,
                                group_name,
                                Style::FONT_SIZE_CAPTION,
                                700,
                                ColorRole::Primary,
                            )
                            .draw(
                                canvas,
                                rect(ci.x, ci.y, (ci.width - px(28.0)).max(1.0), head_h),
                            );
                            let mut clbl = draw.label(
                                canvas,
                                &cnt_txt,
                                Style::FONT_SIZE_MINI,
                                600,
                                ColorRole::OnSurfaceVariant,
                            );
                            clbl.align = TextAlign::End;
                            clbl.draw(canvas, rect(right(ci) - px(28.0), ci.y, px(28.0), head_h));

                            let mut ry = ci.y + head_h + px(6.0);
                            for item in items {
                                let row = rect(ci.x, ry, ci.width, row_h);
                                if ry + row_h >= body.y && ry <= bottom(body) {
                                    let mut kx = row.x;
                                    let cap_y = row.y + (row_h - cap_h) * 0.5;
                                    let limit_x = row.x + max_chord_w;
                                    let alts: Vec<&str> = item
                                        .chord
                                        .split(" / ")
                                        .map(str::trim)
                                        .filter(|t| !t.is_empty())
                                        .collect();
                                    for (alt_idx, alt) in alts.iter().enumerate() {
                                        let tokens: Vec<&str> = alt
                                            .split('+')
                                            .map(str::trim)
                                            .filter(|t| !t.is_empty())
                                            .collect();
                                        let Some(&first_tok) = tokens.first() else {
                                            continue;
                                        };
                                        if alt_idx > 0 {
                                            let sep_w = px(10.0);
                                            let first_w = (draw
                                                .label(
                                                    canvas,
                                                    first_tok,
                                                    Style::FONT_SIZE_MINI,
                                                    700,
                                                    ColorRole::OnSurface,
                                                )
                                                .measure(canvas, None)
                                                .width
                                                + 2.0 * cap_pad)
                                                .max(px(20.0));
                                            if kx + sep_w + cap_gap * 0.5 + first_w > limit_x {
                                                break;
                                            }
                                            centered(draw.label(
                                                canvas,
                                                "/",
                                                Style::FONT_SIZE_MINI,
                                                600,
                                                ColorRole::OnSurfaceVariant,
                                            ))
                                            .draw(canvas, rect(kx, cap_y, sep_w, cap_h));
                                            kx += sep_w + cap_gap * 0.5;
                                        }
                                        for token in tokens {
                                            let is_mod = is_modifier_token(token);
                                            let lbl = draw.label(
                                                canvas,
                                                token,
                                                Style::FONT_SIZE_MINI,
                                                700,
                                                if is_mod {
                                                    ColorRole::Primary
                                                } else {
                                                    ColorRole::OnSurface
                                                },
                                            );
                                            let tw = lbl.measure(canvas, None).width;
                                            let kw = (tw + 2.0 * cap_pad).max(px(20.0));
                                            if kx + kw > limit_x && kx > row.x {
                                                break;
                                            }
                                            let pill = rect(kx, cap_y, kw.min(limit_x - kx), cap_h);
                                            canvas.frame(
                                                pill,
                                                Radii::uniform(cap_r),
                                                if is_mod { mod_bg } else { keycap_bg },
                                                Some((
                                                    if is_mod { mod_border } else { keycap_border },
                                                    1.0,
                                                )),
                                            );
                                            centered(lbl).draw(canvas, pill);
                                            kx += pill.width + cap_gap;
                                        }
                                    }
                                    let desc_x = (kx + px(6.0)).max(row.x + px(112.0));
                                    let desc_w = (right(row) - desc_x).max(1.0);
                                    draw.label(
                                        canvas,
                                        item.desc,
                                        Style::FONT_SIZE_CAPTION,
                                        400,
                                        ColorRole::OnSurface,
                                    )
                                    .draw(canvas, rect(desc_x, row.y, desc_w, row_h));
                                }
                                ry += row_h + row_gap;
                            }
                        }
                    },
                );
            }

            draw.label(
                canvas,
                "Type to filter   |   Scroll to browse   |   Esc clear or close",
                Style::FONT_SIZE_MINI,
                500,
                ColorRole::OnSurfaceVariant,
            )
            .draw(
                canvas,
                rect(inner.x, bottom(inner) - footer_h, inner.width, footer_h),
            );
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keybinds_panel_clamps_within_1366x768_at_high_ui_scale() {
        let palette = Palette::dark_default();
        let base_style = ExtraStyle::default();
        let (base_scene, _) =
            render_keybinds_parity(&palette, &base_style, &KeybindsState::default());
        assert_eq!(base_scene.width, 968);
        assert_eq!(base_scene.height, 650);

        for ui_scale in [1.25_f32, 1.5_f32, 2.0_f32] {
            let style = ExtraStyle {
                ui_scale,
                ..ExtraStyle::default()
            };
            let (scene, _) = render_keybinds_parity(&palette, &style, &KeybindsState::default());
            assert!(scene.width <= 1366);
            assert!(scene.height <= 768);
        }
    }
}
