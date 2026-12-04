use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kaze_calendar::calendar_reminders::local_date_key;
use kaze_render::core::styles::{
    ColorF, FillStyle, GradientStop, ImageFitMode, ImageScrim, Radii, RectStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::TextWrap;
use kaze_render::{load_scaled_image_texture, PaintOp, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, Image, Progress, ProgressBar, Slider,
    Spinner, Toggle, ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::{OverlayScrollbar, Style};
use kaze_ui::{ColorRole, HitRegion, Palette, Point, Rect};

use crate::control_center::{ControlCenter, ControlCenterTab};

use super::{
    bottom, centered, centered_label, foreground, inset, rect, render_panel, right, Painter,
    PanelInteraction, PanelRenderStyle,
};

const TAB_GLYPH: f32 = 21.0;
const VIEWPORT_INSET: f32 = 1.0;
const HOME_COLUMN_RATIO: f32 = 1.66;
const HOME_MEDIA_RATIO: f32 = 1.4;
const SHORTCUT_ASPECT: f32 = 0.82;
pub(super) const TABS: [ControlCenterTab; 12] = [
    ControlCenterTab::Home,
    ControlCenterTab::Media,
    ControlCenterTab::Audio,
    ControlCenterTab::Power,
    ControlCenterTab::Network,
    ControlCenterTab::Bluetooth,
    ControlCenterTab::Notifications,
    ControlCenterTab::Monitor,
    ControlCenterTab::System,
    ControlCenterTab::Weather,
    ControlCenterTab::Calendar,
    ControlCenterTab::ScreenTime,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SidebarMode {
    #[default]
    Compact,
    Full,
    None,
}

#[derive(Clone, Debug)]
pub struct ControlCenterRenderConfig {
    pub width: f32,
    pub height: f32,
    pub sidebar: SidebarMode,
    pub hidden_tabs: Vec<ControlCenterTab>,
    pub sidebar_order: Vec<ControlCenterTab>,
    pub shadow_enabled: bool,
    pub border_width: f32,
    pub wallpaper_path: Option<PathBuf>,
    pub avatar_path: Option<PathBuf>,
    pub username: String,
    pub host: String,
    pub uptime: String,
    pub version: String,
    pub compositor_label: String,
    pub date_text: String,
    pub style: PanelRenderStyle,
}

impl Default for ControlCenterRenderConfig {
    fn default() -> Self {
        Self {
            width: 510.0,
            height: 560.0,
            sidebar: SidebarMode::Compact,
            hidden_tabs: Vec::new(),
            sidebar_order: Vec::new(),
            shadow_enabled: false,
            border_width: 1.0,
            wallpaper_path: None,
            avatar_path: None,
            username: String::new(),
            host: String::new(),
            uptime: String::new(),
            version: String::new(),
            compositor_label: String::new(),
            date_text: String::new(),
            style: PanelRenderStyle::default(),
        }
    }
}

impl ControlCenterRenderConfig {
    pub fn content_bounds(&self) -> Rect {
        self.style
            .popup(self.width, self.height, self.shadow_enabled)
            .input_rect()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AudioStream<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkAccessPoint<'a> {
    pub id: &'a str,
    pub ssid: &'a str,
    pub signal: u8,
    pub secure: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum BluetoothDeviceState {
    Connected,
    Paired,
    #[default]
    Available,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BluetoothDevice<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub glyph: &'a str,
    pub state: BluetoothDeviceState,
    pub battery: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NotificationPeriod {
    #[default]
    All,
    Today,
    Yesterday,
    Older,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NotificationEntry<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub glyph: &'a str,
    pub period: NotificationPeriod,
}

#[derive(Clone, Debug, Default)]
pub struct ControlCenterRenderState<'a> {
    pub model: ControlCenter,
    pub unavailable_tabs: &'a [ControlCenterTab],
    pub interaction: PanelInteraction<'a>,
    pub scroll_offset: f32,
    pub sidebar_scroll_offset: f32,
    pub time_text: &'a str,
    pub media_art: Option<&'a Path>,
    pub output_device: Option<&'a str>,
    pub input_device: Option<&'a str>,
    pub audio_streams: &'a [AudioStream<'a>],
    pub network_available: bool,
    pub network_details: &'a str,
    pub access_points: &'a [NetworkAccessPoint<'a>],
    pub bluetooth_adapter_present: Option<bool>,
    pub bluetooth_discoverable: bool,
    pub bluetooth_scanning: bool,
    pub bluetooth_devices: &'a [BluetoothDevice<'a>],
    pub power_profiles: &'a [&'a str],
    pub battery_details: &'a str,
    pub notification_period: NotificationPeriod,
    pub notifications: &'a [NotificationEntry<'a>],
    pub screen_time_range: usize,
    pub screen_time_text: &'a str,
    pub scan_elapsed_ms: f32,
    pub tab_offset_y: f32,
    pub tab_fade: f32,
    pub sidebar_indicator: Option<f32>,
}

pub fn render_control_center(
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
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
            let pad = painter.px(Style::PANEL_PADDING);
            let inner = inset(panel, pad, pad);
            let sidebar_width = sidebar(canvas, painter, config, state, inner);
            let reserved = if sidebar_width > 0.0 {
                sidebar_width + pad
            } else {
                0.0
            };
            let content = rect(
                inner.x + if canvas.rtl { 0.0 } else { reserved },
                inner.y,
                inner.width - reserved,
                inner.height,
            );
            let header_height = painter.px(Style::CONTROL_HEIGHT_SM);
            let gap = painter.px(Style::SPACE_MD);
            header(
                canvas,
                painter,
                state,
                rect(content.x, content.y, content.width, header_height),
            );
            let body = rect(
                content.x,
                content.y + header_height + gap,
                content.width,
                content.height - header_height - gap,
            );
            let body_contents = rect(
                body.x,
                body.y + state.tab_offset_y,
                body.width,
                (body.height - VIEWPORT_INSET).floor(),
            );
            canvas.clipped(body, 0.0, |canvas| {
                let fade = state.tab_fade.clamp(0.0, 1.0);
                if fade > 0.001 {
                    canvas
                        .ops
                        .push(kaze_render::PaintOp::PushOpacity(1.0 - fade));
                }
                match state.model.active_tab {
                    ControlCenterTab::Home => home(canvas, painter, config, state, body_contents),
                    ControlCenterTab::Audio => audio(canvas, painter, state, body_contents),
                    ControlCenterTab::Network => network(canvas, painter, state, body_contents),
                    ControlCenterTab::Bluetooth => bluetooth(canvas, painter, state, body_contents),
                    ControlCenterTab::Power => power(canvas, painter, state, body_contents),
                    ControlCenterTab::Notifications => {
                        notifications(canvas, painter, state, body_contents)
                    }
                    tab => extra_tab(canvas, painter, config, state, tab, body_contents),
                }
                if fade > 0.001 {
                    canvas.ops.push(kaze_render::PaintOp::PopOpacity);
                }
            });
        },
    )
}

