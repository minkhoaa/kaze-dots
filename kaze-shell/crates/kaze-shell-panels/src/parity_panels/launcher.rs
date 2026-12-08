use std::path::PathBuf;

use kaze_launcher::launcher_provider::LauncherResult;
use kaze_render::core::styles::{ImageFitMode, Radii};
use kaze_render::scene::graph::TextWrap;
use kaze_render::{load_icon_texture_async, load_scaled_image_texture, with_exact_text, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, Image, TextInput, TextInputStyle,
};
use kaze_ui::kit_layout::{OverlayScrollbar, Style};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

use super::{
    bottom, centered, centered_label, foreground, inset, rect, render_panel, right, Painter,
    PanelInteraction, PanelRenderStyle,
};

const COMPACT_ICON: f32 = 28.0;
const RICH_ICON: f32 = 40.0;
const GRID_COLUMNS: usize = 5;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SearchPosition {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LauncherLayout {
    #[default]
    Simple,
    Rich,
    Grid,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LauncherContextMenu<'a> {
    pub index: usize,
    pub title: &'a str,
    pub pinned: bool,
    pub actions: &'a [(&'a str, &'a str)],
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub anchor_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LauncherProviderOverviewItem<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub prefix: &'a str,
    pub description: &'a str,
    pub glyph: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LauncherLayoutMetrics {
    pub cols: usize,
    pub row_height: f32,
    pub stride: f32,
    pub visible_rows: usize,
    pub list_viewport: Rect,
    pub content_extent: f32,
}

#[derive(Clone, Debug)]
pub struct LauncherRenderConfig {
    pub compact: bool,
    pub search_position: SearchPosition,
    pub layout: LauncherLayout,
    pub width: f32,
    pub height: f32,
    pub shadow_enabled: bool,
    pub border_width: f32,
    pub show_session_button: bool,
    pub show_settings_button: bool,
    pub show_sort_button: bool,
    pub categories: Vec<String>,
    pub avatar_path: Option<PathBuf>,
    pub style: PanelRenderStyle,
}

impl Default for LauncherRenderConfig {
    fn default() -> Self {
        Self {
            compact: true,
            search_position: SearchPosition::Top,
            layout: LauncherLayout::Simple,
            width: 560.0,
            height: 500.0,
            shadow_enabled: true,
            border_width: 1.5,
            show_session_button: false,
            show_settings_button: false,
            show_sort_button: true,
            categories: Vec::new(),
            avatar_path: None,
            style: PanelRenderStyle::default(),
        }
    }
}

impl LauncherRenderConfig {
    pub fn browser() -> Self {
        Self {
            compact: false,
            search_position: SearchPosition::Bottom,
            layout: LauncherLayout::Rich,
            show_session_button: true,
            show_settings_button: true,
            ..Self::default()
        }
    }

    pub fn content_bounds(&self) -> Rect {
        self.style
            .popup(self.width, self.height, self.shadow_enabled)
            .input_rect()
    }
}

#[derive(Debug)]
pub struct LauncherRenderState<'a> {
    pub input: Option<&'a TextInput>,
    pub query: &'a str,
    pub placeholder: &'a str,
    pub results: &'a [LauncherResult],
    pub selected: Option<usize>,
    pub selection_glide: Option<f32>,
    pub scroll_offset: f32,
    pub section: usize,
    pub category: usize,
    pub sort_by_usage: bool,
    pub session_active: bool,
    pub search_focused: bool,
    pub ignore_mouse: bool,
    pub now_ms: u64,
    pub context_menu: Option<LauncherContextMenu<'a>>,
    pub popup_progress: Option<f32>,
    pub providers_overview: &'a [LauncherProviderOverviewItem<'a>],
    pub drag_source_index: Option<usize>,
    pub reorder_target: Option<usize>,
    pub interaction: PanelInteraction<'a>,
}

impl Default for LauncherRenderState<'_> {
    fn default() -> Self {
        Self {
            input: None,
            query: "",
            placeholder: "Search applications...",
            results: &[],
            selected: Some(0),
            selection_glide: None,
            scroll_offset: 0.0,
            section: 0,
            category: 0,
            sort_by_usage: false,
            session_active: false,
            search_focused: true,
            ignore_mouse: false,
            now_ms: 750,
            context_menu: None,
            popup_progress: None,
            providers_overview: &[],
            drag_source_index: None,
            reorder_target: None,
            interaction: PanelInteraction::default(),
        }
    }
}

