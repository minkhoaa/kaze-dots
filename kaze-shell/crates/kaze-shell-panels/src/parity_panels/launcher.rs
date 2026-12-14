use std::path::PathBuf;

use kaze_launcher::launcher_provider::LauncherResult;
use kaze_render::core::styles::{ImageFitMode, Radii};
use kaze_render::scene::graph::TextWrap;
use kaze_render::{load_icon_texture_async, load_scaled_image_texture, with_exact_text, Scene};
use kaze_ui::kit_controls::{
    AppIconColorization, ButtonVariant, ControlCanvas, ControlState, Image, TextInput,
    TextInputStyle,
};
use kaze_ui::kit_layout::{OverlayScrollbar, Style};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

use super::{
    bottom, centered, centered_label, clip_hits_to_rect, foreground, inset, pill_radius, rect,
    render_panel, right, Painter, PanelInteraction, PanelRenderStyle, StyledButton, SurfaceLevel,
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

impl LauncherContextMenu<'_> {
    pub const SCROLLBAR: &'static str = "ctx:menu-scrollbar";

    fn gap(style: &PanelRenderStyle) -> f32 {
        style.scale()
            * if style.is_tonal_expressive() {
                Style::SPACE_SM * 0.75
            } else {
                Style::SPACE_XS
            }
    }

    pub fn content_extent(&self, style: &PanelRenderStyle) -> f32 {
        let rows = 2
            + self.actions.len()
            + usize::from(self.pinned && self.can_move_up)
            + usize::from(self.pinned && self.can_move_down);
        let gap = Self::gap(style);
        rows as f32 * (Style::CONTROL_HEIGHT_SM * style.scale() + gap) - gap
    }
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
    pub show_icons: bool,
    pub show_navigation_labels: bool,
    pub categories: Vec<String>,
    pub avatar_path: Option<PathBuf>,
    pub app_icon_colorization: Option<AppIconColorization>,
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
            show_icons: true,
            show_navigation_labels: true,
            categories: Vec::new(),
            avatar_path: None,
            app_icon_colorization: None,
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
    pub context_menu_scroll: f32,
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
            context_menu_scroll: 0.0,
            popup_progress: None,
            providers_overview: &[],
            drag_source_index: None,
            reorder_target: None,
            interaction: PanelInteraction::default(),
        }
    }
}

struct LauncherRegions {
    search: Rect,
    nav: Option<Rect>,
    categories: Option<Rect>,
    list: Rect,
    search_card: bool,
}