fn tab_glyph(tab: ControlCenterTab) -> &'static str {
    match tab {
        ControlCenterTab::Home => "home",
        ControlCenterTab::Media => "disc",
        ControlCenterTab::Audio => "volume",
        ControlCenterTab::Monitor => "device-desktop",
        ControlCenterTab::System => "activity-heartbeat",
        ControlCenterTab::Network => "wifi",
        ControlCenterTab::Bluetooth => "bluetooth",
        ControlCenterTab::Weather => "weather-cloud-sun",
        ControlCenterTab::Calendar => "calendar-event",
        ControlCenterTab::Notifications => "bell",
        ControlCenterTab::ScreenTime => "hourglass",
        ControlCenterTab::Power => "battery-charging-2",
    }
}

fn sidebar(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    inner: Rect,
) -> f32 {
    if config.sidebar == SidebarMode::None {
        return 0.0;
    }
    let mut tabs = vec![ControlCenterTab::Home];
    for &tab in config.sidebar_order.iter().chain(&TABS) {
        if !tabs.contains(&tab)
            && !state.unavailable_tabs.contains(&tab)
            && !config.hidden_tabs.contains(&tab)
            && !(tab == ControlCenterTab::System
                && config.hidden_tabs.contains(&ControlCenterTab::Monitor))
        {
            tabs.push(tab);
        }
    }
    let side = painter.px(Style::CONTROL_HEIGHT_SM);
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_XS);
    let glyph_size = painter.px(TAB_GLYPH);
    let full = config.sidebar == SidebarMode::Full;
    let hpad = painter.px(Style::SPACE_SM);
    let extent = (side + gap) * tabs.len() as f32 - gap;
    let overflow = extent > inner.height - 2.0 * pad;
    let gutter = if overflow {
        OverlayScrollbar::gutter(painter.style.scale())
    } else {
        0.0
    };
    let width = if full {
        let longest = tabs
            .iter()
            .map(|tab| {
                painter
                    .label(
                        canvas,
                        tab.title(),
                        Style::FONT_SIZE_BODY,
                        700,
                        ColorRole::OnSurface,
                    )
                    .measure(canvas, None)
                    .width
            })
            .fold(0.0, f32::max);
        (longest + 3.0 * hpad + glyph_size).max(side)
    } else {
        side
    };
    let rail_width = (width + 2.0 * pad + gutter).min(inner.width);
    let rail = rect(
        if canvas.rtl {
            right(inner) - rail_width
        } else {
            inner.x
        },
        inner.y,
        rail_width,
        inner.height,
    );
    painter.card(canvas, rail);
    let view = inset(rail, pad, pad);
    painter.scroll(
        canvas,
        "sidebar-scrollbar",
        view,
        extent,
        state.sidebar_scroll_offset,
        |canvas, offset| {
            let radius = canvas.theme.radius(Style::RADIUS_LG);
            let glide_active = state.sidebar_indicator.is_some() && !tabs.is_empty();
            if let Some(glide_idx) = state.sidebar_indicator.filter(|_| !tabs.is_empty()) {
                let button = rect(
                    view.x + if canvas.rtl { gutter } else { 0.0 },
                    view.y + (side + gap) * glide_idx - offset,
                    view.width - gutter,
                    side,
                );
                canvas.kds_list_row(button, radius, true, false);
            }
            for (index, tab) in tabs.iter().enumerate() {
                let id = format!("tab:{}", tab.id());
                let input = painter.interaction.state(&id);
                let button = rect(
                    view.x + if canvas.rtl { gutter } else { 0.0 },
                    view.y + (side + gap) * index as f32 - offset,
                    view.width - gutter,
                    side,
                );
                let is_active = *tab == state.model.active_tab;
                let hovered = input.hovered || input.pressed;
                canvas.kds_list_row(
                    button,
                    radius,
                    is_active && !glide_active,
                    !is_active && hovered,
                );
                let role = if is_active {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurface
                };
                if input.focused && !is_active {
                    canvas.border(
                        button,
                        radius,
                        canvas.color(ColorRole::Primary),
                        Style::FOCUS_RING_WIDTH,
                    );
                }
                canvas.hit(&id, button, input);
                let icon = if full {
                    rect(
                        if canvas.rtl {
                            right(button) - hpad - glyph_size
                        } else {
                            button.x + hpad
                        },
                        button.y,
                        glyph_size,
                        button.height,
                    )
                } else {
                    button
                };
                canvas.glyph(icon, tab_glyph(*tab), glyph_size, canvas.color(role));
                if full {
                    let label = rect(
                        if canvas.rtl {
                            button.x + hpad
                        } else {
                            right(icon) + hpad
                        },
                        button.y,
                        button.width - glyph_size - 3.0 * hpad,
                        button.height,
                    );
                    painter
                        .label(canvas, tab.title(), Style::FONT_SIZE_BODY, 700, role)
                        .draw(canvas, label);
                }
            }
        },
    );
    rail_width
}

fn header(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    area: Rect,
) {
    let tab = state.model.active_tab;
    let mut edge = if canvas.rtl { area.x } else { right(area) };
    let gap = painter.px(Style::SPACE_SM);
    let side = area.height;
    let mut icon = |show: bool, id, glyph, variant| {
        if !show {
            return;
        }
        let x = if canvas.rtl { edge } else { edge - side };
        painter.icon(canvas, id, glyph, rect(x, area.y, side, side), variant);
        edge += if canvas.rtl { side + gap } else { -side - gap };
    };
    icon(
        painter.style.runtime.close_buttons,
        "close",
        "x",
        ButtonVariant::Tonal,
    );
    icon(
        tab == ControlCenterTab::Home,
        "power",
        "power",
        ButtonVariant::Tonal,
    );
    icon(
        tab == ControlCenterTab::Home,
        "settings",
        "settings",
        ButtonVariant::Tonal,
    );
    icon(
        tab == ControlCenterTab::Notifications
            && (!state.notifications.is_empty() || state.model.notification_count > 0),
        "clear-notifications",
        "trash",
        ButtonVariant::Danger,
    );
    icon(
        tab == ControlCenterTab::Notifications,
        "dnd",
        if state.model.dnd { "bell-off" } else { "bell" },
        if state.model.dnd {
            ButtonVariant::TabActive
        } else {
            ButtonVariant::Tonal
        },
    );
    let title = if canvas.rtl {
        rect(edge, area.y, right(area) - edge, side)
    } else {
        rect(area.x, area.y, edge - area.x, side)
    };
    painter
        .label(
            canvas,
            tab.title(),
            Style::FONT_SIZE_TITLE,
            700,
            ColorRole::Primary,
        )
        .draw(canvas, title);
}