pub fn launcher_layout_metrics(
    config: &LauncherRenderConfig,
    section: usize,
    result_count: usize,
) -> LauncherLayoutMetrics {
    let painter = Painter {
        style: &config.style,
        interaction: PanelInteraction::default(),
    };
    let panel = config.content_bounds();
    let area = inset(
        panel,
        painter.px(Style::PANEL_PADDING),
        painter.px(Style::PANEL_PADDING),
    );
    let browser = config.layout != LauncherLayout::Simple;
    let search_card = browser || config.show_session_button;
    let gap = painter.px(Style::SPACE_SM);
    let search_height = painter.px(if search_card {
        Style::CONTROL_HEIGHT_LG + 2.0 * Style::CARD_PADDING
    } else {
        Style::CONTROL_HEIGHT
    });
    let top = config.search_position == SearchPosition::Top;
    let search = rect(
        area.x,
        if top {
            area.y
        } else {
            bottom(area) - search_height
        },
        area.width,
        search_height,
    );
    let mut list = rect(
        area.x,
        if top { bottom(search) + gap } else { area.y },
        area.width,
        area.height - search_height - gap,
    );
    if browser || config.show_settings_button {
        let height = painter.px(Style::CONTROL_HEIGHT_SM);
        list.y += height + gap;
        list.height = (list.height - height - gap).max(0.0);
    }
    if browser && section == 1 && !config.categories.is_empty() {
        let height = painter.px(Style::CONTROL_HEIGHT_SM);
        list.y += height + gap;
        list.height = (list.height - height - gap).max(0.0);
    }
    let palette = Palette::dark_default();
    let theme = config.style.theme();
    let scale = if config.style.buffer_scale.is_finite() && config.style.buffer_scale > 0.0 {
        config.style.buffer_scale
    } else {
        1.0
    };
    let (row_height, stride, cols) = with_exact_text(|text| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, &palette, theme, text);
        canvas.text_scale = scale;
        compute_row_metrics(&mut canvas, painter, config)
    });
    let rows = result_count.div_ceil(cols);
    let content_extent =
        (stride * rows as f32 - if rows > 0 { stride - row_height } else { 0.0 }).max(0.0);
    let visible_rows = if stride > 0.0 {
        ((list.height + (stride - row_height)) / stride)
            .floor()
            .max(1.0) as usize
    } else {
        1
    };
    LauncherLayoutMetrics {
        cols,
        row_height,
        stride,
        visible_rows,
        list_viewport: list,
        content_extent,
    }
}

fn compute_row_metrics(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
) -> (f32, f32, usize) {
    let grid = config.layout == LauncherLayout::Grid;
    let icon = painter.px(if config.compact {
        COMPACT_ICON
    } else {
        RICH_ICON
    });
    let space = painter.px(Style::SPACE_XS);
    let gap = painter.px(Style::SPACE_SM);
    let cols = if grid { GRID_COLUMNS } else { 1 };
    let title_height = painter
        .label(
            canvas,
            "H",
            Style::FONT_SIZE_BODY,
            600,
            ColorRole::OnSurface,
        )
        .measure(canvas, None)
        .height
        .max(1.0);
    let caption_height = painter
        .label(
            canvas,
            "H",
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurface,
        )
        .measure(canvas, None)
        .height;
    let text_height = if config.compact {
        title_height
    } else {
        title_height + caption_height
    };
    let height = if grid {
        (2.0 * gap + icon + space + 2.0 * caption_height).ceil()
    } else {
        (icon.max(text_height) + if config.compact { space } else { 2.0 * space }).ceil()
    };
    let row_gap = if grid { gap } else { space };
    (height, height + row_gap, cols)
}

