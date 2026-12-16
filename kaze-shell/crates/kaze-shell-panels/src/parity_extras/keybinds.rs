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
    pub active_group: Option<&'a str>,
    pub selected_index: Option<usize>,
    pub status_message: &'a str,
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

pub fn keybinds_groups<'a>(items: &'a [KeybindItem<'a>]) -> Vec<&'a str> {
    let mut groups: Vec<&'a str> = Vec::new();
    for item in items {
        if !groups.contains(&item.group) {
            groups.push(item.group);
        }
    }
    groups
}

fn grouped_filtered<'a>(
    items: &'a [KeybindItem<'a>],
    query: &str,
    active_group: Option<&str>,
) -> Vec<(&'a str, Vec<(usize, &'a KeybindItem<'a>)>)> {
    let needle = query.trim().to_ascii_lowercase();
    let mut groups: Vec<(&'a str, Vec<(usize, &'a KeybindItem<'a>)>)> = Vec::new();
    for (orig_idx, item) in items.iter().enumerate() {
        if let Some(group_filter) = active_group {
            if item.group != group_filter {
                continue;
            }
        }
        if !needle.is_empty()
            && !item.group.to_ascii_lowercase().contains(&needle)
            && !item.chord.to_ascii_lowercase().contains(&needle)
            && !item.desc.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        if let Some((_, list)) = groups.iter_mut().find(|(g, _)| *g == item.group) {
            list.push((orig_idx, item));
        } else {
            groups.push((item.group, vec![(orig_idx, item)]));
        }
    }
    groups
}

pub fn keybinds_filtered_indices(
    items: &[KeybindItem<'_>],
    query: &str,
    active_group: Option<&str>,
) -> Vec<usize> {
    let groups = grouped_filtered(items, query, active_group);
    let mut out = Vec::new();
    for (_, entries) in groups {
        for (orig_idx, _) in entries {
            out.push(orig_idx);
        }
    }
    out
}

pub fn keybinds_content_extent(
    items: &[KeybindItem<'_>],
    query: &str,
    active_group: Option<&str>,
    ui_scale: f32,
) -> (f32, f32) {
    let style = ExtraStyle {
        ui_scale,
        ..ExtraStyle::default()
    };
    let state = KeybindsState {
        items,
        query,
        active_group,
        ..KeybindsState::default()
    };
    let scroll = keybinds_scroll_state(&style, &state);
    (scroll.content_extent(), scroll.viewport_extent())
}

fn keybinds_spacing(draw: Draw<'_>) -> (f32, f32) {
    let expressive = draw.expressive();
    let pad = draw.px(if expressive {
        Style::PANEL_PADDING + Style::SPACE_XS
    } else {
        Style::PANEL_PADDING
    });
    let gap = draw.px(if expressive { 10.0 } else { Style::SPACE_SM });
    (pad, gap)
}

pub fn keybinds_scroll_state(style: &ExtraStyle, state: &KeybindsState<'_>) -> ScrollState {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let panel_h = px(620.0).min(640.0);
    let (pad, gap) = keybinds_spacing(draw);
    let toolbar = px(Style::CONTROL_HEIGHT_SM);
    let search_h = px(Style::CONTROL_HEIGHT);
    let chips_h = if state.items.is_empty() {
        0.0
    } else {
        px(26.0) + gap
    };
    let footer_h = px(20.0);
    let body_h =
        (panel_h - 2.0 * pad - toolbar - gap - search_h - chips_h - gap - footer_h - px(6.0))
            .max(1.0);
    let groups = grouped_filtered(state.items, state.query, state.active_group);
    let mut scroll = ScrollState::default();
    scroll.request_offset(state.scroll_offset);
    let col_gap = px(Style::SPACE_MD);
    let card_pad = px(10.0);
    let head_h = px(22.0);
    let row_h = px(26.0);
    let row_gap = px(4.0);
    let mut col_heights = [0.0_f32; 2];
    for (_, list) in groups {
        let h = 2.0 * card_pad
            + head_h
            + px(6.0)
            + list.len() as f32 * row_h
            + list.len().saturating_sub(1) as f32 * row_gap;
        let col = usize::from(col_heights[1] < col_heights[0]);
        if let Some(row) = state
            .selected_index
            .and_then(|id| list.iter().position(|(idx, _)| *idx == id))
        {
            let top =
                col_heights[col] + card_pad + head_h + px(6.0) + row as f32 * (row_h + row_gap);
            scroll.request_scroll_into_view(top, row_h, card_pad);
        }
        col_heights[col] += h + col_gap;
    }
    let extent = (col_heights[0].max(col_heights[1]) - col_gap).max(0.0);
    scroll.set_extents(body_h, extent);
    scroll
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
            let expressive = draw.expressive();
            let (pad, gap) = keybinds_spacing(draw);
            let inner = inset(bounds, pad, pad);
            let toolbar = px(Style::CONTROL_HEIGHT_SM);

            let needle = state.query.trim().to_ascii_lowercase();
            let groups = grouped_filtered(state.items, state.query, state.active_group);
            let filtered_count: usize = groups.iter().map(|(_, list)| list.len()).sum();

            let close_x = right(inner) - toolbar;
            draw.icon(
                canvas,
                "close",
                "x",
                rect(close_x, inner.y, toolbar, toolbar),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            let count_txt = if needle.is_empty() && state.active_group.is_none() {
                format!("{} shortcuts", state.items.len())
            } else {
                format!("{filtered_count} / {}", state.items.len())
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
                if expressive {
                    badge.height * 0.5
                } else {
                    canvas.theme.radius(Style::RADIUS_MD)
                },
                canvas.color(if expressive {
                    ColorRole::PrimaryContainer
                } else {
                    ColorRole::SurfaceContainerHigh
                }),
            );
            centered(draw.label(
                canvas,
                &count_txt,
                Style::FONT_SIZE_MINI,
                700,
                if expressive {
                    ColorRole::OnPrimaryContainer
                } else {
                    ColorRole::OnSurfaceVariant
                },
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

            let mut body_y = bottom(search) + gap;
            if !state.items.is_empty() {
                let chip_h = px(26.0);
                let chip_gap = px(6.0);
                let chip_pad = px(18.0);
                let mut cx = inner.x;
                let all_groups = keybinds_groups(state.items);
                let mut chip_specs: Vec<(String, &str, bool)> =
                    Vec::with_capacity(all_groups.len() + 1);
                chip_specs.push((
                    "kb-group:all".to_owned(),
                    "All",
                    state.active_group.is_none(),
                ));
                for group_name in all_groups {
                    chip_specs.push((
                        format!("kb-group:{group_name}"),
                        group_name,
                        state.active_group == Some(group_name),
                    ));
                }
                for (chip_id, label, active) in chip_specs {
                    let tw = draw
                        .label(
                            canvas,
                            label,
                            Style::FONT_SIZE_MINI,
                            600,
                            ColorRole::OnSurface,
                        )
                        .measure(canvas, None)
                        .width;
                    let cw = (tw + chip_pad).max(px(40.0));
                    if cx + cw > right(inner) {
                        break;
                    }
                    let chip_rect = rect(cx, body_y, cw, chip_h);
                    draw.button(
                        canvas,
                        Button {
                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(px(Style::SPACE_SM)),
                            ..Button::new(
                                &chip_id,
                                label,
                                if active {
                                    ButtonVariant::TabActive
                                } else {
                                    ButtonVariant::Tonal
                                },
                            )
                        },
                        chip_rect,
                    );
                    cx += cw + chip_gap;
                }
                body_y += chip_h + gap;
            }

            let footer_h = px(20.0);
            let body_h = (bottom(inner) - body_y - footer_h - px(6.0)).max(1.0);
            let body = rect(inner.x, body_y, inner.width, body_h);

            if groups.is_empty() {
                centered(draw.label(
                    canvas,
                    "No shortcuts match your filter",
                    Style::FONT_SIZE_BODY,
                    500,
                    ColorRole::OnSurfaceVariant,
                ))
                .draw(canvas, body);
            } else {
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
                        let mod_bg = if expressive {
                            canvas.color(ColorRole::PrimaryContainer)
                        } else {
                            canvas.color(ColorRole::Primary).multiply_alpha(0.18)
                        };
                        let mod_border = canvas.color(ColorRole::Primary).multiply_alpha(0.55);
                        let sel_bg = if expressive {
                            canvas.color(ColorRole::PrimaryContainer)
                        } else {
                            canvas.color(ColorRole::Primary).multiply_alpha(0.16)
                        };
                        let sel_border = canvas.color(ColorRole::Primary).multiply_alpha(0.55);
                        let hover_bg = if expressive {
                            canvas.color(ColorRole::SurfaceContainerHigh)
                        } else {
                            canvas.color(ColorRole::OnSurface).multiply_alpha(0.08)
                        };
                        let cap_r = if expressive {
                            px(20.0) * 0.5
                        } else {
                            canvas.theme.radius(Style::RADIUS_SM)
                        };
                        let row_radius = canvas.theme.radius(if expressive {
                            Style::RADIUS_MD
                        } else {
                            Style::RADIUS_SM
                        });
                        let row_r = Radii::uniform(row_radius);
                        let cap_h = px(20.0);
                        let cap_pad = px(6.0);
                        let cap_gap = px(4.0);
                        let copy_w = px(18.0);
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
                                if expressive {
                                    Style::RADIUS_XL
                                } else {
                                    Style::RADIUS_LG
                                },
                                ColorRole::SurfaceContainer,
                                style.card_opacity,
                                tonal_card_border(canvas, ColorRole::OutlineVariant, px(1.0)),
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
                            for &(orig_idx, item) in items {
                                let row = rect(ci.x, ry, ci.width, row_h);
                                if ry + row_h >= body.y && ry <= bottom(body) {
                                    let row_id = format!("kb-item:{orig_idx}");
                                    let row_state = state.interaction.control(&row_id);
                                    let is_selected = state.selected_index == Some(orig_idx);
                                    let is_hovered = row_state.hovered || row_state.pressed;
                                    if is_selected {
                                        canvas.frame(
                                            row,
                                            row_r,
                                            sel_bg,
                                            canvas.theme.card_borders.then_some((sel_border, 1.0)),
                                        );
                                    } else if is_hovered {
                                        canvas.rect(row, row_radius, hover_bg);
                                    }
                                    let clip_y0 = row.y.max(body.y);
                                    let clip_y1 = bottom(row).min(bottom(body));
                                    if clip_y1 > clip_y0 + 1.0 {
                                        canvas.hit(
                                            &row_id,
                                            rect(row.x, clip_y0, row.width, clip_y1 - clip_y0),
                                            row_state,
                                        );
                                    }

                                    let mut kx = row.x + px(4.0);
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
                                            let (cap_fill, cap_fg) = if expressive && is_selected {
                                                if is_mod {
                                                    (
                                                        canvas.color(ColorRole::Primary),
                                                        ColorRole::OnPrimary,
                                                    )
                                                } else {
                                                    (
                                                        canvas
                                                            .color(ColorRole::OnPrimaryContainer)
                                                            .multiply_alpha(0.14),
                                                        ColorRole::OnPrimaryContainer,
                                                    )
                                                }
                                            } else if is_mod {
                                                (
                                                    mod_bg,
                                                    if expressive {
                                                        ColorRole::OnPrimaryContainer
                                                    } else {
                                                        ColorRole::Primary
                                                    },
                                                )
                                            } else {
                                                (keycap_bg, ColorRole::OnSurface)
                                            };
                                            let lbl = draw.label(
                                                canvas,
                                                token,
                                                Style::FONT_SIZE_MINI,
                                                700,
                                                cap_fg,
                                            );
                                            let tw = lbl.measure(canvas, None).width;
                                            let kw = (tw + 2.0 * cap_pad).max(px(20.0));
                                            if kx + kw > limit_x && kx > row.x + px(4.0) {
                                                break;
                                            }
                                            let pill = rect(kx, cap_y, kw.min(limit_x - kx), cap_h);
                                            canvas.frame(
                                                pill,
                                                Radii::uniform(cap_r),
                                                cap_fill,
                                                canvas.theme.card_borders.then_some((
                                                    if is_mod { mod_border } else { keycap_border },
                                                    1.0,
                                                )),
                                            );
                                            centered(lbl).draw(canvas, pill);
                                            kx += pill.width + cap_gap;
                                        }
                                    }
                                    let show_copy = is_selected || is_hovered;
                                    let trailing_pad =
                                        if show_copy { copy_w + px(4.0) } else { px(4.0) };
                                    let desc_x = (kx + px(6.0)).max(row.x + px(112.0));
                                    let desc_w = (right(row) - trailing_pad - desc_x).max(1.0);
                                    draw.label(
                                        canvas,
                                        item.desc,
                                        Style::FONT_SIZE_CAPTION,
                                        400,
                                        if expressive && is_selected {
                                            ColorRole::OnPrimaryContainer
                                        } else {
                                            ColorRole::OnSurface
                                        },
                                    )
                                    .draw(canvas, rect(desc_x, row.y, desc_w, row_h));
                                    if show_copy {
                                        canvas.glyph(
                                            rect(
                                                right(row) - copy_w - px(2.0),
                                                row.y,
                                                copy_w,
                                                row_h,
                                            ),
                                            "copy",
                                            px(13.0),
                                            canvas.color(if is_selected {
                                                if expressive {
                                                    ColorRole::OnPrimaryContainer
                                                } else {
                                                    ColorRole::Primary
                                                }
                                            } else {
                                                ColorRole::OnSurfaceVariant
                                            }),
                                        );
                                    }
                                }
                                ry += row_h + row_gap;
                            }
                        }
                    },
                );
            }

            let footer_text = if state.status_message.is_empty() {
                "Type to filter  |  Tab group  |  Click or Enter to copy  |  Esc close"
            } else {
                state.status_message
            };
            let footer_role = if state.status_message.is_empty() {
                ColorRole::OnSurfaceVariant
            } else {
                ColorRole::Primary
            };
            draw.label(canvas, footer_text, Style::FONT_SIZE_MINI, 500, footer_role)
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

    #[test]
    fn keybinds_group_chips_and_item_hits_render_without_overlap() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let items = [
            KeybindItem {
                group: "Shell",
                chord: "Super+Space",
                desc: "Open launcher",
            },
            KeybindItem {
                group: "Window",
                chord: "Super+Q",
                desc: "Close active window",
            },
            KeybindItem {
                group: "Shell",
                chord: "Super+Shift+S",
                desc: "Region screenshot",
            },
        ];
        assert_eq!(keybinds_groups(&items), vec!["Shell", "Window"]);
        assert_eq!(keybinds_filtered_indices(&items, "", None), vec![0, 2, 1]);
        assert_eq!(
            keybinds_filtered_indices(&items, "", Some("Window")),
            vec![1]
        );

        let (scene, hits) = render_keybinds_parity(
            &palette,
            &style,
            &KeybindsState {
                items: &items,
                selected_index: Some(0),
                status_message: "Copied: Super+Space",
                ..KeybindsState::default()
            },
        );
        for expected in [
            "kb-group:all",
            "kb-group:Shell",
            "kb-group:Window",
            "kb-item:0",
            "kb-item:1",
            "kb-item:2",
        ] {
            let hit = hits
                .iter()
                .find(|h| h.id == expected)
                .unwrap_or_else(|| panic!("missing hit {expected}"));
            assert!(hit.rect.x >= 0.0 && hit.rect.y >= 0.0);
            assert!(hit.rect.x + hit.rect.width <= scene.width as f32 + 0.5);
            assert!(hit.rect.y + hit.rect.height <= scene.height as f32 + 0.5);
        }
        let kb_hits: Vec<&HitRegion> = hits.iter().filter(|h| h.id.starts_with("kb-")).collect();
        for i in 0..kb_hits.len() {
            for j in (i + 1)..kb_hits.len() {
                let a = kb_hits[i].rect;
                let b = kb_hits[j].rect;
                let overlap_x = a.x < b.x + b.width - 0.1 && a.x + a.width > b.x + 0.1;
                let overlap_y = a.y < b.y + b.height - 0.1 && a.y + a.height > b.y + 0.1;
                assert!(
                    !(overlap_x && overlap_y),
                    "overlap between {} and {}",
                    kb_hits[i].id,
                    kb_hits[j].id
                );
            }
        }
    }
}