fn home(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let gap = painter.px(Style::SPACE_MD);
    let right_width = ((body.width - gap) / (1.0 + HOME_COLUMN_RATIO))
        .max(0.0)
        .round();
    let left_width = (body.width - right_width - gap).max(0.0);
    let cell_width = ((right_width - gap) * 0.5).max(0.0);
    let bento_height = (3.0 * cell_width * SHORTCUT_ASPECT + 2.0 * gap)
        .round()
        .min((body.height - gap - painter.px(Style::CONTROL_HEIGHT_LG)).max(0.0));
    let bento_top = bottom(body) - bento_height;
    profile(
        canvas,
        painter,
        config,
        rect(body.x, body.y, body.width, bento_top - gap - body.y),
    );
    let (left, right) = if canvas.rtl {
        (body.x + right_width + gap, body.x)
    } else {
        (body.x, body.x + left_width + gap)
    };
    let available = (bento_height - gap).max(0.0);
    let media_h = (available * HOME_MEDIA_RATIO / (HOME_MEDIA_RATIO + 1.0)).round();
    let media = rect(left, bento_top, left_width, media_h);
    home_media(canvas, painter, state, media);
    clock(
        canvas,
        painter,
        config,
        state,
        rect(left, bottom(media) + gap, left_width, available - media_h),
    );

    let toggles = [
        (
            0,
            "Wi-Fi",
            if state.model.wifi {
                "wifi"
            } else {
                "wifi-question"
            },
            state.model.wifi,
        ),
        (
            1,
            "Bluetooth",
            if state.model.bluetooth {
                "bluetooth"
            } else {
                "bluetooth-off"
            },
            state.model.bluetooth,
        ),
        (3, "Caffeine", "mug", state.model.caffeine),
        (
            4,
            "Night Light",
            if state.model.night_light {
                "moon"
            } else {
                "moon-off"
            },
            state.model.night_light,
        ),
        (
            2,
            "DND",
            if state.model.dnd { "bell-off" } else { "bell" },
            state.model.dnd,
        ),
        (5, "Power", "scale", state.model.power_profile),
    ];
    let cell_height = (bento_height - 2.0 * gap) / 3.0;
    for (index, (toggle, label, glyph, active)) in toggles.into_iter().enumerate() {
        let col = if canvas.rtl { 1 - index % 2 } else { index % 2 };
        let y = (index / 2) as f32 * (cell_height + gap);
        let area = rect(
            right + col as f32 * (cell_width + gap),
            bento_top + y.round(),
            cell_width,
            (y + cell_height).round() - y.round(),
        );
        let id = format!("toggle:{toggle}");
        let input = painter.interaction.state(&id);
        let (fill, role) = foreground(canvas, active, input.hovered || input.pressed);
        if let Some(fill) = fill {
            canvas.rect(area, canvas.theme.radius(Style::RADIUS_XL), fill);
        } else {
            painter.card(canvas, area);
        }
        canvas.hit(&id, area, input);
        let pad = painter.px(Style::SPACE_SM);
        let glyph_size = painter.px(Style::FONT_SIZE_TITLE * 1.35);
        let caption = painter.px(Style::FONT_SIZE_MINI + Style::SPACE_XS);
        let content = centered(
            area,
            area.width - 2.0 * pad,
            glyph_size + painter.px(Style::SPACE_XS) + caption,
        );
        canvas.clipped(area, 0.0, |canvas| {
            canvas.glyph(
                rect(content.x, content.y, content.width, glyph_size),
                glyph,
                glyph_size,
                canvas.color(role),
            );
            centered_label(painter.label(canvas, label, Style::FONT_SIZE_MINI, 400, role)).draw(
                canvas,
                rect(content.x, bottom(content) - caption, content.width, caption),
            );
        });
    }
}

fn image_texture(canvas: &ControlCanvas<'_>, path: Option<&Path>, area: Rect) -> Option<Texture> {
    if area.width <= 0.0 || area.height <= 0.0 {
        return None;
    }
    let edge = (area.width.max(area.height) * canvas.text_scale).ceil() as u32;
    load_scaled_image_texture(path?.to_str()?, edge, edge)
}

fn home_card(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    area: Rect,
    id: &str,
    wallpaper: bool,
) {
    let state = painter.interaction.state(id);
    let border = if state.hovered {
        Some(ColorRole::Hover)
    } else {
        canvas
            .theme
            .card_borders
            .then_some(ColorRole::OutlineVariant)
    };
    let fill = if wallpaper {
        ColorF::transparent()
    } else {
        canvas
            .color(ColorRole::SurfaceContainer)
            .multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0))
    };
    canvas.sdf_rect(
        area,
        RectStyle {
            fill: FillStyle::Solid(fill),
            radii: Radii::uniform(canvas.theme.radius(Style::RADIUS_XL)),
            border_color: border.map_or_else(ColorF::transparent, |role| canvas.color(role)),
            border_width: if border.is_some() {
                Style::BORDER_WIDTH
            } else {
                0.0
            },
            ..RectStyle::default()
        },
    );
    canvas.hit(id, area, state);
}

fn profile(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    area: Rect,
) {
    let line = Style::BORDER_WIDTH;
    let wallpaper_area = inset(area, line, line);
    let wallpaper = image_texture(canvas, config.wallpaper_path.as_deref(), wallpaper_area);
    home_card(canvas, painter, area, "wallpaper", wallpaper.is_some());
    let surface = canvas.color(ColorRole::Surface);
    let scrim = ImageScrim {
        stops: [
            GradientStop {
                position: 0.0,
                color: surface.multiply_alpha(0.9),
            },
            GradientStop {
                position: 0.25,
                color: surface.multiply_alpha(0.9),
            },
            GradientStop {
                position: 0.9,
                color: surface.with_alpha(0.0),
            },
            GradientStop {
                position: 1.0,
                color: surface.with_alpha(0.0),
            },
        ],
        count: 4,
        angle_rad: 0.0,
    };
    if let Some(texture) = wallpaper {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = (canvas.theme.radius(Style::RADIUS_XL) - line).max(0.0);
        image.style.scrim = Some(scrim);
        image.draw(canvas, wallpaper_area);
    }
    let pad = painter.px(Style::SPACE_MD);
    let inner = inset(area, pad, pad);
    let avatar_size = painter
        .px(Style::CONTROL_HEIGHT_LG * 2.6)
        .min(inner.height)
        .min(inner.width * 0.5)
        .round();
    let avatar = centered(
        rect(inner.x, inner.y, avatar_size, inner.height),
        avatar_size,
        avatar_size,
    );
    if let Some(texture) = image_texture(canvas, config.avatar_path.as_deref(), avatar) {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = avatar_size * 0.5;
        image.draw(canvas, avatar);
        canvas.hit("avatar", avatar, painter.interaction.state("avatar"));
    }
    let user_and_host = if config.host.is_empty() {
        String::new()
    } else {
        format!("{}@{}", config.username, config.host)
    };
    let metadata = [
        user_and_host.as_str(),
        config.uptime.as_str(),
        config.version.as_str(),
        config.compositor_label.as_str(),
    ];
    let title_h = painter
        .px(Style::FONT_SIZE_TITLE * 1.12 + Style::SPACE_SM)
        .round();
    let caption_h = painter
        .px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS + Style::SPACE_XS * 0.25)
        .round();
    let gap = painter.px(Style::SPACE_XS * 0.5);
    let count = metadata.iter().filter(|value| !value.is_empty()).count();
    let stack = centered(
        inner,
        inner.width,
        title_h + (caption_h + gap) * count as f32,
    );
    let x = right(avatar) + pad;
    let width = right(inner) - x;
    let mut y = stack.y;
    let entries = std::iter::once((
        config.username.as_str(),
        Style::FONT_SIZE_TITLE * 1.12,
        700,
        ColorRole::OnSurface,
        title_h,
        0.42,
    ))
    .chain(
        metadata
            .into_iter()
            .filter(|value| !value.is_empty())
            .map(|value| {
                (
                    value,
                    Style::FONT_SIZE_CAPTION,
                    400,
                    ColorRole::OnSurfaceVariant,
                    caption_h,
                    0.36,
                )
            }),
    );
    canvas.clipped(area, 0.0, |canvas| {
        for (text, size, weight, role, height, alpha) in entries {
            let label = painter.label(canvas, text, size, weight, role);
            let mut shadow = label.clone();
            shadow.color = Some(canvas.color(ColorRole::Shadow).multiply_alpha(alpha));
            shadow.draw(canvas, rect(x, y + painter.px(1.0), width, height));
            label.draw(canvas, rect(x, y, width, height));
            y += height + gap;
        }
    });
}