pub fn render_launcher(
    config: &LauncherRenderConfig,
    state: &LauncherRenderState<'_>,
    palette: &Palette,
) -> (Scene, Vec<HitRegion>) {
    let painter = Painter {
        style: &config.style,
        interaction: state.interaction,
    };
    let popup = config
        .style
        .popup(config.width, config.height, config.shadow_enabled);
    render_panel(
        popup,
        &config.style,
        config.border_width,
        palette,
        |canvas, panel| {
            let area = inset(
                panel,
                painter.px(Style::PANEL_PADDING),
                painter.px(Style::PANEL_PADDING),
            );
            let browser = config.layout != LauncherLayout::Simple;
            let search_card = browser || config.show_session_button;
            let gap = painter.px(Style::SPACE_SM);
            let search_height = painter.px(if search_card {
                Style::CONTROL_HEIGHT_LG + 2.0 * Style::CARD_PADDING
            } else {
                Style::CONTROL_HEIGHT
            });
            let top = config.search_position == SearchPosition::Top;
            let search = rect(
                area.x,
                if top {
                    area.y
                } else {
                    bottom(area) - search_height
                },
                area.width,
                search_height,
            );
            let mut list = rect(
                area.x,
                if top { bottom(search) + gap } else { area.y },
                area.width,
                area.height - search_height - gap,
            );
            if browser || config.show_settings_button {
                let height = painter.px(Style::CONTROL_HEIGHT_SM);
                navigation(
                    canvas,
                    painter,
                    config,
                    state,
                    rect(list.x, list.y, list.width, height),
                );
                list.y += height + gap;
                list.height = (list.height - height - gap).max(0.0);
            }
            if browser && state.section == 1 && !config.categories.is_empty() {
                let height = painter.px(Style::CONTROL_HEIGHT_SM);
                let categories: Vec<_> = config.categories.iter().map(String::as_str).collect();
                painter.segments(
                    canvas,
                    "category",
                    rect(list.x, list.y, list.width, height),
                    &categories,
                    state.category,
                    true,
                );
                list.y += height + gap;
                list.height = (list.height - height - gap).max(0.0);
            }
            if browser && state.section == 2 && !state.providers_overview.is_empty() {
                providers_overview_list(canvas, painter, state, list);
            } else {
                results(canvas, painter, config, state, list);
            }
            search_bar(canvas, painter, config, state, search, search_card);
            if let Some(menu) = &state.context_menu {
                let p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
                if p < 0.999 {
                    let alpha = kaze_render::animation::Easing::EmphasizedDecel
                        .sample((p * 1.3).clamp(0.0, 1.0));
                    canvas.opacity(alpha, |canvas| {
                        canvas.translated(0.0, -12.0 * (1.0 - p), |canvas| {
                            draw_context_menu(canvas, painter, panel, menu);
                        });
                    });
                } else {
                    draw_context_menu(canvas, painter, panel, menu);
                }
            }
        },
    )
}

fn navigation(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
    state: &LauncherRenderState<'_>,
    area: Rect,
) {
    let browser = config.layout != LauncherLayout::Simple;
    let mut x = right(area);
    let size = area.height;
    for (show, id, glyph, active) in [
        (config.show_settings_button, "settings", "settings", false),
        (
            browser,
            "mode",
            if config.layout == LauncherLayout::Grid {
                "layout-grid"
            } else {
                "list"
            },
            config.layout == LauncherLayout::Grid,
        ),
        (
            browser && config.show_sort_button,
            "sort",
            if state.sort_by_usage {
                "sort-ascending-letters"
            } else {
                "sort-descending-small-big"
            },
            state.sort_by_usage,
        ),
    ] {
        if show {
            x -= size;
            painter.icon(
                canvas,
                id,
                glyph,
                rect(x, area.y, size, size),
                if active {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Ghost
                },
            );
            x -= painter.px(Style::SPACE_XS);
        }
    }
    if browser {
        painter.segments(
            canvas,
            "seg",
            rect(
                area.x,
                area.y,
                x - area.x - painter.px(Style::SPACE_XS),
                size,
            ),
            &["All", "Categories", "Providers"],
            state.section,
            true,
        );
    }
}