fn launcher_regions(
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
    panel: Rect,
    section: usize,
) -> LauncherRegions {
    let expressive = painter.tonal_expressive();
    let pad = painter.px(if expressive {
        Style::SPACE_LG
    } else {
        Style::PANEL_PADDING
    });
    let area = inset(panel, pad, pad);
    let browser = config.layout != LauncherLayout::Simple;
    let search_card = browser || config.show_session_button;
    let gap = painter.px(if expressive { 10.0 } else { Style::SPACE_SM });
    let search_height = painter.px(if search_card {
        if expressive {
            Style::CONTROL_HEIGHT_LG + 2.0 * Style::SPACE_SM
        } else {
            Style::CONTROL_HEIGHT_LG + 2.0 * Style::CARD_PADDING
        }
    } else if expressive {
        Style::CONTROL_HEIGHT_LG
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
        (area.height - search_height - gap).max(0.0),
    );
    let nav = if browser || config.show_settings_button {
        let height = painter.px(Style::CONTROL_HEIGHT_SM);
        let r = rect(list.x, list.y, list.width, height);
        list.y += height + gap;
        list.height = (list.height - height - gap).max(0.0);
        Some(r)
    } else {
        None
    };
    let categories = if browser && section == 1 && !config.categories.is_empty() {
        let height = painter.px(Style::CONTROL_HEIGHT_SM);
        let r = rect(list.x, list.y, list.width, height);
        list.y += height + gap;
        list.height = (list.height - height - gap).max(0.0);
        Some(r)
    } else {
        None
    };
    LauncherRegions {
        search,
        nav,
        categories,
        list,
        search_card,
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
    let regions = launcher_regions(painter, config, panel, section);
    let list = regions.list;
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
        canvas.font_family.clone_from(&config.style.font_family);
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
    let expressive = painter.tonal_expressive();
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
        let pad_extra = if expressive { 1.5 * space } else { space };
        (2.0 * gap + icon + pad_extra + 2.0 * caption_height).ceil()
    } else if expressive {
        (icon.max(text_height)
            + if config.compact {
                2.5 * space
            } else {
                4.0 * space
            })
        .ceil()
    } else {
        (icon.max(text_height) + if config.compact { space } else { 2.0 * space }).ceil()
    };
    let row_gap = if grid || (expressive && !config.compact) {
        gap
    } else {
        space
    };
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
            let browser = config.layout != LauncherLayout::Simple;
            let regions = launcher_regions(painter, config, panel, state.section);
            if let Some(nav_rect) = regions.nav {
                navigation(canvas, painter, config, state, nav_rect);
            }
            if let Some(cat_rect) = regions.categories {
                let categories: Vec<_> = config.categories.iter().map(String::as_str).collect();
                painter.segments(
                    canvas,
                    "category",
                    cat_rect,
                    &categories,
                    state.category,
                    true,
                );
            }
            if browser && state.section == 2 && !state.providers_overview.is_empty() {
                providers_overview_list(canvas, painter, state, regions.list);
            } else {
                results(canvas, painter, config, state, regions.list);
            }
            search_bar(
                canvas,
                painter,
                config,
                state,
                regions.search,
                regions.search_card,
            );
            if let Some(menu) = &state.context_menu {
                let p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
                if p < 0.999 {
                    let alpha = kaze_render::animation::Easing::EmphasizedDecel
                        .sample((p * 1.3).clamp(0.0, 1.0));
                    canvas.opacity(alpha, |canvas| {
                        canvas.translated(0.0, -12.0 * (1.0 - p), |canvas| {
                            draw_context_menu(
                                canvas,
                                painter,
                                panel,
                                menu,
                                state.context_menu_scroll,
                            );
                        });
                    });
                } else {
                    draw_context_menu(canvas, painter, panel, menu, state.context_menu_scroll);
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
        let seg_labels: &[&str] = if config.show_navigation_labels {
            &["All", "Categories", "Providers"]
        } else {
            &["*", "#", "/"]
        };
        painter.segments(
            canvas,
            "seg",
            rect(
                area.x,
                area.y,
                x - area.x - painter.px(Style::SPACE_XS),
                size,
            ),
            seg_labels,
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
    let expressive = painter.tonal_expressive();
    let mut field = search;
    if card {
        if expressive {
            painter.card_surface(
                canvas,
                search,
                ColorRole::SurfaceContainer,
                pill_radius(search),
            );
        } else {
            painter.card(canvas, search);
        }
        let padding = painter
            .px(if expressive {
                Style::SPACE_SM
            } else {
                Style::CARD_PADDING
            })
            .round();
        let gap = painter.px(Style::SPACE_SM).round();
        let inner = inset(search, padding, padding);
        let side = inner.height.min(inner.width * 0.35);
        let avatar_x = if canvas.rtl {
            right(inner) - side
        } else {
            inner.x
        };
        let avatar = rect(avatar_x, inner.y, side, side);
        if let Some(texture) = config.avatar_path.as_deref().and_then(|path| {
            load_scaled_image_texture(path.to_str()?, side.ceil() as u32, side.ceil() as u32)
        }) {
            let mut image = Image::new(&texture, ImageFitMode::Cover);
            image.style.radius = side * 0.5;
            image.draw(canvas, avatar);
        } else if expressive {
            canvas.rect(
                avatar,
                side * 0.5,
                canvas.color(ColorRole::SecondaryContainer),
            );
            canvas.glyph(
                avatar,
                "user",
                (side * 0.52).round(),
                canvas.color(ColorRole::OnSecondaryContainer),
            );
        } else {
            canvas.glyph(
                avatar,
                "user-circle",
                painter.px(Style::CONTROL_HEIGHT),
                canvas.color(ColorRole::OnSurfaceVariant),
            );
        }
        let reserve = if config.show_session_button {
            let power_x = if canvas.rtl {
                inner.x
            } else {
                right(inner) - side
            };
            painter.card_icon(
                canvas,
                "power",
                "power",
                rect(power_x, inner.y, side, side),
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
        let height = if expressive {
            side
        } else {
            painter.px(Style::CONTROL_HEIGHT)
        };
        let field_x = if canvas.rtl {
            inner.x + reserve
        } else {
            right(avatar) + gap
        };
        field = rect(
            field_x,
            inner.y + ((side - height) * 0.5).floor(),
            (inner.width - side - gap - reserve).max(0.0),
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
    if expressive {
        let surface = if card {
            SurfaceLevel::Card
        } else {
            SurfaceLevel::Panel
        };
        painter.pill_input_frame(
            canvas,
            field,
            surface,
            search_state.focused,
            search_state.hovered,
        );
        let glyph_size = painter.px(Style::BASE_GLYPH_SIZE + 2.0);
        let lead_pad = painter.px(Style::SPACE_LG);
        let show_icon = field.width >= painter.px(96.0);
        let text_field = if show_icon {
            let icon_slot = lead_pad + glyph_size;
            let icon_rect = rect(
                if canvas.rtl {
                    right(field) - lead_pad - glyph_size
                } else {
                    field.x + lead_pad
                },
                field.y,
                glyph_size,
                field.height,
            );
            canvas.glyph(
                icon_rect,
                "search",
                glyph_size,
                canvas.color(if search_state.focused {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurfaceVariant
                }),
            );
            let text_inset = (icon_slot - painter.px(Style::SPACE_XS)).max(0.0);
            rect(
                if canvas.rtl {
                    field.x
                } else {
                    field.x + text_inset
                },
                field.y,
                (field.width - text_inset).max(1.0),
                field.height,
            )
        } else {
            field
        };
        input.draw(
            canvas,
            "search",
            text_field,
            TextInputStyle {
                font_family: &painter.style.font_family,
                clear_button: true,
                clear_hovered: state.interaction.hovered == Some("search:clear"),
                frame_visible: false,
                surface_role: ColorRole::SurfaceContainerHigh,
                surface_opacity: painter.style.card_opacity,
                ..TextInputStyle::default()
            },
            search_state,
            state.now_ms,
        );
        for hit in &mut canvas.hits[hit_start..] {
            if hit.id == "search" {
                hit.rect = field;
            } else if hit.id == "search/clear" {
                hit.id = "search:clear".into();
            }
        }
    } else {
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
}

fn draw_expressive_selection_pill(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    tile: Rect,
) {
    let radius = painter.row_radius(canvas).min(pill_radius(tile));
    canvas.rect(tile, radius, canvas.color(ColorRole::SecondaryContainer));
    let bar_w = painter.px(3.5).max(3.0);
    let bar_h = (tile.height * 0.48).clamp(painter.px(14.0), painter.px(24.0));
    let bar_inset = painter.px(6.0);
    let bar_x = if canvas.rtl {
        right(tile) - bar_inset - bar_w
    } else {
        tile.x + bar_inset
    };
    let bar_y = tile.y + (tile.height - bar_h) * 0.5;
    canvas.rect(
        rect(bar_x, bar_y, bar_w, bar_h),
        bar_w * 0.5,
        canvas.color(ColorRole::Primary),
    );
}

fn results(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &LauncherRenderConfig,
    state: &LauncherRenderState<'_>,
    area: Rect,
) {
    let grid = config.layout == LauncherLayout::Grid;
    let expressive = painter.tonal_expressive();
    if expressive && state.results.is_empty() && !state.query.is_empty() {
        let badge_s = painter.px(Style::CONTROL_HEIGHT_LG);
        let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
        let sub_h = painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS);
        let sp = painter.px(Style::SPACE_SM);
        let stack_h = badge_s + sp + title_h + painter.px(2.0) + sub_h;
        let box_r = centered(area, area.width, stack_h.min(area.height));
        canvas.clipped(area, 0.0, |canvas| {
            let badge = rect(
                box_r.x + (box_r.width - badge_s) * 0.5,
                box_r.y,
                badge_s,
                badge_s,
            );
            canvas.rect(
                badge,
                badge_s * 0.5,
                canvas.color(ColorRole::SurfaceContainer),
            );
            canvas.glyph(
                badge,
                "search",
                painter.px(Style::BASE_GLYPH_SIZE + 4.0),
                canvas.color(ColorRole::OnSurfaceVariant),
            );
            let ty = bottom(badge) + sp;
            centered_label(painter.label(
                canvas,
                "No results",
                Style::FONT_SIZE_BODY,
                700,
                ColorRole::OnSurface,
            ))
            .draw(canvas, rect(box_r.x, ty, box_r.width, title_h));
            centered_label(painter.label(
                canvas,
                "Try a different search term",
                Style::FONT_SIZE_CAPTION,
                400,
                ColorRole::OnSurfaceVariant,
            ))
            .draw(
                canvas,
                rect(box_r.x, ty + title_h + painter.px(2.0), box_r.width, sub_h),
            );
        });
        return;
    }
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
    let hit_start = canvas.hits.len();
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
                if expressive {
                    draw_expressive_selection_pill(canvas, painter, tile);
                } else {
                    canvas.rect(
                        tile,
                        canvas.theme.radius(Style::RADIUS_MD),
                        canvas.color(ColorRole::Primary),
                    );
                }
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
                    let (fill, role) = if expressive {
                        match (selected, hovered) {
                            (true, _) => (
                                Some(canvas.color(ColorRole::SecondaryContainer)),
                                ColorRole::OnSecondaryContainer,
                            ),
                            (_, true) => (
                                Some(canvas.color(if grid {
                                    ColorRole::SurfaceContainerHigh
                                } else {
                                    ColorRole::SurfaceContainer
                                })),
                                ColorRole::OnSurface,
                            ),
                            _ => (
                                grid.then(|| {
                                    canvas
                                        .color(ColorRole::SurfaceContainer)
                                        .multiply_alpha(0.55)
                                }),
                                ColorRole::OnSurface,
                            ),
                        }
                    } else {
                        foreground(canvas, selected, hovered)
                    };
                    let draw_tile = |canvas: &mut ControlCanvas<'_>| {
                        if expressive {
                            if grid {
                                if let Some(fill) = fill {
                                    canvas.rect(tile, painter.card_radius(canvas), fill);
                                }
                                if selected {
                                    let ind_w = painter.px(18.0).min(tile.width * 0.4);
                                    let ind_h = painter.px(3.0).max(2.0);
                                    canvas.rect(
                                        rect(
                                            tile.x + (tile.width - ind_w) * 0.5,
                                            bottom(tile) - ind_h - painter.px(3.0),
                                            ind_w,
                                            ind_h,
                                        ),
                                        ind_h * 0.5,
                                        canvas.color(ColorRole::Primary),
                                    );
                                }
                            } else if selected {
                                if !glide_active {
                                    draw_expressive_selection_pill(canvas, painter, tile);
                                }
                            } else if let Some(fill) = fill {
                                let tile_r = painter.row_radius(canvas).min(pill_radius(tile));
                                canvas.rect(tile, tile_r, fill);
                            }
                        } else if let Some(fill) = fill.filter(|_| !(selected && glide_active)) {
                            canvas.rect(tile, canvas.theme.radius(Style::RADIUS_MD), fill);
                        }
                        canvas.hit(&id, tile, interaction);
                        canvas.clipped(tile, 0.0, |canvas| {
                            if grid {
                                let art =
                                    rect(centered(tile, icon, icon).x, tile.y + gap, icon, icon);
                                draw_icon(canvas, painter, item, art, role, selected, config);
                                if item.pinned {
                                    let pin_s = painter.px(Style::FONT_SIZE_MINI);
                                    let pin_x = if canvas.rtl {
                                        tile.x + space
                                    } else {
                                        right(tile) - pin_s - space
                                    };
                                    canvas.glyph(
                                        rect(pin_x, tile.y + space, pin_s, pin_s),
                                        "pin",
                                        pin_s,
                                        canvas.color(if expressive && selected {
                                            ColorRole::Primary
                                        } else {
                                            role
                                        }),
                                    );
                                }
                                centered_label(painter.label(
                                    canvas,
                                    &item.title,
                                    Style::FONT_SIZE_CAPTION,
                                    if expressive && selected { 700 } else { 400 },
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
                                let lead_extra = if expressive {
                                    painter.px(if config.compact { 8.0 } else { 6.0 })
                                } else {
                                    0.0
                                };
                                let inner = rect(
                                    tile.x + gap + if canvas.rtl { 0.0 } else { lead_extra },
                                    tile.y,
                                    (tile.width - 2.0 * gap - lead_extra).max(0.0),
                                    tile.height,
                                );
                                let icon_gap = if config.compact {
                                    if expressive {
                                        painter.px(Style::SPACE_MD)
                                    } else {
                                        gap
                                    }
                                } else {
                                    painter.px(Style::SPACE_MD)
                                };
                                let icon_reserved = if config.show_icons {
                                    let x = if canvas.rtl {
                                        right(inner) - icon
                                    } else {
                                        inner.x
                                    };
                                    let art = rect(x, centered(inner, icon, icon).y, icon, icon);
                                    draw_icon(canvas, painter, item, art, role, selected, config);
                                    icon + icon_gap
                                } else {
                                    0.0
                                };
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
                                        + if expressive { gap * 1.25 } else { space }
                                });
                                let trailing = shortcut_w
                                    + if shortcut_w > 0.0 { space } else { 0.0 }
                                    + pin_s
                                    + if pin_s > 0.0 { space } else { 0.0 }
                                    + badge_w
                                    + if badge_w > 0.0 { space } else { 0.0 };
                                let width = (inner.width - icon_reserved - trailing).max(0.0);
                                let x = if canvas.rtl {
                                    inner.x + trailing
                                } else {
                                    inner.x + icon_reserved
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
                                    if selected || (!expressive && fill.is_some()) {
                                        subtitle.color =
                                            Some(canvas.color(role).multiply_alpha(
                                                if expressive { 0.78 } else { 0.7 },
                                            ));
                                    }
                                    subtitle.ellipsis = true;
                                    subtitle.draw(
                                        canvas,
                                        rect(x, stack.y + title_height, width, caption_height),
                                    );
                                }
                                let mut tx = if canvas.rtl { inner.x } else { right(inner) };
                                if let Some(ref txt) = shortcut_text {
                                    let sx = if canvas.rtl { tx } else { tx - shortcut_w };
                                    if expressive {
                                        let kh =
                                            painter.px(Style::FONT_SIZE_MINI + Style::SPACE_SM);
                                        let cap = rect(
                                            sx,
                                            inner.y + (inner.height - kh) * 0.5,
                                            shortcut_w,
                                            kh,
                                        );
                                        let cap_bg = if selected {
                                            canvas.color(ColorRole::Surface).multiply_alpha(0.28)
                                        } else {
                                            painter.tonal_fill(
                                                canvas,
                                                ColorRole::Surface,
                                                ColorRole::SurfaceContainerHigh,
                                                ColorRole::SurfaceContainerHighest,
                                            )
                                        };
                                        canvas.rect(cap, kh * 0.5, cap_bg);
                                        let mut hint = painter.label(
                                            canvas,
                                            txt,
                                            Style::FONT_SIZE_MINI,
                                            600,
                                            if selected {
                                                ColorRole::OnSecondaryContainer
                                            } else {
                                                ColorRole::OnSurfaceVariant
                                            },
                                        );
                                        if !selected {
                                            hint.color = Some(
                                                canvas
                                                    .color(ColorRole::OnSurfaceVariant)
                                                    .multiply_alpha(0.85),
                                            );
                                        }
                                        centered_label(hint).draw(canvas, cap);
                                    } else {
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
                                        centered_label(hint).draw(
                                            canvas,
                                            rect(sx, inner.y, shortcut_w, inner.height),
                                        );
                                    }
                                    tx = if canvas.rtl {
                                        sx + shortcut_w + space
                                    } else {
                                        sx - space
                                    };
                                }
                                if item.pinned {
                                    let px = if canvas.rtl { tx } else { tx - pin_s };
                                    canvas.glyph(
                                        rect(px, inner.y, pin_s, inner.height),
                                        "pin",
                                        pin_s,
                                        canvas.color(if expressive && selected {
                                            ColorRole::Primary
                                        } else if expressive {
                                            ColorRole::OnSurfaceVariant
                                        } else {
                                            role
                                        }),
                                    );
                                    let drag_id = format!("pinned-drag:{index}");
                                    let drag_x = (px - space).max(tile.x);
                                    let drag_w = (pin_s + 2.0 * space).min(right(tile) - drag_x);
                                    if !drag_active {
                                        canvas.hit(
                                            &drag_id,
                                            rect(drag_x, tile.y, drag_w, tile.height),
                                            painter.interaction.state(&drag_id),
                                        );
                                    }
                                    tx = if canvas.rtl {
                                        px + pin_s + space
                                    } else {
                                        px - space
                                    };
                                }
                                if !badge_text.is_empty() {
                                    let bx = if canvas.rtl { tx } else { tx - badge_w };
                                    let bh = painter.px(Style::FONT_SIZE_MINI + Style::SPACE_SM);
                                    let pill =
                                        rect(bx, inner.y + (inner.height - bh) * 0.5, badge_w, bh);
                                    let (pill_bg, pill_fg) = if expressive && selected {
                                        (
                                            canvas.color(ColorRole::Primary).multiply_alpha(0.2),
                                            ColorRole::OnSecondaryContainer,
                                        )
                                    } else {
                                        (
                                            painter.tonal_fill(
                                                canvas,
                                                ColorRole::Surface,
                                                ColorRole::SurfaceContainerHigh,
                                                ColorRole::SurfaceContainerHighest,
                                            ),
                                            ColorRole::OnSurfaceVariant,
                                        )
                                    };
                                    canvas.rect(pill, bh * 0.5, pill_bg);
                                    centered_label(painter.label(
                                        canvas,
                                        badge_text,
                                        Style::FONT_SIZE_MINI,
                                        500,
                                        pill_fg,
                                    ))
                                    .draw(canvas, pill);
                                }
                            }
                        });
                        if grid && item.pinned && !drag_active {
                            let pin_s = painter.px(Style::FONT_SIZE_MINI);
                            let pin_hit = (pin_s + 2.0 * space).min(tile.width).min(tile.height);
                            let drag_id = format!("pinned-drag:{index}");
                            let drag_x = if canvas.rtl {
                                tile.x
                            } else {
                                right(tile) - pin_hit
                            };
                            canvas.hit(
                                &drag_id,
                                rect(drag_x, tile.y, pin_hit, pin_hit),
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
    clip_hits_to_rect(canvas.hits, hit_start, area);
}

fn providers_overview_list(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &LauncherRenderState<'_>,
    area: Rect,
) {
    let expressive = painter.tonal_expressive();
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_SM);
    let row_h = painter.px(Style::CONTROL_HEIGHT_LG + Style::SPACE_SM);
    let extent = ((row_h + gap) * state.providers_overview.len() as f32
        - if state.providers_overview.is_empty() {
            0.0
        } else {
            gap
        })
    .max(0.0);
    let gutter = if extent > area.height {
        OverlayScrollbar::gutter(painter.style.scale())
    } else {
        0.0
    };
    let bounds = rect(
        area.x + if canvas.rtl { gutter } else { 0.0 },
        area.y,
        (area.width - gutter).max(0.0),
        area.height,
    );
    let hit_start = canvas.hits.len();
    painter.scroll(
        canvas,
        "scrollbar",
        area,
        extent,
        state.scroll_offset,
        |canvas, offset| {
            for (idx, item) in state.providers_overview.iter().enumerate() {
                let y = bounds.y + idx as f32 * (row_h + gap) - offset;
                if y + row_h <= bounds.y || y >= bottom(bounds) {
                    continue;
                }
                let row = rect(bounds.x, y, bounds.width, row_h);
                let id = format!("provider:{}", item.id);
                let control = painter.interaction.state(&id);
                let selected = state.selected == Some(idx);
                let hovered = !state.ignore_mouse && (control.hovered || control.pressed);
                let role = if expressive {
                    if selected {
                        draw_expressive_selection_pill(canvas, painter, row);
                        ColorRole::OnSecondaryContainer
                    } else if hovered {
                        let hover_bg = painter.tonal_fill(
                            canvas,
                            ColorRole::SurfaceContainer,
                            ColorRole::SurfaceContainerHigh,
                            ColorRole::SurfaceContainerHighest,
                        );
                        canvas.rect(
                            row,
                            painter.card_radius(canvas),
                            hover_bg.multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0)),
                        );
                        ColorRole::OnSurface
                    } else {
                        painter.card(canvas, row);
                        ColorRole::OnSurface
                    }
                } else {
                    let (fill, role) = foreground(canvas, selected, hovered);
                    if let Some(fill) = fill {
                        canvas.rect(row, canvas.theme.radius(Style::RADIUS_MD), fill);
                    } else {
                        painter.card(canvas, row);
                    }
                    role
                };
                canvas.hit(&id, row, control);
                let lead_extra = if expressive { painter.px(6.0) } else { 0.0 };
                let inner = rect(
                    row.x + pad + if canvas.rtl { 0.0 } else { lead_extra },
                    row.y + painter.px(Style::SPACE_XS),
                    (row.width - 2.0 * pad - lead_extra).max(0.0),
                    (row.height - 2.0 * painter.px(Style::SPACE_XS)).max(0.0),
                );
                let icon_box = if expressive {
                    painter.px(Style::CONTROL_HEIGHT_SM)
                } else {
                    painter.px(Style::BASE_GLYPH_SIZE * 1.25)
                };
                let icon_x = if canvas.rtl {
                    right(inner) - icon_box
                } else {
                    inner.x
                };
                let icon_rect = rect(
                    icon_x,
                    inner.y + (inner.height - icon_box) * 0.5,
                    icon_box,
                    icon_box,
                );
                let glyph = if item.glyph.is_empty() {
                    "puzzle"
                } else {
                    item.glyph
                };
                if expressive {
                    let (badge_bg, glyph_fg) = if selected {
                        (canvas.color(ColorRole::Primary), ColorRole::OnPrimary)
                    } else {
                        (
                            painter.tonal_fill(
                                canvas,
                                ColorRole::SurfaceContainer,
                                ColorRole::SurfaceContainerHigh,
                                ColorRole::SurfaceContainerHighest,
                            ),
                            ColorRole::Primary,
                        )
                    };
                    canvas.rect(icon_rect, icon_box * 0.5, badge_bg);
                    canvas.glyph(
                        icon_rect,
                        glyph,
                        painter.px(Style::BASE_GLYPH_SIZE),
                        canvas.color(glyph_fg),
                    );
                } else {
                    canvas.glyph(
                        rect(icon_x, inner.y, icon_box, inner.height),
                        glyph,
                        icon_box,
                        canvas.color(role),
                    );
                }
                let prefix_w = if item.prefix.is_empty() {
                    0.0
                } else {
                    (painter
                        .label(canvas, item.prefix, Style::FONT_SIZE_CAPTION, 700, role)
                        .measure(canvas, None)
                        .width
                        + 2.0 * painter.px(Style::SPACE_SM))
                    .min(inner.width * 0.4)
                };
                let prefix_reserve = if prefix_w > 0.0 { prefix_w + gap } else { 0.0 };
                let text_x = if canvas.rtl {
                    inner.x + prefix_reserve
                } else {
                    right(icon_rect) + pad
                };
                let text_w = (inner.width - icon_box - pad - prefix_reserve).max(0.0);
                let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                painter
                    .label(canvas, item.title, Style::FONT_SIZE_BODY, 600, role)
                    .draw(canvas, rect(text_x, inner.y, text_w, title_h));
                let mut desc = painter.label(
                    canvas,
                    item.description,
                    Style::FONT_SIZE_CAPTION,
                    400,
                    ColorRole::OnSurfaceVariant,
                );
                if expressive && selected {
                    desc.color = Some(canvas.color(role).multiply_alpha(0.78));
                }
                desc.draw(
                    canvas,
                    rect(
                        text_x,
                        inner.y + title_h,
                        text_w,
                        (inner.height - title_h).max(0.0),
                    ),
                );
                if prefix_w > 0.0 {
                    let pill_x = if canvas.rtl {
                        inner.x
                    } else {
                        right(inner) - prefix_w
                    };
                    let pill = rect(
                        pill_x,
                        inner.y + (inner.height - painter.px(26.0)) * 0.5,
                        prefix_w,
                        painter.px(26.0),
                    );
                    let (pill_bg, pill_fg) = if expressive && selected {
                        (ColorRole::Primary, ColorRole::OnPrimary)
                    } else if expressive {
                        (
                            ColorRole::SecondaryContainer,
                            ColorRole::OnSecondaryContainer,
                        )
                    } else {
                        (ColorRole::SurfaceContainerHigh, ColorRole::Primary)
                    };
                    canvas.rect(pill, pill.height * 0.5, canvas.color(pill_bg));
                    centered_label(painter.label(
                        canvas,
                        item.prefix,
                        Style::FONT_SIZE_CAPTION,
                        700,
                        pill_fg,
                    ))
                    .draw(canvas, pill);
                }
            }
        },
    );
    clip_hits_to_rect(canvas.hits, hit_start, area);
}

fn draw_context_menu(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    panel: Rect,
    menu: &LauncherContextMenu<'_>,
    offset: f32,
) {
    let expressive = painter.tonal_expressive();
    let pad = painter.px(if expressive {
        Style::SPACE_MD
    } else {
        Style::SPACE_SM
    });
    let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
    let gap = LauncherContextMenu::gap(painter.style);
    let extent = menu.content_extent(painter.style);
    let menu_w = painter.px(220.0).min((panel.width - 2.0 * pad).max(120.0));
    let header_h = if menu.title.is_empty() {
        0.0
    } else {
        painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_SM)
    };
    let available = (panel.height - 4.0 * pad - header_h).max(btn_h);
    let stride = btn_h + gap;
    let visible_rows = ((available + gap) / stride).floor().max(1.0);
    let menu_h = 2.0 * pad + header_h + extent.min(visible_rows * stride - gap);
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
        painter.panel_radius(canvas),
        canvas
            .color(ColorRole::Scrim)
            .multiply_alpha(if expressive { 0.36 } else { 0.28 }),
    );
    canvas.frame(
        box_rect,
        Radii::uniform(if expressive {
            painter.card_radius(canvas)
        } else {
            canvas.theme.radius(Style::RADIUS_LG)
        }),
        canvas.color(ColorRole::SurfaceContainerHigh),
        canvas
            .theme
            .popup_borders
            .then(|| (canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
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
    let viewport = rect(inner.x, cy, inner.width, bottom(inner) - cy);
    if extent <= viewport.height + 0.5 {
        draw_context_items(canvas, painter, menu, viewport, 0.0);
        return;
    }

    let gutter = painter.px(24.0);
    let rows = rect(
        viewport.x + if canvas.rtl { gutter } else { 0.0 },
        viewport.y,
        viewport.width - gutter,
        viewport.height,
    );
    let start = canvas.hits.len();
    painter.scroll(
        canvas,
        LauncherContextMenu::SCROLLBAR,
        viewport,
        extent,
        offset,
        |canvas, offset| {
            draw_context_items(canvas, painter, menu, rows, offset);
        },
    );
    clip_hits_to_rect(canvas.hits, start, viewport);
    for hit in &mut canvas.hits[start..] {
        if hit.id.starts_with(LauncherContextMenu::SCROLLBAR) {
            hit.rect.x = if canvas.rtl { viewport.x } else { right(rows) };
            hit.rect.width = gutter;
        }
    }
}

fn draw_context_items(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    menu: &LauncherContextMenu<'_>,
    rows: Rect,
    offset: f32,
) {
    let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
    let stride = btn_h + LauncherContextMenu::gap(painter.style);
    let mut cy = rows.y - offset;
    let mut draw_item = |id: &str, label: &str, variant: ButtonVariant| {
        let y = cy;
        cy += stride;
        if y + btn_h <= rows.y || y >= bottom(rows) {
            return;
        }
        let mut button = StyledButton::new(id, label, variant);
        button.state = painter.interaction.state(id);
        button.font_size = Some(painter.px(Style::FONT_SIZE_CAPTION));
        button.surface = SurfaceLevel::CardHigh;
        painter.draw_button(canvas, button, rect(rows.x, y, rows.width, btn_h));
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

fn draw_icon(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    item: &LauncherResult,
    art: Rect,
    role: ColorRole,
    selected: bool,
    config: &LauncherRenderConfig,
) {
    let compact = config.compact;
    let size = (art.width * canvas.text_scale).round().max(1.0) as u32;
    let image = item
        .icon_path
        .to_str()
        .filter(|path| !path.is_empty())
        .and_then(|path| load_icon_texture_async(path, size, size));
    if let Some(texture) = image {
        let mut img = Image::new(&texture, ImageFitMode::Contain);
        if item.app_icon {
            img.app_icon_colorization = config.app_icon_colorization;
        }
        img.draw(canvas, art);
    } else {
        let glyph = if item.glyph_name.is_empty() {
            "app-window"
        } else {
            &item.glyph_name
        };
        if painter.tonal_expressive() {
            let badge_r = if compact {
                art.height * 0.5
            } else {
                painter.row_radius(canvas).min(art.height * 0.34)
            };
            let (bg, fg) = if selected {
                (
                    canvas.color(ColorRole::Primary).multiply_alpha(0.22),
                    canvas.color(ColorRole::Primary),
                )
            } else {
                (
                    painter.tonal_fill(
                        canvas,
                        ColorRole::Surface,
                        ColorRole::SurfaceContainerHigh,
                        ColorRole::SurfaceContainerHighest,
                    ),
                    canvas.color(ColorRole::OnSurfaceVariant),
                )
            };
            canvas.rect(art, badge_r, bg);
            canvas.glyph(art, glyph, (art.width * 0.58).round(), fg);
        } else {
            canvas.glyph(art, glyph, art.width, canvas.color(role));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_context_menu_scroll_reaches_every_action_and_clips_hits() {
        let palette = Palette::dark_default();
        let labels: Vec<_> = (1..=10).map(|i| format!("Action {i}")).collect();
        let actions: Vec<_> = labels.iter().map(|s| (s.as_str(), s.as_str())).collect();
        let menu = LauncherContextMenu {
            title: "App",
            pinned: true,
            actions: &actions,
            can_move_up: true,
            can_move_down: true,
            ..Default::default()
        };
        let mut expected = vec![String::from("ctx:launch")];
        expected.extend(labels.iter().map(|s| format!("ctx:action:{s}")));
        expected.extend(["ctx:pin", "ctx:move-up", "ctx:move-down"].map(String::from));
        for mut config in [
            LauncherRenderConfig::default(),
            LauncherRenderConfig::browser(),
        ] {
            for scale in [1.0, 1.25, 1.5] {
                config.style.content_scale = scale;
                for height in [500.0, 240.0] {
                    config.height = height;
                    let render = |offset| {
                        render_launcher(
                            &config,
                            &LauncherRenderState {
                                context_menu: Some(menu),
                                context_menu_scroll: offset,
                                ..Default::default()
                            },
                            &palette,
                        )
                        .1
                    };
                    let hits = render(0.0);
                    let track = hits
                        .iter()
                        .find(|h| h.id == "ctx:menu-scrollbar:track")
                        .expect("track")
                        .rect;
                    assert_eq!(track.width, 24.0 * scale);
                    let mut reached = Vec::new();
                    let mut offset = 0.0;
                    let extent = menu.content_extent(&config.style);
                    let row = Style::CONTROL_HEIGHT_SM * scale;
                    assert!(track.height > row);
                    while offset < extent {
                        for hit in render(offset) {
                            if !expected.contains(&hit.id) {
                                continue;
                            }
                            assert!(hit.rect.y >= track.y && bottom(hit.rect) <= bottom(track));
                            assert!(right(hit.rect) <= track.x);
                            if hit.rect.height == row && !reached.contains(&hit.id) {
                                reached.push(hit.id);
                            }
                        }
                        offset += track.height - row;
                    }
                    assert_eq!(reached, expected);
                    let bottom_hits = render(f32::MAX);
                    let last = bottom_hits
                        .iter()
                        .find(|h| h.id == "ctx:move-down")
                        .expect("last row");
                    assert_eq!(last.rect.height, row);
                    assert_eq!(bottom(last.rect), bottom(track));
                    assert!(!bottom_hits.iter().any(|h| h.id == "ctx:launch"));
                }
            }
        }
    }
}