fn home_media(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    area: Rect,
) {
    home_card(canvas, painter, area, "tab:media", false);
    let pad = painter.px(Style::SPACE_MD);
    let inner = inset(area, pad, pad);
    let side = inner.height.min(inner.width * 0.5);
    let art = rect(inner.x, inner.y, side, side);
    if let Some(texture) = image_texture(canvas, state.media_art, art) {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = canvas.theme.radius(Style::RADIUS_LG);
        image.draw(canvas, art);
    } else {
        canvas.glyph(
            art,
            "disc",
            side * 0.55,
            canvas.color(ColorRole::OnSurfaceVariant),
        );
    }
    let x = right(art) + painter.px(Style::SPACE_SM);
    let text = centered(
        rect(x, inner.y, right(inner) - x, inner.height),
        right(inner) - x,
        painter.px(Style::CONTROL_HEIGHT_LG),
    );
    let title = if state.model.media_title.is_empty() {
        "Nothing Playing"
    } else {
        &state.model.media_title
    };
    let status = if !state.model.media_artist.is_empty() {
        &state.model.media_artist
    } else if state.model.media_playing {
        "Playing"
    } else {
        "Idle"
    };
    let mut name = painter.label(
        canvas,
        title,
        Style::FONT_SIZE_BODY * 0.95,
        400,
        ColorRole::OnSurface,
    );
    name.ellipsis = true;
    name.draw(canvas, rect(text.x, text.y, text.width, text.height * 0.5));
    painter
        .label(
            canvas,
            status,
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurfaceVariant,
        )
        .draw(
            canvas,
            rect(
                text.x,
                text.y + text.height * 0.5,
                text.width,
                text.height * 0.5,
            ),
        );
}

fn legacy_clock_date(date: &str, year: impl FnOnce() -> Option<String>) -> Option<String> {
    let mut parts = date.split_whitespace();
    let day = match parts.next()? {
        "Mon" => "Monday",
        "Tue" => "Tuesday",
        "Wed" => "Wednesday",
        "Thu" => "Thursday",
        "Fri" => "Friday",
        "Sat" => "Saturday",
        "Sun" => "Sunday",
        _ => return None,
    };
    let month = parts.next()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|&name| name == month)?
        + 1;
    let date = parts.next()?.parse::<u8>().ok()?;
    if !(1..=31).contains(&date) || parts.next().is_some() {
        return None;
    }
    Some(format!("{day}, {month:02}/{date:02}/{}", year()?))
}

fn current_local_year() -> Option<String> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let date = local_date_key(i64::try_from(seconds).ok()?);
    let (year, _) = date.split_once('-')?;
    Some(year.to_owned())
}

fn clock(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    area: Rect,
) {
    let id = if state.unavailable_tabs.contains(&ControlCenterTab::Weather)
        || config.hidden_tabs.contains(&ControlCenterTab::Weather)
    {
        "tab:calendar"
    } else {
        "tab:weather"
    };
    home_card(canvas, painter, area, id, false);
    let inner = inset(area, painter.px(Style::SPACE_MD), 0.0);
    let mut time = painter.label(
        canvas,
        state.time_text,
        Style::FONT_SIZE_TITLE * 1.7,
        700,
        ColorRole::Primary,
    );
    time.family = kaze_ui::TABULAR_FONT_FAMILY;
    let width = time.measure(canvas, None).width.min(inner.width);
    time.draw(canvas, rect(inner.x, inner.y, width, inner.height));
    let legacy_date = config
        .date_text
        .is_empty()
        .then(|| legacy_clock_date(&state.model.date_text, current_local_year))
        .flatten();
    let date = legacy_date
        .as_deref()
        .unwrap_or_else(|| nonempty(&config.date_text, &state.model.date_text));
    let x = inner.x
        + width
        + if width > 0.0 {
            painter.px(Style::SPACE_LG)
        } else {
            0.0
        };
    let mut date = painter.label(
        canvas,
        date,
        Style::FONT_SIZE_BODY * 0.9,
        400,
        ColorRole::OnSurface,
    );
    date.ellipsis = true;
    date.draw(canvas, rect(x, inner.y, right(inner) - x, inner.height));
}

fn heading(canvas: &mut ControlCanvas<'_>, painter: Painter<'_>, title: &str, area: Rect) -> Rect {
    let height = painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5);
    painter
        .label(
            canvas,
            title,
            Style::FONT_SIZE_TITLE,
            700,
            ColorRole::OnSurface,
        )
        .draw(canvas, rect(area.x, area.y, area.width, height));
    let y = area.y + height + painter.px(Style::SPACE_SM);
    rect(area.x, y, area.width, bottom(area) - y)
}

fn line_label(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    text: &str,
    area: Rect,
    role: ColorRole,
) {
    let mut label = painter.label(canvas, text, Style::FONT_SIZE_BODY, 400, role);
    label.ellipsis = true;
    label.draw(canvas, area);
}

fn section(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    title: &str,
    area: Rect,
    height: f32,
) -> Rect {
    let card = rect(area.x, area.y, area.width, height.min(area.height));
    painter.card(canvas, card);
    let pad = painter.px(Style::SPACE_MD);
    heading(canvas, painter, title, inset(card, pad, pad))
}