fn search_bar(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
    state: &LauncherRenderState<'_>,
    search: Rect,
    card: bool,
) {
    let mut field = search;
    if card {
        painter.card(canvas, search);
        let padding = painter.px(Style::CARD_PADDING).round();
        let gap = painter.px(Style::SPACE_SM).round();
        let inner = inset(search, padding, padding);
        let side = inner.height;
        let avatar = rect(inner.x, inner.y, side, side);
        if let Some(texture) = config.avatar_path.as_deref().and_then(|path| {
            load_scaled_image_texture(path.to_str()?, side.ceil() as u32, side.ceil() as u32)
        }) {
            let mut image = Image::new(&texture, ImageFitMode::Cover);
            image.style.radius = side * 0.5;
            image.draw(canvas, avatar);
        } else {
            canvas.glyph(
                avatar,
                "user-circle",
                painter.px(Style::CONTROL_HEIGHT),
                canvas.color(ColorRole::OnSurfaceVariant),
            );
        }
        let reserve = if config.show_session_button {
            painter.icon(
                canvas,
                "power",
                "power",
                rect(right(inner) - side, inner.y, side, side),
                if state.session_active {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Tonal
                },
            );
            side + gap
        } else {
            0.0
        };
        let height = painter.px(Style::CONTROL_HEIGHT);
        field = rect(
            right(avatar) + gap,
            inner.y + ((side - height) * 0.5).floor(),
            inner.width - side - gap - reserve,
            height,
        );
    }
    let mut input = state
        .input
        .cloned()
        .unwrap_or_else(|| TextInput::new(state.query));
    if state.input.is_none() {
        input.read_only = input.value().is_empty();
    }
    if input.placeholder.is_empty() {
        input.placeholder = state.placeholder.to_owned();
    }
    let mut search_state = state.interaction.state("search");
    search_state.focused |= state.search_focused;
    let hit_start = canvas.hits.len();
    input.draw(
        canvas,
        "search",
        field,
        TextInputStyle {
            font_family: &painter.style.font_family,
            clear_button: true,
            clear_hovered: state.interaction.hovered == Some("search:clear"),
            surface_role: if card {
                ColorRole::SurfaceContainer
            } else {
                ColorRole::Surface
            },
            surface_opacity: painter.style.card_opacity,
            ..TextInputStyle::default()
        },
        search_state,
        state.now_ms,
    );
    for hit in &mut canvas.hits[hit_start..] {
        if hit.id == "search/clear" {
            hit.id = "search:clear".into();
        }
    }
}

