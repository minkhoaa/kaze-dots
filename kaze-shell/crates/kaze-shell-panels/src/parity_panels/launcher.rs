use std::path::PathBuf;

use kaze_launcher::launcher_provider::LauncherResult;
use kaze_render::core::styles::ImageFitMode;
use kaze_render::scene::graph::TextWrap;
use kaze_render::{load_icon_texture, load_scaled_image_texture, Scene};
use kaze_ui::kit_controls::{ButtonVariant, ControlCanvas, Image, TextInput, TextInputStyle};
use kaze_ui::kit_layout::{OverlayScrollbar, Style};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

use super::{
    bottom, centered, centered_label, inset, rect, render_panel, right, Painter, PanelInteraction,
    PanelRenderStyle,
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
    pub now_ms: u64,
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
            now_ms: 750,
            interaction: PanelInteraction::default(),
        }
    }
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
                Style::CONTROL_HEIGHT_LG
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
            results(canvas, painter, config, state, list);
            search_bar(canvas, painter, config, state, search, search_card);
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
        let height = painter.px(Style::CONTROL_HEIGHT_LG);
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
    let cols = if grid { GRID_COLUMNS } else { 1 };
    let rows = state.results.len().div_ceil(cols);
    let mut title_height = painter
        .label(
            canvas,
            "H",
            Style::FONT_SIZE_BODY,
            600,
            ColorRole::OnSurface,
        )
        .measure(canvas, None)
        .height;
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
    title_height = title_height.max(1.0);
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
    let stride = height + row_gap;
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
                canvas.kds_list_row(tile, canvas.theme.radius(Style::RADIUS_MD), true, false);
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
                    let hovered = interaction.hovered || interaction.pressed;
                    let radius = canvas.theme.radius(Style::RADIUS_MD);
                    if grid {
                        if selected {
                            let dark = kaze_ui::is_dark_surface(canvas.color(ColorRole::Surface));
                            canvas.rect(
                                tile,
                                radius,
                                canvas.color(ColorRole::Primary).with_alpha(if dark {
                                    0.14
                                } else {
                                    0.10
                                }),
                            );
                            canvas.border(
                                tile,
                                radius,
                                canvas.color(ColorRole::Primary),
                                Style::EMPHASIZED_BORDER_WIDTH,
                            );
                        } else if hovered {
                            canvas.rect(tile, radius, canvas.color(ColorRole::Hover));
                        }
                    } else {
                        canvas.kds_list_row(
                            tile,
                            radius,
                            selected && !glide_active,
                            !selected && hovered,
                        );
                    }
                    let role = ColorRole::OnSurface;
                    let icon_role = if selected {
                        ColorRole::Primary
                    } else {
                        ColorRole::OnSurface
                    };
                    canvas.hit(&id, tile, interaction);
                    canvas.clipped(tile, 0.0, |canvas| {
                        if grid {
                            let art = rect(centered(tile, icon, icon).x, tile.y + gap, icon, icon);
                            draw_icon(canvas, item, art, icon_role);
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
                            draw_icon(canvas, item, art, icon_role);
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
                            let width = inner.width - icon - icon_gap;
                            let x = if canvas.rtl {
                                inner.x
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
                            if item.title.starts_with('=') {
                                title.family = kaze_ui::TABULAR_FONT_FAMILY;
                            }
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
                                if item.subtitle.starts_with('=') {
                                    subtitle.family = kaze_ui::TABULAR_FONT_FAMILY;
                                }
                                subtitle.ellipsis = true;
                                subtitle.draw(
                                    canvas,
                                    rect(x, stack.y + title_height, width, caption_height),
                                );
                            }
                        }
                    });
                }
            }
        },
    );
}

fn draw_icon(canvas: &mut ControlCanvas<'_>, item: &LauncherResult, art: Rect, role: ColorRole) {
    let size = (art.width * canvas.text_scale).round().max(1.0) as u32;
    let image = item
        .icon_path
        .to_str()
        .filter(|path| !path.is_empty())
        .and_then(|path| load_icon_texture(path, size, size));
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