fn audio(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_SM);
    let heading_h = painter.px(Style::CONTROL_HEIGHT + Style::SPACE_XS * 0.5);
    let slider_h = painter.px(Style::CONTROL_HEIGHT);
    let row_gap = painter.px(Style::SPACE_XS);
    let card_h = 2.0 * pad + heading_h + row_gap + slider_h;
    let left_w = ((body.width - pad) * 0.5).floor();
    let right_w = body.width - pad - left_w;
    for (index, (title, fallback, device, id, mute, value, muted)) in [
        (
            "Output",
            "No output selected",
            state.output_device,
            "volume",
            "audio-mute",
            state.model.volume,
            state.model.audio_muted,
        ),
        (
            "Input",
            "No input selected",
            state.input_device,
            "mic",
            "mic-mute",
            state.model.mic_volume,
            state.model.mic_muted,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let left = (index == 0) != canvas.rtl;
        let area = rect(
            if left { body.x } else { body.x + left_w + pad },
            body.y,
            if left { left_w } else { right_w },
            card_h,
        );
        painter.card(canvas, area);
        let inner = inset(area, pad, pad);
        let button_size = painter.px(Style::CONTROL_HEIGHT_SM);
        let button_x = right(inner) - button_size;
        let title_w = button_x - gap - inner.x;
        let heading_h =
            painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5);
        painter
            .label(
                canvas,
                title,
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::OnSurface,
            )
            .draw(canvas, rect(inner.x, inner.y, title_w, heading_h));
        let mut subtitle = painter.label(
            canvas,
            device.unwrap_or(fallback),
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurfaceVariant,
        );
        subtitle.ellipsis = false;
        let subtitle_bounds = rect(
            inner.x,
            inner.y + heading_h,
            title_w,
            painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS),
        );
        draw_middle_ellipsized(canvas, subtitle, subtitle_bounds);
        let menu_id = format!("audio-device:{id}");
        audio_icon(
            canvas,
            painter,
            &menu_id,
            "dots-vertical",
            rect(button_x, inner.y + row_gap, button_size, button_size),
            device.is_none(),
            false,
        );
        let controls = rect(inner.x, bottom(inner) - slider_h, inner.width, slider_h);
        let value_w = painter.px(Style::CONTROL_HEIGHT_SM);
        let track = rect(
            controls.x,
            controls.y,
            controls.width - button_size - value_w - gap - row_gap,
            controls.height,
        );
        let disabled = device.is_none();
        let value = if disabled { 0.0 } else { value };
        let slider_id = format!("slider:{id}");
        Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(value)).draw(
            canvas,
            &slider_id,
            track,
            ControlState {
                disabled,
                ..painter.interaction.state(&slider_id)
            },
        );
        let value_label = format!("{:.0}%", value.clamp(0.0, 1.0) * 100.0);
        let mut value_label = painter.label(
            canvas,
            &value_label,
            Style::FONT_SIZE_BODY,
            700,
            ColorRole::OnSurface,
        );
        value_label.family = kaze_ui::TABULAR_FONT_FAMILY;
        value_label.align = kaze_render::scene::graph::TextAlign::End;
        value_label.draw(
            canvas,
            rect(right(track) + row_gap, controls.y, value_w, slider_h),
        );
        let glyph = match (id, muted) {
            ("volume", true) => "volume-off",
            ("volume", false) => "volume",
            (_, true) => "microphone-off",
            _ => "microphone",
        };
        audio_icon(
            canvas,
            painter,
            mute,
            glyph,
            rect(
                button_x,
                controls.y + ((slider_h - button_size) * 0.5).floor(),
                button_size,
                button_size,
            ),
            device.is_none(),
            muted,
        );
    }
    let y = body.y + card_h + pad;
    let apps = rect(body.x, y, body.width, bottom(body) - y);
    let list = section(canvas, painter, "Application Volumes", apps, apps.height);
    if state.audio_streams.is_empty() {
        let row = rect(
            list.x,
            list.y,
            list.width,
            2.0 * pad
                + painter.px(Style::CONTROL_HEIGHT
                    + Style::FONT_SIZE_TITLE
                    + 2.0 * Style::SPACE_XS
                    - Style::SPACE_XS * 0.5),
        );
        row_background(canvas, row);
        let inner = inset(row, pad, pad);
        let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS * 1.5);
        painter
            .label(
                canvas,
                "No Application Audio",
                Style::FONT_SIZE_BODY,
                700,
                ColorRole::OnSurface,
            )
            .draw(canvas, rect(inner.x, inner.y, inner.width, title_h));
        painter
            .label(
                canvas,
                "No application playback streams are currently available.",
                Style::FONT_SIZE_CAPTION,
                400,
                ColorRole::OnSurfaceVariant,
            )
            .multiline(TextWrap::Word, 2, true)
            .draw(
                canvas,
                rect(
                    inner.x,
                    inner.y + title_h + row_gap,
                    inner.width,
                    inner.height - title_h - row_gap,
                ),
            );
        return;
    }
    let row_h = painter.px(Style::CONTROL_HEIGHT_LG + Style::CONTROL_HEIGHT_SM);
    painter.scroll(
        canvas,
        "audio-scrollbar",
        list,
        rows_extent(row_h, gap, state.audio_streams.len()),
        state.scroll_offset,
        |canvas, offset| {
            for (index, stream) in state.audio_streams.iter().enumerate() {
                let Some(row) = visible_row(list, row_h, gap, index, offset) else {
                    continue;
                };
                row_background(canvas, row);
                let inner = inset(row, pad, row_gap);
                let button = painter.px(Style::CONTROL_HEIGHT_SM);
                let x = right(inner) - button;
                line_label(
                    canvas,
                    painter,
                    stream.title,
                    rect(inner.x, inner.y, inner.width, button),
                    ColorRole::OnSurface,
                );
                let id = format!("slider:app:{}", stream.id);
                Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(stream.volume)).draw(
                    canvas,
                    &id,
                    rect(
                        inner.x,
                        inner.y + button,
                        inner.width - button - gap,
                        button,
                    ),
                    painter.interaction.state(&id),
                );
                audio_icon(
                    canvas,
                    painter,
                    &format!("app-mute:{}", stream.id),
                    if stream.muted { "volume-off" } else { "volume" },
                    rect(x, inner.y + button, button, button),
                    false,
                    stream.muted,
                );
            }
        },
    );
}

fn draw_middle_ellipsized(
    canvas: &mut ControlCanvas<'_>,
    mut label: kaze_ui::kit_controls::Label<'_>,
    area: Rect,
) {
    if label.measure(canvas, None).width <= area.width {
        label.draw(canvas, area);
        return;
    }
    let mut boundaries: Vec<_> = label.text.char_indices().map(|(i, _)| i).collect();
    boundaries.push(label.text.len());
    let count = boundaries.len() - 1;
    for n in (0..count).rev() {
        let front = n.div_ceil(2);
        let back = count - n / 2;
        let text = format!(
            "{}\u{2026}{}",
            &label.text[..boundaries[front]],
            &label.text[boundaries[back]..]
        );
        let shortened = kaze_ui::kit_controls::Label {
            text: &text,
            ..label
        };
        if shortened.measure(canvas, None).width <= area.width {
            shortened.draw(canvas, area);
            return;
        }
    }
    label.ellipsis = true;
    label.draw(canvas, area);
}

fn audio_icon(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    id: &str,
    glyph: &str,
    area: Rect,
    disabled: bool,
    active: bool,
) {
    kaze_ui::kit_controls::Button {
        leading: Some(glyph),
        glyph_size: Some(painter.px(Style::BASE_GLYPH_SIZE)),
        state: ControlState {
            disabled,
            ..painter.interaction.state(id)
        },
        ..kaze_ui::kit_controls::Button::new(
            id,
            "",
            if active {
                ButtonVariant::TabActive
            } else {
                ButtonVariant::Tonal
            },
        )
    }
    .draw(canvas, area);
}

fn rows_extent(height: f32, gap: f32, count: usize) -> f32 {
    count as f32 * height + count.saturating_sub(1) as f32 * gap
}

fn visible_row(view: Rect, height: f32, gap: f32, index: usize, offset: f32) -> Option<Rect> {
    let y = view.y + index as f32 * (height + gap) - offset;
    (y < bottom(view) && y + height > view.y).then(|| rect(view.x, y, view.width, height))
}

fn row_background(canvas: &mut ControlCanvas<'_>, row: Rect) {
    canvas.rect(
        row,
        canvas.theme.radius(Style::RADIUS_MD),
        canvas.color(ColorRole::Surface),
    );
}