fn results(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
    state: &LauncherRenderState<'_>,
    area: Rect,
) {
    let grid = config.layout == LauncherLayout::Grid;
    let icon = painter.px(if config.compact {
        COMPACT_ICON
    } else {
        RICH_ICON
    });
    let space = painter.px(Style::SPACE_XS);
    let gap = painter.px(Style::SPACE_SM);
    let (height, stride, cols) = compute_row_metrics(canvas, painter, config);
    let row_gap = stride - height;
    let rows = state.results.len().div_ceil(cols);
    let title_height = painter
        .label(
            canvas,
            "H",
            Style::FONT_SIZE_BODY,
            600,
            ColorRole::OnSurface,
        )
        .measure(canvas, None)
        .height
        .max(1.0);
    let caption_height = painter
        .label(
            canvas,
            "H",
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurface,
        )
        .measure(canvas, None)
        .height;
    let text_height = if config.compact {
        title_height
    } else {
        title_height + caption_height
    };
    let extent = stride * rows as f32 - if rows > 0 { row_gap } else { 0.0 };
    let gutter = if extent > area.height {
        OverlayScrollbar::gutter(painter.style.scale())
    } else {
        0.0
    };
    let bounds = rect(
        area.x + if canvas.rtl { gutter } else { 0.0 },
        area.y,
        area.width - gutter,
        area.height,
    );
    let width = ((bounds.width - gap * (cols - 1) as f32) / cols as f32).max(0.0);
    painter.scroll(
        canvas,
        "scrollbar",
        area,
        extent,
        state.scroll_offset,
        |canvas, offset| {
            let glide_active = cols == 1 && state.selection_glide.is_some();
            if let Some(glide_row) = state.selection_glide.filter(|_| cols == 1) {
                let tile = rect(
                    bounds.x,
                    bounds.y + glide_row * stride - offset,
                    width,
                    height,
                );
                canvas.rect(
                    tile,
                    canvas.theme.radius(Style::RADIUS_MD),
                    canvas.color(ColorRole::Primary),
                );
            }
            let first = (offset / stride).floor() as usize;
            let end = ((offset + area.height) / stride).ceil() as usize;
            for row in first..end.min(rows) {
                for col in 0..cols {
                    let index = row * cols + col;
                    let Some(item) = state.results.get(index) else {
                        break;
                    };
                    let column = if canvas.rtl { cols - 1 - col } else { col };
                    let x = bounds.x + (column as f32 * (width + gap)).round();
                    let tile = rect(x, bounds.y + row as f32 * stride - offset, width, height);
                    let id = format!("result:{index}");
                    let interaction = painter.interaction.state(&id);
                    let selected = state.selected == Some(index);
                    let hovered =
                        !state.ignore_mouse && (interaction.hovered || interaction.pressed);
                    let drag_active = state.drag_source_index.is_some();
                    let dragging_this = state.drag_source_index == Some(index);
                    let (fill, role) = foreground(canvas, selected, hovered);
                    let draw_tile = |canvas: &mut ControlCanvas<'_>| {
                        if let Some(fill) = fill.filter(|_| !(selected && glide_active)) {
                            canvas.rect(tile, canvas.theme.radius(Style::RADIUS_MD), fill);
                        }
                        canvas.hit(&id, tile, interaction);
                        canvas.clipped(tile, 0.0, |canvas| {
                            if grid {
                                let art =
                                    rect(centered(tile, icon, icon).x, tile.y + gap, icon, icon);
                                draw_icon(canvas, item, art, role);
                                if item.pinned {
                                    let pin_s = painter.px(Style::FONT_SIZE_MINI);
                                    canvas.glyph(
                                        rect(
                                            right(tile) - pin_s - space,
                                            tile.y + space,
                                            pin_s,
                                            pin_s,
                                        ),
                                        "pin",
                                        pin_s,
                                        canvas.color(role),
                                    );
                                }
                                centered_label(painter.label(
                                    canvas,
                                    &item.title,
                                    Style::FONT_SIZE_CAPTION,
                                    400,
                                    role,
                                ))
                                .multiline(TextWrap::WordOrGlyph, 2, true)
                                .draw(
                                    canvas,
                                    rect(
                                        tile.x + gap,
                                        bottom(art) + space,
                                        tile.width - 2.0 * gap,
                                        2.0 * caption_height,
                                    ),
                                );
                            } else {
                                let inner = inset(tile, gap, 0.0);
                                let icon_gap = if config.compact {
                                    gap
                                } else {
                                    painter.px(Style::SPACE_MD)
                                };
                                let x = if canvas.rtl {
                                    right(inner) - icon
                                } else {
                                    inner.x
                                };
                                let art = rect(x, centered(inner, icon, icon).y, icon, icon);
                                draw_icon(canvas, item, art, role);
                                let has_subtitle = !config.compact && !item.subtitle.is_empty();
                                let stack = centered(
                                    inner,
                                    inner.width,
                                    if has_subtitle {
                                        text_height
                                    } else {
                                        title_height
                                    },
                                );
                                let pin_s = if item.pinned {
                                    painter.px(Style::BASE_GLYPH_SIZE)
                                } else {
                                    0.0
                                };
                                let badge_text = if !item.badge.is_empty() {
                                    item.badge.as_str()
                                } else if !config.compact && !item.origin.is_empty() {
                                    item.origin.as_str()
                                } else {
                                    ""
                                };
                                let badge_w = if badge_text.is_empty() {
                                    0.0
                                } else {
                                    painter
                                        .label(canvas, badge_text, Style::FONT_SIZE_MINI, 500, role)
                                        .measure(canvas, None)
                                        .width
                                        + gap * 1.5
                                };
                                let shortcut_text = if index < 9 && inner.width >= painter.px(240.0)
                                {
                                    Some(format!("^{}", index + 1))
                                } else {
                                    None
                                };
                                let shortcut_w = shortcut_text.as_deref().map_or(0.0, |txt| {
                                    painter
                                        .label(canvas, txt, Style::FONT_SIZE_MINI, 500, role)
                                        .measure(canvas, None)
                                        .width
                                        + space
                                });
                                let trailing = shortcut_w
                                    + if shortcut_w > 0.0 { space } else { 0.0 }
                                    + pin_s
                                    + if pin_s > 0.0 { space } else { 0.0 }
                                    + badge_w
                                    + if badge_w > 0.0 { space } else { 0.0 };
                                let width = (inner.width - icon - icon_gap - trailing).max(0.0);
                                let x = if canvas.rtl {
                                    inner.x + trailing
                                } else {
                                    right(art) + icon_gap
                                };
                                let mut title = painter.label(
                                    canvas,
                                    &item.title,
                                    Style::FONT_SIZE_BODY,
                                    if selected { 700 } else { 600 },
                                    role,
                                );
                                title.ellipsis = true;
                                title.draw(canvas, rect(x, stack.y, width, title_height));
                                if has_subtitle {
                                    let mut subtitle = painter.label(
                                        canvas,
                                        &item.subtitle,
                                        Style::FONT_SIZE_CAPTION,
                                        400,
                                        ColorRole::OnSurfaceVariant,
                                    );
                                    if fill.is_some() {
                                        subtitle.color =
                                            Some(canvas.color(role).multiply_alpha(0.7));
                                    }
                                    subtitle.ellipsis = true;
                                    subtitle.draw(
                                        canvas,
                                        rect(x, stack.y + title_height, width, caption_height),
                                    );
                                }
                                let mut tx = right(inner);
                                if let Some(ref txt) = shortcut_text {
                                    tx -= shortcut_w;
                                    let mut hint = painter.label(
                                        canvas,
                                        txt,
                                        Style::FONT_SIZE_MINI,
                                        500,
                                        ColorRole::OnSurfaceVariant,
                                    );
                                    hint.color = Some(if selected {
                                        canvas.color(role).multiply_alpha(0.72)
                                    } else {
                                        canvas
                                            .color(ColorRole::OnSurfaceVariant)
                                            .multiply_alpha(0.65)
                                    });
                                    centered_label(hint)
                                        .draw(canvas, rect(tx, inner.y, shortcut_w, inner.height));
                                    tx -= space;
                                }
                                if item.pinned {
                                    tx -= pin_s;
                                    canvas.glyph(
                                        rect(tx, inner.y, pin_s, inner.height),
                                        "pin",
                                        pin_s,
                                        canvas.color(role),
                                    );
                                    let drag_id = format!("pinned-drag:{index}");
                                    let drag_x = (tx - space).max(tile.x);
                                    let drag_w = (pin_s + 2.0 * space).min(right(tile) - drag_x);
                                    if !drag_active {
                                        canvas.hit(
                                            &drag_id,
                                            rect(drag_x, tile.y, drag_w, tile.height),
                                            painter.interaction.state(&drag_id),
                                        );
                                    }
                                    tx -= space;
                                }
                                if !badge_text.is_empty() {
                                    tx -= badge_w;
                                    let bh = painter.px(Style::FONT_SIZE_MINI + Style::SPACE_SM);
                                    let pill =
                                        rect(tx, inner.y + (inner.height - bh) * 0.5, badge_w, bh);
                                    canvas.rect(
                                        pill,
                                        bh * 0.5,
                                        canvas.color(ColorRole::SurfaceContainerHigh),
                                    );
                                    centered_label(painter.label(
                                        canvas,
                                        badge_text,
                                        Style::FONT_SIZE_MINI,
                                        500,
                                        ColorRole::OnSurfaceVariant,
                                    ))
                                    .draw(canvas, pill);
                                }
                            }
                        });
                        if grid && item.pinned && !drag_active {
                            let pin_s = painter.px(Style::FONT_SIZE_MINI);
                            let pin_hit = (pin_s + 2.0 * space).min(tile.width).min(tile.height);
                            let drag_id = format!("pinned-drag:{index}");
                            canvas.hit(
                                &drag_id,
                                rect(right(tile) - pin_hit, tile.y, pin_hit, pin_hit),
                                painter.interaction.state(&drag_id),
                            );
                        }
                        if item.pinned && drag_active {
                            let drop_id = format!("pinned-drop:{index}");
                            canvas.hit(&drop_id, tile, painter.interaction.state(&drop_id));
                        }
                    };
                    if dragging_this {
                        canvas.opacity(0.45, draw_tile);
                    } else {
                        draw_tile(canvas);
                    }
                    if let (Some(src), Some(target)) =
                        (state.drag_source_index, state.reorder_target)
                    {
                        if item.pinned && src != index {
                            let bar = painter.px(2.5).max(2.0);
                            let is_leading = target == index && target < src;
                            let is_trailing = (target == index && target > src)
                                || (target > index
                                    && state.results.get(index + 1).is_none_or(|n| !n.pinned));
                            if is_leading || is_trailing {
                                let indicator = if grid {
                                    let trailing_x =
                                        if is_trailing { !canvas.rtl } else { canvas.rtl };
                                    let bx = if trailing_x {
                                        right(tile) - bar
                                    } else {
                                        tile.x
                                    };
                                    rect(bx, tile.y, bar, tile.height)
                                } else {
                                    let by = if is_trailing {
                                        bottom(tile) - bar
                                    } else {
                                        tile.y
                                    };
                                    rect(tile.x, by, tile.width, bar)
                                };
                                canvas.rect(indicator, bar * 0.5, canvas.color(ColorRole::Primary));
                            }
                        }
                    }
                }
            }
        },
    );
}

