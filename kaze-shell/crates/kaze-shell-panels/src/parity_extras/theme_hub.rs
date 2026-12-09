use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeHubTab {
    #[default]
    Styles,
    Palettes,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ThemeHubPreset<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub category: &'a str,
    pub summary: &'a str,
    pub badge: &'a str,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ThemeHubPalette<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    pub colors: [[f32; 3]; 6],
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ThemeHubState<'a> {
    pub tab: ThemeHubTab,
    pub active_style: &'a str,
    pub active_palette: &'a str,
    pub dark_mode: bool,
    pub presets: &'a [ThemeHubPreset<'a>],
    pub palettes: &'a [ThemeHubPalette<'a>],
    pub query: &'a str,
    pub input: Option<&'a TextInput>,
    pub cursor: Option<usize>,
    pub now_ms: u64,
    pub selected: Option<usize>,
    pub scroll_offset: f32,
    pub tab_offset_x: f32,
    pub tab_fade: f32,
    pub interaction: Interaction<'a>,
}

pub fn theme_hub_filtered_preset_indices(
    presets: &[ThemeHubPreset<'_>],
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    presets
        .iter()
        .enumerate()
        .filter_map(|(idx, preset)| {
            (needle.is_empty()
                || preset.id.to_lowercase().contains(&needle)
                || preset.title.to_lowercase().contains(&needle)
                || preset.category.to_lowercase().contains(&needle)
                || preset.summary.to_lowercase().contains(&needle)
                || preset.badge.to_lowercase().contains(&needle))
            .then_some(idx)
        })
        .collect()
}

pub fn theme_hub_filtered_palette_indices(
    palettes: &[ThemeHubPalette<'_>],
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    palettes
        .iter()
        .enumerate()
        .filter_map(|(idx, pal)| {
            (needle.is_empty()
                || pal.id.to_lowercase().contains(&needle)
                || pal.name.to_lowercase().contains(&needle)
                || pal.kind.to_lowercase().contains(&needle))
            .then_some(idx)
        })
        .collect()
}

fn color_rgb(rgb: [f32; 3]) -> ColorF {
    ColorF::rgba(rgb[0], rgb[1], rgb[2], 1.0)
}

fn hex_color(hex: u32) -> ColorF {
    ColorF::rgba(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        1.0,
    )
}

struct WirePalette {
    bg: ColorF,
    bar: ColorF,
    win: ColorF,
    border: ColorF,
    pri: ColorF,
    sec: ColorF,
    muted: ColorF,
}

fn wire_palette_for(preset_id: &str, canvas: &ControlCanvas<'_>) -> WirePalette {
    match preset_id {
        "swiss-grid" => WirePalette {
            bg: hex_color(0xf5f2eb),
            bar: hex_color(0xeae5da),
            win: hex_color(0xffffff),
            border: hex_color(0x2c2a26),
            pri: hex_color(0xc83e2b),
            sec: hex_color(0x4f6d7a),
            muted: hex_color(0x9a958b),
        },
        "tui-hacker" => WirePalette {
            bg: hex_color(0x070c08),
            bar: hex_color(0x0c140e),
            win: hex_color(0x0d1a10),
            border: hex_color(0x1f6e38),
            pri: hex_color(0x33ff66),
            sec: hex_color(0x17c94a),
            muted: hex_color(0x1e5c31),
        },
        "retro-90s" => WirePalette {
            bg: hex_color(0x008080),
            bar: hex_color(0xc0c0c0),
            win: hex_color(0xd4d0c8),
            border: hex_color(0x404040),
            pri: hex_color(0x000080),
            sec: hex_color(0x808080),
            muted: hex_color(0x808080),
        },
        _ => WirePalette {
            bg: canvas.color(ColorRole::Surface),
            bar: canvas.color(ColorRole::SurfaceContainerHigh),
            win: canvas.color(ColorRole::SurfaceContainer),
            border: canvas.color(ColorRole::OutlineVariant),
            pri: canvas.color(ColorRole::Primary),
            sec: canvas.color(ColorRole::Secondary),
            muted: canvas
                .color(ColorRole::OnSurfaceVariant)
                .multiply_alpha(0.35),
        },
    }
}

fn draw_window_stub(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    radius: f32,
    wp: &WirePalette,
    accent: ColorF,
) {
    canvas.frame(area, Radii::uniform(radius), wp.win, Some((wp.border, 1.0)));
    let pad = 6.0;
    if area.width > 24.0 && area.height > 20.0 {
        canvas.rect(
            rect(
                area.x + pad,
                area.y + pad,
                (area.width * 0.45).min(48.0),
                3.0,
            ),
            1.5,
            accent,
        );
        canvas.rect(
            rect(
                area.x + pad,
                area.y + pad + 6.0,
                (area.width - 2.0 * pad) * 0.75,
                2.5,
            ),
            1.0,
            wp.muted,
        );
        canvas.rect(
            rect(
                area.x + pad,
                area.y + pad + 12.0,
                (area.width - 2.0 * pad) * 0.55,
                2.5,
            ),
            1.0,
            wp.muted,
        );
    }
}

fn draw_preset_wireframe(canvas: &mut ControlCanvas<'_>, area: Rect, preset_id: &str) {
    let wp = wire_palette_for(preset_id, canvas);
    let frame_r = match preset_id {
        "omarchy-rail" | "swiss-grid" | "ghost-zero" | "tui-hacker" | "retro-90s" => 2.0,
        _ => 7.0,
    };
    canvas.frame(area, Radii::uniform(frame_r), wp.bg, Some((wp.border, 1.0)));
    canvas.clipped(area, frame_r, |canvas| {
        let w = area.width;
        let h = area.height;
        match preset_id {
            "omarchy-rail" => {
                let rail_w = 14.0;
                canvas.rect(rect(area.x, area.y, rail_w, h), 0.0, wp.bar);
                canvas.rect(rect(area.x + 3.0, area.y + 6.0, 8.0, 8.0), 1.0, wp.pri);
                for idx in 1..4 {
                    canvas.rect(
                        rect(area.x + 3.0, area.y + 6.0 + idx as f32 * 11.0, 8.0, 8.0),
                        1.0,
                        wp.muted,
                    );
                }
                let pane_w = (w - rail_w) * 0.5;
                draw_window_stub(
                    canvas,
                    rect(area.x + rail_w, area.y, pane_w, h),
                    0.0,
                    &wp,
                    wp.pri,
                );
                draw_window_stub(
                    canvas,
                    rect(area.x + rail_w + pane_w, area.y, pane_w, h),
                    0.0,
                    &wp,
                    wp.sec,
                );
            }
            "swiss-grid" => {
                let bar_h = 12.0;
                canvas.rect(rect(area.x, area.y, w, bar_h), 0.0, wp.bar);
                canvas.rect(rect(area.x, area.y + bar_h, w, 1.0), 0.0, wp.border);
                canvas.rect(rect(area.x + 6.0, area.y + 4.0, 14.0, 4.0), 0.0, wp.pri);
                canvas.rect(
                    rect(right(area) - 24.0, area.y + 4.0, 18.0, 4.0),
                    0.0,
                    wp.border,
                );
                let g = 6.0;
                let wy = area.y + bar_h + g;
                let wh = (h - bar_h - 2.0 * g).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 0.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    0.0,
                    &wp,
                    wp.sec,
                );
            }
            "corner-hud" => {
                let g = 6.0;
                let pod_h = 11.0;
                canvas.frame(
                    rect(area.x + g, area.y + g, 42.0, pod_h),
                    Radii::uniform(2.0),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(
                    rect(area.x + g + 4.0, area.y + g + 3.5, 10.0, 4.0),
                    1.0,
                    wp.pri,
                );
                canvas.frame(
                    rect(right(area) - g - 48.0, area.y + g, 48.0, pod_h),
                    Radii::uniform(2.0),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(
                    rect(right(area) - g - 20.0, area.y + g + 3.5, 14.0, 4.0),
                    1.0,
                    wp.sec,
                );
                let wy = area.y + g + pod_h + 5.0;
                let wh = (h - (wy - area.y) - g).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 2.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    2.0,
                    &wp,
                    wp.sec,
                );
            }
            "ghost-zero" => {
                canvas.rect(
                    rect(area.x + w * 0.35, area.y + 2.0, w * 0.3, 2.0),
                    1.0,
                    wp.pri,
                );
                let pane_w = w * 0.5;
                draw_window_stub(
                    canvas,
                    rect(area.x, area.y + 5.0, pane_w, h - 5.0),
                    0.0,
                    &wp,
                    wp.pri,
                );
                draw_window_stub(
                    canvas,
                    rect(area.x + pane_w, area.y + 5.0, pane_w, h - 5.0),
                    0.0,
                    &wp,
                    wp.sec,
                );
            }
            "hardware-notch" => {
                let notch_w = 64.0;
                let notch_h = 12.0;
                canvas.frame(
                    rect(
                        area.x + (w - notch_w) * 0.5,
                        area.y - 2.0,
                        notch_w,
                        notch_h + 2.0,
                    ),
                    Radii::uniform(6.0),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(
                    rect(area.x + (w - 22.0) * 0.5, area.y + 4.0, 22.0, 3.5),
                    2.0,
                    wp.pri,
                );
                let g = 7.0;
                let wy = area.y + notch_h + 5.0;
                let wh = (h - notch_h - 21.0).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 5.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    5.0,
                    &wp,
                    wp.sec,
                );
                canvas.rect(
                    rect(area.x + (w - 46.0) * 0.5, bottom(area) - 8.0, 46.0, 5.0),
                    2.5,
                    wp.bar,
                );
            }
            "glass-studio" => {
                let g = 7.0;
                let bar_h = 11.0;
                canvas.frame(
                    rect(area.x + g, area.y + 4.0, w - 2.0 * g, bar_h),
                    Radii::uniform(5.5),
                    wp.bar.multiply_alpha(0.85),
                    Some((wp.border, 1.0)),
                );
                canvas.rect(rect(area.x + g + 6.0, area.y + 8.0, 14.0, 3.0), 1.5, wp.pri);
                let wy = area.y + 19.0;
                let wh = (h - 36.0).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 7.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    7.0,
                    &wp,
                    wp.sec,
                );
                let dock_w = 64.0;
                let dock_x = area.x + (w - dock_w) * 0.5;
                canvas.frame(
                    rect(dock_x, bottom(area) - 12.0, dock_w, 9.0),
                    Radii::uniform(4.5),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                for idx in 0..5 {
                    canvas.rect(
                        rect(
                            dock_x + 7.0 + idx as f32 * 11.0,
                            bottom(area) - 10.0,
                            6.0,
                            5.0,
                        ),
                        2.0,
                        if idx == 1 { wp.pri } else { wp.sec },
                    );
                }
            }
            "floating-rail" => {
                let g = 6.0;
                let rail_w = 13.0;
                canvas.frame(
                    rect(area.x + g, area.y + g, rail_w, h - 2.0 * g),
                    Radii::uniform(6.0),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(
                    rect(area.x + g + 3.5, area.y + g + 6.0, 6.0, 10.0),
                    3.0,
                    wp.pri,
                );
                let wx = area.x + g + rail_w + g;
                let ww = ((w - (wx - area.x) - 2.0 * g) * 0.5).max(1.0);
                let wh = (h - 2.0 * g).max(1.0);
                draw_window_stub(canvas, rect(wx, area.y + g, ww, wh), 6.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(wx + ww + g, area.y + g, ww, wh),
                    6.0,
                    &wp,
                    wp.sec,
                );
            }
            "caelestia" => {
                let rail_w = 15.0;
                let frame = 4.0;
                canvas.rect(rect(area.x, area.y, w, h), 0.0, wp.bar);
                let inner = rect(
                    area.x + rail_w,
                    area.y + frame,
                    (w - rail_w - frame).max(1.0),
                    (h - 2.0 * frame).max(1.0),
                );
                canvas.rect(inner, 7.0, wp.bg);
                canvas.rect(rect(area.x + 5.0, area.y + 5.0, 5.0, 5.0), 2.5, wp.pri);
                canvas.rect(rect(area.x + 3.0, area.y + 13.0, 9.0, 22.0), 4.5, wp.win);
                canvas.rect(rect(area.x + 5.0, area.y + 15.5, 5.0, 8.0), 2.5, wp.pri);
                canvas.rect(rect(area.x + 5.5, area.y + 25.5, 4.0, 3.0), 1.5, wp.sec);
                canvas.rect(rect(area.x + 6.0, area.y + 30.0, 3.0, 3.0), 1.5, wp.muted);
                canvas.rect(
                    rect(area.x + 6.5, area.y + h * 0.48, 2.0, 12.0),
                    1.0,
                    wp.muted,
                );
                canvas.rect(
                    rect(area.x + 3.0, bottom(area) - 24.0, 9.0, 16.0),
                    4.5,
                    wp.win,
                );
                canvas.rect(
                    rect(area.x + 5.0, bottom(area) - 21.0, 5.0, 3.0),
                    1.5,
                    wp.sec,
                );
                canvas.rect(
                    rect(area.x + 5.0, bottom(area) - 16.0, 5.0, 3.0),
                    1.5,
                    wp.pri,
                );
                let g = 4.0;
                let ww = ((inner.width - 3.0 * g) * 0.5).max(1.0);
                let wh = (inner.height - 2.0 * g).max(1.0);
                draw_window_stub(
                    canvas,
                    rect(inner.x + g, inner.y + g, ww, wh),
                    5.0,
                    &wp,
                    wp.pri,
                );
                draw_window_stub(
                    canvas,
                    rect(inner.x + 2.0 * g + ww, inner.y + g, ww, wh),
                    5.0,
                    &wp,
                    wp.sec,
                );
            }
            "tui-hacker" => {
                let bar_h = 11.0;
                canvas.rect(rect(area.x, area.y, w, bar_h), 0.0, wp.bar);
                canvas.rect(rect(area.x, area.y + bar_h, w, 1.0), 0.0, wp.pri);
                canvas.rect(rect(area.x + 5.0, area.y + 4.0, 26.0, 3.0), 0.0, wp.pri);
                canvas.rect(
                    rect(right(area) - 24.0, area.y + 4.0, 18.0, 3.0),
                    0.0,
                    wp.sec,
                );
                let g = 5.0;
                let wy = area.y + bar_h + g;
                let wh = (h - bar_h - 2.0 * g).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 0.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    0.0,
                    &wp,
                    wp.sec,
                );
            }
            "retro-90s" => {
                let win = rect(area.x + 14.0, area.y + 8.0, w * 0.62, h - 28.0);
                canvas.frame(win, Radii::uniform(0.0), wp.win, Some((wp.border, 1.5)));
                canvas.rect(
                    rect(win.x + 2.0, win.y + 2.0, win.width - 4.0, 10.0),
                    0.0,
                    wp.pri,
                );
                let win2 = rect(area.x + w * 0.34, area.y + 18.0, w * 0.58, h - 34.0);
                canvas.frame(win2, Radii::uniform(0.0), wp.win, Some((wp.border, 1.5)));
                canvas.rect(
                    rect(win2.x + 2.0, win2.y + 2.0, win2.width - 4.0, 10.0),
                    0.0,
                    wp.pri,
                );
                let tb_h = 13.0;
                canvas.rect(rect(area.x, bottom(area) - tb_h, w, tb_h), 0.0, wp.bar);
                canvas.rect(
                    rect(area.x, bottom(area) - tb_h, w, 1.0),
                    0.0,
                    hex_color(0xffffff),
                );
                canvas.frame(
                    rect(area.x + 3.0, bottom(area) - tb_h + 2.0, 26.0, tb_h - 4.0),
                    Radii::uniform(0.0),
                    wp.win,
                    Some((wp.border, 1.0)),
                );
            }
            "cinema-frame" => {
                canvas.rect(rect(area.x, area.y, w, 9.0), 0.0, wp.bar);
                canvas.rect(
                    rect(area.x + (w - 28.0) * 0.5, area.y + 3.0, 28.0, 3.0),
                    1.5,
                    wp.pri,
                );
                let pad_x = 18.0;
                let wy = area.y + 15.0;
                let wh = (h - 29.0).max(1.0);
                draw_window_stub(
                    canvas,
                    rect(area.x + pad_x, wy, (w - 2.0 * pad_x).max(1.0), wh),
                    4.0,
                    &wp,
                    wp.pri,
                );
                canvas.rect(rect(area.x, bottom(area) - 9.0, w, 9.0), 0.0, wp.bar);
            }
            _ => {
                let g = 6.0;
                let pod_h = 11.0;
                canvas.frame(
                    rect(area.x + g, area.y + 5.0, 34.0, pod_h),
                    Radii::uniform(5.5),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(rect(area.x + g + 5.0, area.y + 8.5, 10.0, 4.0), 2.0, wp.pri);
                let mid_w = 50.0;
                canvas.frame(
                    rect(area.x + (w - mid_w) * 0.5, area.y + 5.0, mid_w, pod_h),
                    Radii::uniform(5.5),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                canvas.rect(
                    rect(area.x + (w - 18.0) * 0.5, area.y + 8.5, 18.0, 4.0),
                    2.0,
                    wp.sec,
                );
                canvas.frame(
                    rect(right(area) - g - 34.0, area.y + 5.0, 34.0, pod_h),
                    Radii::uniform(5.5),
                    wp.bar,
                    Some((wp.border, 1.0)),
                );
                let wy = area.y + 21.0;
                let wh = (h - 33.0).max(1.0);
                let ww = ((w - 3.0 * g) * 0.5).max(1.0);
                draw_window_stub(canvas, rect(area.x + g, wy, ww, wh), 6.0, &wp, wp.pri);
                draw_window_stub(
                    canvas,
                    rect(area.x + 2.0 * g + ww, wy, ww, wh),
                    6.0,
                    &wp,
                    wp.sec,
                );
                canvas.rect(
                    rect(area.x + (w - 42.0) * 0.5, bottom(area) - 8.0, 42.0, 4.5),
                    2.25,
                    wp.bar,
                );
            }
        }
    });
}

pub fn render_theme_hub_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &ThemeHubState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let panel_w = px(880.0).min(1160.0);
    let panel_h = px(600.0).min(640.0);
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

            let mut right_edge = right(inner);
            let icon_btn = |canvas: &mut ControlCanvas<'_>,
                            edge: &mut f32,
                            id: &str,
                            glyph: &str,
                            variant: ButtonVariant| {
                let x = *edge - toolbar;
                draw.icon(
                    canvas,
                    id,
                    glyph,
                    rect(x, inner.y, toolbar, toolbar),
                    variant,
                    Style::FONT_SIZE_BODY,
                );
                *edge = x - gap;
            };
            icon_btn(canvas, &mut right_edge, "close", "x", ButtonVariant::Tonal);
            icon_btn(
                canvas,
                &mut right_edge,
                "hub-settings",
                "settings",
                ButtonVariant::Tonal,
            );
            icon_btn(
                canvas,
                &mut right_edge,
                "hub-wall",
                "photo",
                ButtonVariant::Tonal,
            );
            icon_btn(
                canvas,
                &mut right_edge,
                "hub-mode",
                if state.dark_mode { "sun" } else { "moon" },
                ButtonVariant::Tonal,
            );

            let tab_w = px(138.0);
            let palettes_x = right_edge - tab_w;
            let styles_x = palettes_x - gap - tab_w;
            let styles_lbl = format!("Styles ({})", state.presets.len());
            let palettes_lbl = format!("Palettes ({})", state.palettes.len());
            draw.button(
                canvas,
                Button {
                    leading: Some("layout"),
                    glyph_size: Some(px(14.0)),
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                    ..Button::new(
                        "hub-tab:styles",
                        &styles_lbl,
                        if state.tab == ThemeHubTab::Styles {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
                rect(styles_x, inner.y, tab_w, toolbar),
            );
            draw.button(
                canvas,
                Button {
                    leading: Some("palette"),
                    glyph_size: Some(px(14.0)),
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                    ..Button::new(
                        "hub-tab:palettes",
                        &palettes_lbl,
                        if state.tab == ThemeHubTab::Palettes {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
                rect(palettes_x, inner.y, tab_w, toolbar),
            );

            let title_w = (styles_x - inner.x - gap).max(1.0);
            draw.label(
                canvas,
                "Theme Hub",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(canvas, rect(inner.x, inner.y, title_w, toolbar));

            let sub_h = px(20.0);
            let sub_y = inner.y + toolbar + px(4.0);
            let mode_str = if state.dark_mode { "Dark" } else { "Light" };
            let subtitle = format!(
                "Active: {}   |   {} ({})",
                state.active_style, state.active_palette, mode_str
            );
            draw.label(
                canvas,
                &subtitle,
                Style::FONT_SIZE_CAPTION,
                500,
                ColorRole::OnSurfaceVariant,
            )
            .draw(canvas, rect(inner.x, sub_y, inner.width, sub_h));

            let search_h = px(Style::CONTROL_HEIGHT_SM);
            let search_y = sub_y + sub_h + px(6.0);
            draw.search_with_state(
                canvas,
                rect(inner.x, search_y, inner.width, search_h),
                state.input,
                state.query,
                state.cursor,
                "Filter styles or palettes...",
                true,
                !state.query.is_empty(),
                state.now_ms,
            );

            let footer_h = px(20.0);
            let body_y = search_y + search_h + gap;
            let body_h = (bottom(inner) - body_y - footer_h - px(6.0)).max(1.0);
            let body = rect(inner.x, body_y, inner.width, body_h);
            let col_gap = px(Style::SPACE_MD);
            let gutter = OverlayScrollbar::gutter(px(1.0));
            let grid_w = (body.width - gutter).max(1.0);
            let col_w = ((grid_w - col_gap) * 0.5).floor().max(1.0);
            let tab_opacity = (1.0 - state.tab_fade.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let draw_hub_tab = |canvas: &mut ControlCanvas<'_>| match state.tab {
                ThemeHubTab::Styles => {
                    let filtered = theme_hub_filtered_preset_indices(state.presets, state.query);
                    if filtered.is_empty() {
                        centered(draw.label(
                            canvas,
                            "No matching styles",
                            Style::FONT_SIZE_BODY,
                            400,
                            ColorRole::OnSurfaceVariant,
                        ))
                        .draw(canvas, body);
                        return;
                    }
                    let card_h = px(152.0);
                    let rows = filtered.len().div_ceil(2);
                    let extent = rows as f32 * card_h + rows.saturating_sub(1) as f32 * col_gap;
                    draw.scroll(
                        canvas,
                        "theme-hub-scrollbar",
                        body,
                        extent,
                        state.scroll_offset,
                        |canvas, offset| {
                            for (pos, &orig_idx) in filtered.iter().enumerate() {
                                let preset = &state.presets[orig_idx];
                                let row = pos / 2;
                                let col = pos % 2;
                                let cy = body.y + row as f32 * (card_h + col_gap) - offset;
                                if cy + card_h < body.y || cy > bottom(body) {
                                    continue;
                                }
                                let card = rect(
                                    body.x + col as f32 * (col_w + col_gap),
                                    cy,
                                    col_w,
                                    card_h,
                                );
                                let hit_id = format!("hub-style:{}", preset.id);
                                let ctrl = draw.input.control(&hit_id);
                                let is_selected = state.selected == Some(pos);
                                let border = if preset.active {
                                    Some((
                                        canvas.color(ColorRole::Primary),
                                        px(if is_selected { 2.5 } else { 2.0 }),
                                    ))
                                } else if is_selected {
                                    Some((canvas.color(ColorRole::Secondary), px(2.0)))
                                } else if ctrl.hovered || ctrl.pressed {
                                    Some((canvas.color(ColorRole::Hover), px(1.5)))
                                } else if style.runtime.card_borders {
                                    Some((canvas.color(ColorRole::OutlineVariant), px(1.0)))
                                } else {
                                    None
                                };
                                color_frame(
                                    canvas,
                                    card,
                                    Style::RADIUS_LG,
                                    if preset.active {
                                        ColorRole::SurfaceContainerHigh
                                    } else {
                                        ColorRole::SurfaceContainer
                                    },
                                    style.card_opacity,
                                    border,
                                );
                                let clip_y0 = card.y.max(body.y);
                                let clip_y1 = bottom(card).min(bottom(body));
                                if clip_y1 > clip_y0 {
                                    canvas.hit(
                                        &hit_id,
                                        rect(card.x, clip_y0, card.width, clip_y1 - clip_y0),
                                        ctrl,
                                    );
                                }
                                let ci = inset(card, px(12.0), px(10.0));
                                let head_h = px(24.0);
                                let badge_txt = if preset.active {
                                    "Active"
                                } else {
                                    preset.badge
                                };
                                let badge_w = if badge_txt.is_empty() { 0.0 } else { px(70.0) };
                                draw.label(
                                    canvas,
                                    preset.title,
                                    Style::FONT_SIZE_BODY,
                                    700,
                                    if preset.active {
                                        ColorRole::Primary
                                    } else {
                                        ColorRole::OnSurface
                                    },
                                )
                                .draw(
                                    canvas,
                                    rect(
                                        ci.x,
                                        ci.y,
                                        (ci.width
                                            - badge_w
                                            - if badge_w > 0.0 { gap } else { 0.0 })
                                        .max(1.0),
                                        head_h,
                                    ),
                                );
                                if !badge_txt.is_empty() {
                                    let b_rect = rect(
                                        right(ci) - badge_w,
                                        ci.y + px(1.0),
                                        badge_w,
                                        head_h - px(2.0),
                                    );
                                    canvas.rect(
                                        b_rect,
                                        canvas.theme.radius(Style::RADIUS_MD),
                                        canvas.color(if preset.active {
                                            ColorRole::Primary
                                        } else {
                                            ColorRole::SurfaceContainerHigh
                                        }),
                                    );
                                    centered(draw.label(
                                        canvas,
                                        badge_txt,
                                        Style::FONT_SIZE_MINI,
                                        700,
                                        if preset.active {
                                            ColorRole::OnPrimary
                                        } else {
                                            ColorRole::OnSurfaceVariant
                                        },
                                    ))
                                    .draw(canvas, b_rect);
                                }
                                let wire_y = ci.y + head_h + px(6.0);
                                let cap_h = px(18.0);
                                let wire_h = (bottom(ci) - wire_y - cap_h - px(6.0)).max(24.0);
                                draw_preset_wireframe(
                                    canvas,
                                    rect(ci.x, wire_y, ci.width, wire_h),
                                    preset.id,
                                );
                                let cap = format!("{}  |  {}", preset.category, preset.summary);
                                draw.label(
                                    canvas,
                                    &cap,
                                    Style::FONT_SIZE_MINI,
                                    500,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .draw(canvas, rect(ci.x, bottom(ci) - cap_h, ci.width, cap_h));
                            }
                        },
                    );
                }
                ThemeHubTab::Palettes => {
                    let filtered = theme_hub_filtered_palette_indices(state.palettes, state.query);
                    if filtered.is_empty() {
                        centered(draw.label(
                            canvas,
                            "No matching palettes",
                            Style::FONT_SIZE_BODY,
                            400,
                            ColorRole::OnSurfaceVariant,
                        ))
                        .draw(canvas, body);
                        return;
                    }
                    let card_h = px(86.0);
                    let row_gap = px(10.0);
                    let rows = filtered.len().div_ceil(2);
                    let extent = rows as f32 * card_h + rows.saturating_sub(1) as f32 * row_gap;
                    draw.scroll(
                        canvas,
                        "theme-hub-scrollbar",
                        body,
                        extent,
                        state.scroll_offset,
                        |canvas, offset| {
                            for (pos, &orig_idx) in filtered.iter().enumerate() {
                                let pal = &state.palettes[orig_idx];
                                let row = pos / 2;
                                let col = pos % 2;
                                let cy = body.y + row as f32 * (card_h + row_gap) - offset;
                                if cy + card_h < body.y || cy > bottom(body) {
                                    continue;
                                }
                                let card = rect(
                                    body.x + col as f32 * (col_w + col_gap),
                                    cy,
                                    col_w,
                                    card_h,
                                );
                                let hit_id = format!("hub-palette:{}", pal.id);
                                let ctrl = draw.input.control(&hit_id);
                                let is_selected = state.selected == Some(pos);
                                let border = if pal.active {
                                    Some((
                                        canvas.color(ColorRole::Primary),
                                        px(if is_selected { 2.5 } else { 2.0 }),
                                    ))
                                } else if is_selected {
                                    Some((canvas.color(ColorRole::Secondary), px(2.0)))
                                } else if ctrl.hovered || ctrl.pressed {
                                    Some((canvas.color(ColorRole::Hover), px(1.5)))
                                } else if style.runtime.card_borders {
                                    Some((canvas.color(ColorRole::OutlineVariant), px(1.0)))
                                } else {
                                    None
                                };
                                color_frame(
                                    canvas,
                                    card,
                                    Style::RADIUS_LG,
                                    if pal.active {
                                        ColorRole::SurfaceContainerHigh
                                    } else {
                                        ColorRole::SurfaceContainer
                                    },
                                    style.card_opacity,
                                    border,
                                );
                                let clip_y0 = card.y.max(body.y);
                                let clip_y1 = bottom(card).min(bottom(body));
                                if clip_y1 > clip_y0 {
                                    canvas.hit(
                                        &hit_id,
                                        rect(card.x, clip_y0, card.width, clip_y1 - clip_y0),
                                        ctrl,
                                    );
                                }
                                let ci = inset(card, px(12.0), px(10.0));
                                let head_h = px(24.0);
                                let tag = if pal.active { "Active" } else { pal.kind };
                                let tag_w = px(74.0);
                                draw.label(
                                    canvas,
                                    pal.name,
                                    Style::FONT_SIZE_BODY,
                                    700,
                                    if pal.active {
                                        ColorRole::Primary
                                    } else {
                                        ColorRole::OnSurface
                                    },
                                )
                                .draw(
                                    canvas,
                                    rect(ci.x, ci.y, (ci.width - tag_w - gap).max(1.0), head_h),
                                );
                                let tag_rect = rect(
                                    right(ci) - tag_w,
                                    ci.y + px(1.0),
                                    tag_w,
                                    head_h - px(2.0),
                                );
                                canvas.rect(
                                    tag_rect,
                                    canvas.theme.radius(Style::RADIUS_MD),
                                    canvas.color(if pal.active {
                                        ColorRole::Primary
                                    } else {
                                        ColorRole::SurfaceContainerHigh
                                    }),
                                );
                                centered(draw.label(
                                    canvas,
                                    tag,
                                    Style::FONT_SIZE_MINI,
                                    700,
                                    if pal.active {
                                        ColorRole::OnPrimary
                                    } else {
                                        ColorRole::OnSurfaceVariant
                                    },
                                ))
                                .draw(canvas, tag_rect);

                                let sw_gap = px(6.0);
                                let sw_y = ci.y + head_h + px(8.0);
                                let sw_h = (bottom(ci) - sw_y).max(16.0);
                                let sw_w = ((ci.width - 5.0 * sw_gap) / 6.0).max(8.0);
                                let sw_border =
                                    canvas.color(ColorRole::OutlineVariant).multiply_alpha(0.65);
                                for (s_idx, rgb) in pal.colors.iter().enumerate() {
                                    canvas.frame(
                                        rect(
                                            ci.x + s_idx as f32 * (sw_w + sw_gap),
                                            sw_y,
                                            sw_w,
                                            sw_h,
                                        ),
                                        Radii::uniform(px(6.0)),
                                        color_rgb(*rgb),
                                        Some((sw_border, 1.0)),
                                    );
                                }
                            }
                        },
                    );
                }
            };
            if tab_opacity < 0.999 || state.tab_offset_x.abs() > 0.01 {
                canvas.clipped(body, 0.0, |canvas| {
                    canvas.opacity(tab_opacity, |canvas| {
                        canvas.translated(state.tab_offset_x, 0.0, draw_hub_tab);
                    });
                });
            } else {
                draw_hub_tab(canvas);
            }

            draw.label(
                canvas,
                "Type to filter  |  Arrows + Enter apply  |  Tab switch  |  Ctrl+D mode  |  Esc close",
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
    fn theme_hub_panel_clamps_within_1366x768_at_high_ui_scale() {
        let palette = Palette::dark_default();
        let base_style = ExtraStyle::default();
        let (base_scene, _) =
            render_theme_hub_parity(&palette, &base_style, &ThemeHubState::default());
        assert_eq!(base_scene.width, 908);
        assert_eq!(base_scene.height, 630);

        for ui_scale in [1.25_f32, 1.5_f32, 2.0_f32] {
            let style = ExtraStyle {
                ui_scale,
                ..ExtraStyle::default()
            };
            let (scene, _) = render_theme_hub_parity(&palette, &style, &ThemeHubState::default());
            assert!(scene.width <= 1366);
            assert!(scene.height <= 768);
        }
    }

    #[test]
    fn theme_hub_filter_and_card_hits_clip_within_body() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();
        let presets = [
            ThemeHubPreset {
                id: "swiss-grid",
                title: "Swiss Grid",
                category: "Angular",
                summary: "Paper light",
                badge: "Palette",
                active: false,
            },
            ThemeHubPreset {
                id: "glass-studio",
                title: "Glass Studio",
                category: "Modern",
                summary: "Frosted bar",
                badge: "",
                active: true,
            },
            ThemeHubPreset {
                id: "tui-hacker",
                title: "TUI / Hacker",
                category: "Retro",
                summary: "CRT terminal",
                badge: "Palette",
                active: false,
            },
        ];
        let (scene, hits) = render_theme_hub_parity(
            &palette,
            &style,
            &ThemeHubState {
                tab: ThemeHubTab::Styles,
                presets: &presets,
                query: "glass",
                selected: Some(0),
                ..ThemeHubState::default()
            },
        );
        assert!(hits.iter().any(|h| h.id == "filter/clear"));
        assert!(hits.iter().any(|h| h.id == "hub-style:glass-studio"));
        assert!(!hits.iter().any(|h| h.id == "hub-style:swiss-grid"));
        for hit in &hits {
            assert!(
                hit.rect.x >= 0.0
                    && hit.rect.y >= 0.0
                    && hit.rect.x + hit.rect.width <= scene.width as f32 + 1.0
                    && hit.rect.y + hit.rect.height <= scene.height as f32 + 1.0
            );
        }
        let (_, empty_hits) = render_theme_hub_parity(
            &palette,
            &style,
            &ThemeHubState {
                tab: ThemeHubTab::Styles,
                presets: &presets,
                query: "zzz-nonexistent",
                ..ThemeHubState::default()
            },
        );
        assert!(!empty_hits.iter().any(|h| h.id.starts_with("hub-style:")));
    }
}