fn network(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let button = painter.px(Style::CONTROL_HEIGHT_SM);
    let title_h = painter.px(Style::CONTROL_HEIGHT_LG + Style::SPACE_XS * 0.5);
    let available = state.network_available
        || !state.network_details.is_empty()
        || !state.access_points.is_empty();
    let height = title_h + if available { button } else { 0.0 };
    let details = section(canvas, painter, "Current Connection", body, height);
    if available {
        let message = nonempty(&state.model.network_status, "Not connected");
        let status = if state.network_details.is_empty() {
            message
        } else {
            state.network_details
        };
        line_label(
            canvas,
            painter,
            status,
            details,
            ColorRole::OnSurfaceVariant,
        );
    }
    let y = body.y + height + pad;
    if !available {
        line_label(
            canvas,
            painter,
            "Network service unavailable",
            rect(
                body.x,
                y,
                body.width,
                painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS * 1.5),
            ),
            ColorRole::OnSurfaceVariant,
        );
        return;
    }
    let row = rect(body.x, y, body.width, button);
    line_label(canvas, painter, "Wi-Fi", row, ColorRole::OnSurface);
    draw_toggle(
        canvas,
        painter,
        "wifi",
        rect(
            right(row) - painter.px(Style::CONTROL_HEIGHT_LG),
            row.y,
            painter.px(Style::CONTROL_HEIGHT_LG),
            row.height,
        ),
        state.model.wifi,
        false,
    );
    let list = rect(
        body.x,
        bottom(row) + pad,
        body.width,
        bottom(body) - bottom(row) - pad,
    );
    let height = painter.px(Style::CONTROL_HEIGHT_LG);
    let mut aps: Vec<_> = state.access_points.iter().collect();
    aps.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then((b.signal / 20).cmp(&(a.signal / 20)))
            .then(a.ssid.cmp(b.ssid))
    });
    painter.scroll(
        canvas,
        "network-scrollbar",
        list,
        rows_extent(height, pad, aps.len()),
        state.scroll_offset,
        |canvas, offset| {
            for (index, ap) in aps.into_iter().enumerate() {
                let Some(row) = visible_row(list, height, pad, index, offset) else {
                    continue;
                };
                let signal = format!("{}%", ap.signal.min(100));
                let glyph = match ap.signal {
                    0..=19 => "wifi-0",
                    20..=39 => "wifi-1",
                    40..=59 => "wifi-2",
                    _ => "wifi",
                };
                let metric = if ap.secure {
                    format!("Secure  {signal}")
                } else {
                    signal
                };
                list_row(
                    canvas,
                    painter,
                    row,
                    &format!("ap:{}", ap.id),
                    glyph,
                    ap.ssid,
                    &metric,
                    ap.connected,
                );
            }
        },
    );
}