fn providers_overview_list(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &LauncherRenderState<'_>,
    area: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_SM);
    let row_h = painter.px(Style::CONTROL_HEIGHT_LG + Style::SPACE_SM);
    let extent = (row_h + gap) * state.providers_overview.len() as f32
        - if state.providers_overview.is_empty() {
            0.0
        } else {
            gap
        };
    painter.scroll(
        canvas,
        "scrollbar",
        area,
        extent.max(0.0),
        state.scroll_offset,
        |canvas, offset| {
            for (idx, item) in state.providers_overview.iter().enumerate() {
                let y = area.y + idx as f32 * (row_h + gap) - offset;
                if y + row_h <= area.y || y >= bottom(area) {
                    continue;
                }
                let row = rect(area.x, y, area.width, row_h);
                let id = format!("provider:{}", item.id);
                let control = painter.interaction.state(&id);
                let selected = state.selected == Some(idx);
                let hovered = !state.ignore_mouse && (control.hovered || control.pressed);
                let (fill, role) = foreground(canvas, selected, hovered);
                if let Some(fill) = fill {
                    canvas.rect(row, canvas.theme.radius(Style::RADIUS_MD), fill);
                } else {
                    painter.card(canvas, row);
                }
                canvas.hit(&id, row, control);
                let inner = inset(row, pad, painter.px(Style::SPACE_XS));
                let icon_s = painter.px(Style::BASE_GLYPH_SIZE * 1.25);
                canvas.glyph(
                    rect(inner.x, inner.y, icon_s, inner.height),
                    if item.glyph.is_empty() {
                        "puzzle"
                    } else {
                        item.glyph
                    },
                    icon_s,
                    canvas.color(role),
                );
                let prefix_w = if item.prefix.is_empty() {
                    0.0
                } else {
                    painter
                        .label(canvas, item.prefix, Style::FONT_SIZE_CAPTION, 700, role)
                        .measure(canvas, None)
                        .width
                        + 2.0 * painter.px(Style::SPACE_SM)
                };
                let text_x = inner.x + icon_s + pad;
                let text_w = (right(inner) - text_x - prefix_w - gap).max(0.0);
                let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                painter
                    .label(canvas, item.title, Style::FONT_SIZE_BODY, 600, role)
                    .draw(canvas, rect(text_x, inner.y, text_w, title_h));
                painter
                    .label(
                        canvas,
                        item.description,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    )
                    .draw(
                        canvas,
                        rect(
                            text_x,
                            inner.y + title_h,
                            text_w,
                            (inner.height - title_h).max(0.0),
                        ),
                    );
                if !item.prefix.is_empty() {
                    let pill = rect(
                        right(inner) - prefix_w,
                        inner.y + (inner.height - painter.px(26.0)) * 0.5,
                        prefix_w,
                        painter.px(26.0),
                    );
                    canvas.rect(
                        pill,
                        pill.height * 0.5,
                        canvas.color(ColorRole::SurfaceContainerHigh),
                    );
                    centered_label(painter.label(
                        canvas,
                        item.prefix,
                        Style::FONT_SIZE_CAPTION,
                        700,
                        ColorRole::Primary,
                    ))
                    .draw(canvas, pill);
                }
            }
        },
    );
}