fn bluetooth(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_SM);
    let side = painter.px(Style::CONTROL_HEIGHT_SM);
    let card = rect(body.x, body.y, body.width, 2.0 * (pad + side) + gap);
    painter.card(canvas, card);
    let inner = inset(card, pad, pad);
    let toggle_w = painter.px(Style::CONTROL_HEIGHT_LG - Style::SPACE_XS);
    let toggle_x = right(inner) - toggle_w;
    let adapter = state.bluetooth_adapter_present;
    let enabled = adapter != Some(false) && state.model.bluetooth;
    let refresh_width = painter.px(Style::BASE_GLYPH_SIZE + 2.0 * Style::SPACE_XS);
    for (index, (id, label, checked)) in [
        ("bluetooth", "Bluetooth", enabled),
        (
            "bluetooth-discoverable",
            "Discoverable by nearby devices",
            state.bluetooth_discoverable,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = inner.y + index as f32 * (side + gap);
        let text_w = toggle_x - gap - inner.x - if index == 0 { refresh_width + gap } else { 0.0 };
        line_label(
            canvas,
            painter,
            label,
            rect(inner.x, y, text_w, side),
            ColorRole::OnSurface,
        );
        let bounds = rect(toggle_x, y, toggle_w, side);
        let unknown_off = index == 0 && adapter.is_none() && !enabled;
        let input = painter.interaction.state(id);
        let quiet = unknown_off && !input.hovered && !input.focused && !input.pressed;
        let disabled = adapter == Some(false) || (!enabled && index > 0);
        draw_toggle(canvas, painter, id, bounds, checked, disabled || quiet);
        if quiet {
            let track = ToggleSize::Md
                .geometry(Point::default(), canvas.theme, 0.0, canvas.rtl)
                .track;
            canvas.hit(id, centered(bounds, track.width, track.height), input);
        }
    }
    let scan = centered(
        rect(toggle_x - gap - refresh_width, inner.y, refresh_width, side),
        refresh_width,
        refresh_width,
    );
    if state.bluetooth_scanning && enabled {
        Spinner {
            elapsed_ms: state.scan_elapsed_ms,
            size: painter.px(Style::BASE_GLYPH_SIZE),
            ..Spinner::default()
        }
        .draw(canvas, scan);
    } else {
        Button {
            leading: Some("refresh"),
            glyph_size: Some(painter.px(Style::BASE_GLYPH_SIZE)),
            padding_x: Some(painter.px(Style::SPACE_XS)),
            radii: Some(Radii::uniform(canvas.theme.radius(Style::RADIUS_SM))),
            state: ControlState {
                disabled: !enabled,
                ..painter.interaction.state("bluetooth-scan")
            },
            ..Button::new("bluetooth-scan", "", ButtonVariant::Ghost)
        }
        .draw(canvas, scan);
    }
    let y = bottom(card) + pad;
    let list = rect(body.x, y, body.width, bottom(body) - y);
    if !enabled || state.bluetooth_devices.is_empty() {
        let status = if !enabled {
            "Bluetooth is off"
        } else if state.bluetooth_scanning {
            "Scanning for devices..."
        } else {
            "No Bluetooth devices"
        };
        line_label(
            canvas,
            painter,
            status,
            rect(
                list.x,
                list.y,
                list.width,
                painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS * 1.5),
            ),
            ColorRole::OnSurfaceVariant,
        );
        return;
    }
    let mut devices: Vec<_> = state.bluetooth_devices.iter().collect();
    devices.sort_by(|a, b| a.state.cmp(&b.state).then(a.title.cmp(b.title)));
    let height = painter.px(Style::CONTROL_HEIGHT_LG);
    painter.scroll(
        canvas,
        "bluetooth-scrollbar",
        list,
        rows_extent(height, pad, devices.len()),
        state.scroll_offset,
        |canvas, offset| {
            for (index, device) in devices.into_iter().enumerate() {
                let Some(row) = visible_row(list, height, pad, index, offset) else {
                    continue;
                };
                let status = match device.state {
                    BluetoothDeviceState::Connected => "Connected",
                    BluetoothDeviceState::Paired => "Paired",
                    BluetoothDeviceState::Available => "Available",
                };
                let detail = device.battery.map_or_else(
                    || status.to_owned(),
                    |percent| format!("{status}  {}%", percent.min(100)),
                );
                list_row(
                    canvas,
                    painter,
                    row,
                    &format!("device:{}", device.id),
                    nonempty(device.glyph, "bluetooth"),
                    device.title,
                    &detail,
                    device.state == BluetoothDeviceState::Connected,
                );
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn list_row(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    row: Rect,
    id: &str,
    glyph: &str,
    label: &str,
    detail: &str,
    active: bool,
) {
    let input = painter.interaction.state(id);
    let radius = canvas.theme.radius(Style::RADIUS_MD);
    row_background(canvas, row);
    if input.hovered || input.focused {
        canvas.border(
            row,
            radius,
            canvas.color(ColorRole::Hover),
            Style::BORDER_WIDTH,
        );
    }
    canvas.hit(id, row, input);
    let pad = painter.px(Style::SPACE_MD);
    let size = painter.px(Style::BASE_GLYPH_SIZE);
    let icon = rect(row.x + pad, row.y, size, row.height);
    canvas.glyph(icon, glyph, size, canvas.color(ColorRole::OnSurface));
    let caption = painter.label(
        canvas,
        detail,
        Style::FONT_SIZE_CAPTION,
        400,
        ColorRole::OnSurfaceVariant,
    );
    let width = caption.measure(canvas, None).width.min(row.width * 0.4);
    let x = right(row) - pad - width;
    caption.draw(canvas, rect(x, row.y, width, row.height));
    let mut text = painter.label(
        canvas,
        label,
        Style::FONT_SIZE_BODY,
        if active { 700 } else { 400 },
        ColorRole::OnSurface,
    );
    let text_x = right(icon) + pad;
    text.ellipsis = true;
    text.draw(canvas, rect(text_x, row.y, x - pad - text_x, row.height));
}

fn nonempty<'a>(text: &'a str, default: &'a str) -> &'a str {
    if text.is_empty() {
        default
    } else {
        text
    }
}

fn draw_toggle(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    id: &str,
    bounds: Rect,
    checked: bool,
    disabled: bool,
) {
    let geometry = ToggleSize::Md.geometry(Point { x: 0.0, y: 0.0 }, canvas.theme, 0.0, canvas.rtl);
    let area = centered(bounds, geometry.track.width, geometry.track.height);
    Toggle::new(ToggleSize::Md, checked).draw(
        canvas,
        id,
        Point {
            x: area.x,
            y: area.y,
        },
        ControlState {
            disabled,
            ..painter.interaction.state(id)
        },
    );
}

fn power(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let side = painter.px(Style::CONTROL_HEIGHT_SM);
    let mut card = body;
    if let Some(percent) = state.model.battery_percent {
        let battery_h = 3.0 * pad
            + side
            + painter.px(Style::SLIDER_TRACK_HEIGHT)
            + if state.battery_details.is_empty() {
                0.0
            } else {
                side
            };
        let area = rect(card.x, card.y, card.width, battery_h);
        painter.card(canvas, area);
        let inner = inset(area, pad, pad);
        let glyph = if state.model.battery_charging {
            "battery-charging"
        } else {
            "battery"
        };
        canvas.glyph(
            rect(inner.x, inner.y, side, side),
            glyph,
            painter.px(Style::FONT_SIZE_TITLE),
            canvas.color(ColorRole::OnSurface),
        );
        let level = format!("{}%", percent.min(100));
        let mut level_label = painter.label(
            canvas,
            &level,
            Style::FONT_SIZE_TITLE,
            700,
            ColorRole::OnSurface,
        );
        level_label.family = kaze_ui::TABULAR_FONT_FAMILY;
        level_label.draw(
            canvas,
            rect(inner.x + side, inner.y, inner.width * 0.5 - side, side),
        );
        let status = if state.model.battery_charging {
            "Charging"
        } else {
            "On battery"
        };
        let mut label = painter.label(
            canvas,
            status,
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurfaceVariant,
        );
        label.align = kaze_render::scene::graph::TextAlign::End;
        label.draw(
            canvas,
            rect(
                inner.x + inner.width * 0.5,
                inner.y,
                inner.width * 0.5,
                side,
            ),
        );
        let track = rect(
            inner.x,
            inner.y + side + pad,
            inner.width,
            painter.px(Style::SLIDER_TRACK_HEIGHT),
        );
        ProgressBar {
            progress: Progress::Determinate(f32::from(percent.min(100)) / 100.0),
            ..ProgressBar::default()
        }
        .draw(canvas, track);
        if !state.battery_details.is_empty() {
            line_label(
                canvas,
                painter,
                state.battery_details,
                rect(inner.x, bottom(track), inner.width, side),
                ColorRole::OnSurfaceVariant,
            );
        }
        card.y = bottom(area) + pad;
        card.height = (bottom(body) - card.y).max(0.0);
    }
    let profiles = if state.power_profiles.is_empty() && !state.model.power_profile_name.is_empty()
    {
        &["Power Saver", "Balanced", "Performance"][..]
    } else {
        state.power_profiles
    };
    if profiles.is_empty() {
        return;
    }
    let name = &state.model.power_profile_name;
    let active = profiles
        .iter()
        .position(|profile| {
            profile.eq_ignore_ascii_case(name)
                || profile.replace(' ', "-").eq_ignore_ascii_case(name)
        })
        .unwrap_or(0);
    let input = section(
        canvas,
        painter,
        "Power Profiles",
        card,
        4.0 * pad + painter.px(Style::CONTROL_HEIGHT_SM + Style::CONTROL_HEIGHT),
    );
    painter.segments(
        canvas,
        "profile",
        rect(
            input.x,
            input.y,
            input.width,
            painter.px(Style::CONTROL_HEIGHT),
        ),
        profiles,
        active,
        false,
    );
}

fn notifications(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let height = painter.px(Style::CONTROL_HEIGHT);
    let filters = rect(body.x, body.y, body.width, height);
    let period = state.notification_period;
    let op_start = canvas.ops.len();
    painter.segments(
        canvas,
        "notification-filter",
        filters,
        &["All", "Today", "Yesterday", "Older"],
        period as usize,
        false,
    );
    for op in &mut canvas.ops[op_start..] {
        if let PaintOp::Text { payload, .. } = op {
            payload.font_size = painter.px(Style::FONT_SIZE_CAPTION);
        }
    }
    let y = bottom(filters) + pad;
    let list = rect(body.x, y, body.width, bottom(body) - y);
    let history: Vec<_> = state
        .notifications
        .iter()
        .filter(|entry| period == NotificationPeriod::All || entry.period == period)
        .collect();
    let row_h = painter.px(Style::CONTROL_HEIGHT_SM * 2.0 + Style::SPACE_LG);
    if history.is_empty() {
        let (title, message) = if state.notifications.is_empty() {
            ("No Notifications", "Recent notifications will show here.")
        } else {
            (
                "No Matching Notifications",
                "No notifications match this time filter.",
            )
        };
        let area = rect(list.x, list.y, list.width, row_h);
        painter.card(canvas, area);
        let vpad = painter.px(Style::SPACE_LG);
        let inner = inset(area, pad, vpad);
        let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS * 1.5);
        painter
            .label(
                canvas,
                title,
                Style::FONT_SIZE_BODY,
                700,
                ColorRole::OnSurface,
            )
            .draw(canvas, rect(inner.x, inner.y, inner.width, title_h));
        let y = inner.y + title_h + painter.px(Style::SPACE_SM);
        line_label(
            canvas,
            painter,
            message,
            rect(inner.x, y, inner.width, bottom(inner) - y),
            ColorRole::OnSurfaceVariant,
        );
        return;
    }
    painter.scroll(
        canvas,
        "notifications-scrollbar",
        list,
        rows_extent(row_h, pad, history.len()),
        state.scroll_offset,
        |canvas, offset| {
            for (index, entry) in history.into_iter().enumerate() {
                let Some(row) = visible_row(list, row_h, pad, index, offset) else {
                    continue;
                };
                painter.card(canvas, row);
                let id = format!("notification:{}", entry.id);
                canvas.hit(&id, row, painter.interaction.state(&id));
                let inner = inset(row, pad, pad);
                let side = painter.px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS);
                canvas.glyph(
                    rect(inner.x, inner.y, side, inner.height),
                    nonempty(entry.glyph, "bell"),
                    painter.px(TAB_GLYPH),
                    canvas.color(ColorRole::OnSurfaceVariant),
                );
                let x = inner.x + side + pad;
                let width = right(inner) - x;
                let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                painter
                    .label(
                        canvas,
                        nonempty(entry.title, "Untitled"),
                        Style::FONT_SIZE_BODY,
                        700,
                        ColorRole::OnSurface,
                    )
                    .draw(canvas, rect(x, inner.y, width, title_h));
                painter
                    .label(
                        canvas,
                        entry.body,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    )
                    .multiline(TextWrap::WordOrGlyph, 2, true)
                    .draw(
                        canvas,
                        rect(x, inner.y + title_h, width, inner.height - title_h),
                    );
            }
        },
    );
}

fn extra_tab(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    tab: ControlCenterTab,
    body: Rect,
) {
    let side = painter.px(Style::CONTROL_HEIGHT_LG);
    let pad = painter.px(Style::SPACE_MD);
    let track_h = painter.px(Style::SLIDER_TRACK_HEIGHT);
    match tab {
        ControlCenterTab::System => {
            let w = ((body.width - pad) * 0.5).floor();
            for (index, (name, value)) in [
                ("CPU", state.model.cpu_percent),
                ("Memory", state.model.ram_percent),
            ]
            .into_iter()
            .enumerate()
            {
                let area = rect(body.x + index as f32 * (w + pad), body.y, w, body.height);
                let rest = section(canvas, painter, name, area, 2.0 * side + pad);
                let value = (value / 100.0).clamp(0.0, 1.0);
                ProgressBar {
                    progress: Progress::Determinate(value),
                    ..ProgressBar::default()
                }
                .draw(canvas, rect(rest.x, rest.y, rest.width, track_h));
                line_label(
                    canvas,
                    painter,
                    &format!("{:.0}%", value * 100.0),
                    rect(rest.x, rest.y + track_h, rest.width, rest.height - track_h),
                    ColorRole::OnSurfaceVariant,
                );
            }
        }
        ControlCenterTab::Monitor => {
            let rest = section(
                canvas,
                painter,
                "Display Brightness",
                body,
                2.0 * side + pad,
            );
            Slider::new(
                ValueRange::new(0.0, 1.0, 0.01),
                f64::from(state.model.brightness),
            )
            .draw(
                canvas,
                "slider:brightness",
                rest,
                painter.interaction.state("slider:brightness"),
            );
        }
        ControlCenterTab::Media => {
            let rest = section(canvas, painter, "Now Playing", body, body.height);
            let width = (rest.width * 0.52).min(rest.height - 2.0 * side).max(0.0);
            let art = rect(centered(rest, width, width).x, rest.y + pad, width, width);
            if let Some(texture) = image_texture(canvas, state.media_art, art) {
                let mut image = Image::new(&texture, ImageFitMode::Cover);
                image.style.radius = canvas.theme.radius(Style::RADIUS_XL);
                image.draw(canvas, art);
            } else {
                canvas.glyph(
                    art,
                    "disc",
                    art.width * 0.55,
                    canvas.color(ColorRole::OnSurfaceVariant),
                );
            }
            let y = bottom(art) + pad;
            let title = nonempty(&state.model.media_title, "Nothing Playing");
            centered_label(painter.label(
                canvas,
                title,
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            ))
            .draw(canvas, rect(rest.x, y, rest.width, side));
            centered_label(painter.label(
                canvas,
                &state.model.media_artist,
                Style::FONT_SIZE_CAPTION,
                400,
                ColorRole::OnSurfaceVariant,
            ))
            .draw(canvas, rect(rest.x, y + side, rest.width, side * 0.5));
            let x = centered(rest, 3.0 * side + 2.0 * pad, side).x;
            for (index, (id, glyph)) in [
                ("media-prev", "player-skip-back"),
                (
                    "media-transport",
                    if state.model.media_playing {
                        "player-pause"
                    } else {
                        "player-play"
                    },
                ),
                ("media-next", "player-skip-forward"),
            ]
            .into_iter()
            .enumerate()
            {
                painter.icon(
                    canvas,
                    id,
                    glyph,
                    rect(x + index as f32 * (side + pad), y + 1.5 * side, side, side),
                    if index == 1 {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    },
                );
            }
        }
        ControlCenterTab::Calendar => {
            let rest = section(canvas, painter, "Today", body, 2.0 * side + pad);
            line_label(
                canvas,
                painter,
                nonempty(&config.date_text, &state.model.date_text),
                rest,
                ColorRole::OnSurface,
            );
            let y = body.y + 2.0 * side + 2.0 * pad;
            let rest = section(
                canvas,
                painter,
                "Events",
                rect(body.x, y, body.width, bottom(body) - y),
                2.0 * side + pad,
            );
            line_label(
                canvas,
                painter,
                "No upcoming events",
                rest,
                ColorRole::OnSurfaceVariant,
            );
        }
        ControlCenterTab::Weather => {
            let rest = section(
                canvas,
                painter,
                "Current Conditions",
                body,
                3.0 * side + pad,
            );
            let glyph = rect(rest.x, rest.y, side, side);
            canvas.glyph(
                glyph,
                "weather-cloud-sun",
                side * 0.75,
                canvas.color(ColorRole::Primary),
            );
            let message = nonempty(&state.model.weather_temp, "No weather data");
            painter
                .label(
                    canvas,
                    message,
                    Style::FONT_SIZE_TITLE * 1.7,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(
                    canvas,
                    rect(right(glyph) + pad, rest.y, rest.width - side - pad, side),
                );
            line_label(
                canvas,
                painter,
                &state.model.weather_desc,
                rect(rest.x, rest.y + side, rest.width, side),
                ColorRole::OnSurfaceVariant,
            );
        }
        ControlCenterTab::ScreenTime => {
            painter.segments(
                canvas,
                "screen-time-range",
                rect(body.x, body.y, body.width, side),
                &["Today", "3 days", "14 days"],
                state.screen_time_range,
                true,
            );
            let y = body.y + side + pad;
            let rest = section(
                canvas,
                painter,
                "Usage",
                rect(body.x, y, body.width, bottom(body) - y),
                2.0 * side + pad,
            );
            line_label(
                canvas,
                painter,
                nonempty(state.screen_time_text, "No usage data"),
                rest,
                ColorRole::OnSurfaceVariant,
            );
        }
        _ => {}
    }
}