fn draw_context_menu(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    panel: Rect,
    menu: &LauncherContextMenu<'_>,
) {
    let pad = painter.px(Style::SPACE_SM);
    let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
    let gap = painter.px(Style::SPACE_XS);
    let mut item_count = 2 + menu.actions.len();
    if menu.pinned && menu.can_move_up {
        item_count += 1;
    }
    if menu.pinned && menu.can_move_down {
        item_count += 1;
    }
    let menu_w = painter.px(220.0).min((panel.width - 2.0 * pad).max(120.0));
    let header_h = if menu.title.is_empty() {
        0.0
    } else {
        painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_SM)
    };
    let menu_h = (2.0 * pad + header_h + item_count as f32 * (btn_h + gap) - gap)
        .min((panel.height - 2.0 * pad).max(btn_h));
    let (mx, my) = if let Some(anchor) = menu.anchor_rect {
        let x = anchor.x.clamp(
            panel.x + pad,
            (right(panel) - menu_w - pad).max(panel.x + pad),
        );
        let y = if bottom(anchor) + menu_h + pad <= bottom(panel) {
            bottom(anchor) + gap
        } else {
            (anchor.y - menu_h - gap).max(panel.y + pad)
        };
        (x, y)
    } else {
        (
            panel.x + (panel.width - menu_w) * 0.5,
            panel.y + (panel.height - menu_h) * 0.5,
        )
    };
    let box_rect = rect(mx, my, menu_w, menu_h);
    canvas.hit("ctx:close", panel, ControlState::default());
    canvas.rect(
        panel,
        canvas.theme.radius(Style::RADIUS_XL),
        canvas.color(ColorRole::Scrim).multiply_alpha(0.28),
    );
    canvas.frame(
        box_rect,
        Radii::uniform(canvas.theme.radius(Style::RADIUS_LG)),
        canvas.color(ColorRole::SurfaceContainerHigh),
        Some((canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
    );
    let inner = inset(box_rect, pad, pad);
    let mut cy = inner.y;
    if !menu.title.is_empty() {
        painter
            .label(
                canvas,
                menu.title,
                Style::FONT_SIZE_CAPTION,
                700,
                ColorRole::OnSurfaceVariant,
            )
            .draw(canvas, rect(inner.x, cy, inner.width, header_h));
        cy += header_h;
    }
    let mut draw_item = |id: &str, label: &str, variant: ButtonVariant| {
        if cy + btn_h > bottom(inner) + 1.0 {
            return;
        }
        Button {
            state: painter.interaction.state(id),
            font_size: Some(painter.px(Style::FONT_SIZE_CAPTION)),
            ..Button::new(id, label, variant)
        }
        .draw(canvas, rect(inner.x, cy, inner.width, btn_h));
        cy += btn_h + gap;
    };
    draw_item("ctx:launch", "Launch", ButtonVariant::Primary);
    for &(action_id, action_label) in menu.actions {
        draw_item(
            &format!("ctx:action:{action_id}"),
            action_label,
            ButtonVariant::Tonal,
        );
    }
    draw_item(
        "ctx:pin",
        if menu.pinned { "Unpin" } else { "Pin" },
        ButtonVariant::Tonal,
    );
    if menu.pinned && menu.can_move_up {
        draw_item("ctx:move-up", "Move Pinned Up", ButtonVariant::Tonal);
    }
    if menu.pinned && menu.can_move_down {
        draw_item("ctx:move-down", "Move Pinned Down", ButtonVariant::Tonal);
    }
}

fn draw_icon(canvas: &mut ControlCanvas<'_>, item: &LauncherResult, art: Rect, role: ColorRole) {
    let size = (art.width * canvas.text_scale).round().max(1.0) as u32;
    let image = item
        .icon_path
        .to_str()
        .filter(|path| !path.is_empty())
        .and_then(|path| load_icon_texture_async(path, size, size));
    if let Some(texture) = image {
        Image::new(&texture, ImageFitMode::Contain).draw(canvas, art);
    } else {
        let glyph = if item.glyph_name.is_empty() {
            "app-window"
        } else {
            &item.glyph_name
        };
        canvas.glyph(art, glyph, art.width, canvas.color(role));
    }
}
