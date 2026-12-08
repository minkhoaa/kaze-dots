use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kaze_calendar::calendar_reminders::local_date_key;
use kaze_render::core::styles::{
    ColorF, FillStyle, GradientStop, ImageFitMode, ImageScrim, Radii, RectStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::{load_scaled_image_texture, PaintOp, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, Image, Progress, ProgressBar, Slider,
    SliderMetrics, Spinner, TextInput, TextInputStyle, Toggle, ToggleSize, ValueRange,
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
pub(super) const TABS: [ControlCenterTab; 13] = [
    ControlCenterTab::Home,
    ControlCenterTab::System,
    ControlCenterTab::Media,
    ControlCenterTab::Audio,
    ControlCenterTab::Power,
    ControlCenterTab::Network,
    ControlCenterTab::Bluetooth,
    ControlCenterTab::Notifications,
    ControlCenterTab::Capture,
    ControlCenterTab::Monitor,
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

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HomeShortcutConfig {
    pub id: String,
    pub label: String,
    pub glyph: String,
    pub active: bool,
    pub forced: bool,
    pub subtitle: String,
}

#[derive(Clone, Debug)]
pub struct ControlCenterRenderConfig {
    pub width: f32,
    pub height: f32,
    pub sidebar: SidebarMode,
    pub sidebar_section_mode: Option<SidebarMode>,
    pub hidden_tabs: Vec<ControlCenterTab>,
    pub sidebar_order: Vec<ControlCenterTab>,
    pub shadow_enabled: bool,
    pub border_width: f32,
    pub show_shortcut_labels: bool,
    pub show_session_button: bool,
    pub show_avatar_border: bool,
    pub shortcuts: Vec<HomeShortcutConfig>,
    pub calendar_show_week_numbers: bool,
    pub calendar_first_weekday: usize,
    pub media_show_visualizer: bool,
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
            height: 520.0,
            sidebar: SidebarMode::Compact,
            sidebar_section_mode: None,
            hidden_tabs: Vec::new(),
            sidebar_order: Vec::new(),
            shadow_enabled: true,
            border_width: 1.5,
            show_shortcut_labels: true,
            show_session_button: true,
            show_avatar_border: false,
            shortcuts: Vec::new(),
            calendar_show_week_numbers: false,
            calendar_first_weekday: 0,
            media_show_visualizer: true,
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

pub fn slider_fraction_for_x(x: f32, bounds: Rect, rtl: bool) -> Option<f32> {
    SliderMetrics::track_fraction_for_x(x, bounds, rtl)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AudioDevice<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub is_default: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioMenuTarget<'a> {
    Output,
    Input,
    Stream(&'a str),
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
    pub saved: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VpnConnection<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub active: bool,
    pub kind: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ModemInfo<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub operator: &'a str,
    pub signal: u8,
    pub enabled: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkPasswordPrompt<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub identity_input: Option<&'a TextInput>,
    pub input: Option<&'a TextInput>,
    pub password: &'a str,
    pub revealed: bool,
    pub error: &'a str,
    pub is_enterprise: bool,
    pub username: &'a str,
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
pub enum BluetoothPairingKind {
    #[default]
    ConfirmPin,
    DisplayPin,
    RequestPin,
    RequestPasskey,
    Authorize,
}

#[derive(Clone, Debug, Default)]
pub struct BluetoothPairingPrompt<'a> {
    pub id: &'a str,
    pub device_name: &'a str,
    pub kind: BluetoothPairingKind,
    pub pin: &'a str,
    pub input: Option<&'a TextInput>,
    pub response: &'a str,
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

#[derive(Clone, Copy, Debug, Default)]
pub struct NotificationMeta<'a> {
    pub id: &'a str,
    pub app_name: &'a str,
    pub timestamp_text: &'a str,
    pub icon: Option<&'a Texture>,
    pub actions: &'a [(&'a str, &'a str)],
    pub expanded: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MonitorDisplay<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub brightness: f32,
    pub controllable: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PeripheralBattery<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub percent: u8,
    pub charging: bool,
    pub glyph: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemDisk<'a> {
    pub mount: &'a str,
    pub used_percent: f32,
    pub detail: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DashboardProcess<'a> {
    pub pid: u32,
    pub name: &'a str,
    pub cpu_percent: f32,
    pub ram_mb: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WeatherForecastRow<'a> {
    pub label: &'a str,
    pub glyph: &'a str,
    pub temp: &'a str,
    pub detail: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScreenTimeApp<'a> {
    pub app_id: &'a str,
    pub name: &'a str,
    pub duration_text: &'a str,
    pub fraction: f32,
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
    pub media_players: &'a [&'a str],
    pub active_media_player: &'a str,
    pub media_shuffle: bool,
    pub media_loop: &'a str,
    pub media_position_us: i64,
    pub media_length_us: i64,
    pub media_spectrum: &'a [f32],
    pub output_device: Option<&'a str>,
    pub input_device: Option<&'a str>,
    pub output_devices: &'a [AudioDevice<'a>],
    pub input_devices: &'a [AudioDevice<'a>],
    pub audio_device_menu: Option<AudioMenuTarget<'a>>,
    pub volume_overdrive: bool,
    pub audio_streams: &'a [AudioStream<'a>],
    pub audio_effects_profiles: &'a [&'a str],
    pub active_audio_effects: &'a str,
    pub audio_effects_input_profiles: &'a [&'a str],
    pub active_audio_effects_input: &'a str,
    pub monitors: &'a [MonitorDisplay<'a>],
    pub monitor_subtitles: &'a [&'a str],
    pub monitor_disabled_reasons: &'a [&'a str],
    pub minimum_brightness: f32,
    pub calendar_events: &'a [&'a str],
    pub calendar_year: i32,
    pub calendar_month: u8,
    pub calendar_today: Option<u8>,
    pub calendar_selected_day: Option<u8>,
    pub calendar_event_days: &'a [u8],
    pub network_available: bool,
    pub network_details: &'a str,
    pub network_scanning: bool,
    pub access_points: &'a [NetworkAccessPoint<'a>],
    pub vpns: &'a [VpnConnection<'a>],
    pub modems: &'a [ModemInfo<'a>],
    pub network_password_prompt: Option<NetworkPasswordPrompt<'a>>,
    pub bluetooth_adapter_present: Option<bool>,
    pub bluetooth_discoverable: bool,
    pub bluetooth_scanning: bool,
    pub bluetooth_scan_remaining_secs: Option<u8>,
    pub bluetooth_devices: &'a [BluetoothDevice<'a>],
    pub bluetooth_pairing: Option<BluetoothPairingPrompt<'a>>,
    pub power_profiles: &'a [&'a str],
    pub battery_details: &'a str,
    pub battery_health_percent: Option<u8>,
    pub battery_cycles: Option<u32>,
    pub charge_threshold_supported: bool,
    pub charge_threshold_enabled: bool,
    pub charge_threshold_percent: Option<u8>,
    pub peripheral_batteries: &'a [PeripheralBattery<'a>],
    pub performance_inhibited: &'a str,
    pub notification_period: NotificationPeriod,
    pub notifications: &'a [NotificationEntry<'a>],
    pub notification_meta: &'a [NotificationMeta<'a>],
    pub notifications_grouped: bool,
    pub collapsed_notification_apps: &'a [&'a str],
    pub muted_notification_apps: &'a [&'a str],
    pub replying_notification_id: Option<u32>,
    pub reply_input: Option<&'a TextInput>,
    pub cpu_history: &'a [f32],
    pub cpu_cores: &'a [f32],
    pub ram_history: &'a [f32],
    pub gpu_percent: Option<f32>,
    pub gpu_history: &'a [f32],
    pub gpu_temp_c: Option<f32>,
    pub gpu_vram_detail: &'a str,
    pub cpu_temp_c: Option<f32>,
    pub cpu_freq_ghz: Option<f32>,
    pub ram_detail: &'a str,
    pub swap_percent: Option<f32>,
    pub load_avg: &'a str,
    pub net_rx_rate: &'a str,
    pub net_tx_rate: &'a str,
    pub disks: &'a [SystemDisk<'a>],
    pub top_processes: &'a [DashboardProcess<'a>],
    pub process_sort_ram: bool,
    pub service_health: &'a [(&'a str, bool)],
    pub recording_active: bool,
    pub recording_label: &'a str,
    pub sharing_active: bool,
    pub sharing_label: &'a str,
    pub weather_location: &'a str,
    pub weather_glyph: &'a str,
    pub weather_feels_like: &'a str,
    pub weather_humidity: &'a str,
    pub weather_wind: &'a str,
    pub weather_forecast_mode: usize,
    pub weather_daily: &'a [WeatherForecastRow<'a>],
    pub weather_hourly: &'a [WeatherForecastRow<'a>],
    pub screen_time_range: usize,
    pub screen_time_text: &'a str,
    pub screen_time_total: &'a str,
    pub screen_time_apps: &'a [ScreenTimeApp<'a>],
    pub screen_time_bars: &'a [(&'a str, f32)],
    pub timer_active: bool,
    pub timer_paused: bool,
    pub timer_remaining_secs: u64,
    pub timer_total_secs: u64,
    pub timer_label: &'a str,
    pub timer_dnd: bool,
    pub scan_elapsed_ms: f32,
    pub tab_offset_y: f32,
    pub tab_fade: f32,
    pub sidebar_indicator: Option<f32>,
    pub popup_progress: Option<f32>,
    pub now_ms: u64,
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
                config,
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
        ControlCenterTab::Capture => "video",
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
    let mode = if state.model.active_tab == ControlCenterTab::Home {
        config.sidebar
    } else {
        config.sidebar_section_mode.unwrap_or(config.sidebar)
    };
    if mode == SidebarMode::None {
        return 0.0;
    }
    let mut tabs = vec![ControlCenterTab::Home];
    for &tab in config.sidebar_order.iter().chain(&TABS) {
        if !tabs.contains(&tab)
            && !state.unavailable_tabs.contains(&tab)
            && !config.hidden_tabs.contains(&tab)
        {
            tabs.push(tab);
        }
    }
    let mut side = painter.px(Style::CONTROL_HEIGHT_SM);
    let pad = painter.px(Style::SPACE_MD);
    let mut gap = if tabs.len() >= 13 {
        painter.px(2.0)
    } else {
        painter.px(Style::SPACE_XS)
    };
    let avail = (inner.height - 2.0 * pad).max(1.0);
    if tabs.len() > 1 && (side + gap) * tabs.len() as f32 - gap > avail {
        gap = painter.px(2.0);
        let fitted_side = ((avail + gap) / tabs.len() as f32 - gap).floor();
        if fitted_side >= painter.px(26.0) {
            side = fitted_side.min(side);
        }
    }
    let glyph_size = painter
        .px(TAB_GLYPH)
        .min((side - painter.px(8.0)).max(14.0));
    let full = mode == SidebarMode::Full;
    let hpad = painter.px(Style::SPACE_SM);
    let extent = ((side + gap) * tabs.len() as f32 - gap).max(0.0);
    let overflow = extent > avail;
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
            let active_visible = tabs.contains(&state.model.active_tab);
            let glide_active =
                active_visible && state.sidebar_indicator.is_some() && !tabs.is_empty();
            if let Some(glide_idx) = state
                .sidebar_indicator
                .filter(|_| active_visible && !tabs.is_empty())
            {
                let button = rect(
                    view.x + if canvas.rtl { gutter } else { 0.0 },
                    view.y + (side + gap) * glide_idx - offset,
                    view.width - gutter,
                    side,
                );
                canvas.rect(button, radius, canvas.color(ColorRole::Primary));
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
                let (fill, role) = foreground(canvas, is_active, input.hovered || input.pressed);
                if let Some(fill) = fill.filter(|_| !(is_active && glide_active)) {
                    canvas.rect(button, radius, fill);
                }
                if input.focused && *tab != state.model.active_tab {
                    canvas.border(
                        button,
                        radius,
                        canvas.color(ColorRole::Secondary),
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
    config: &ControlCenterRenderConfig,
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
        tab == ControlCenterTab::Home && config.show_session_button,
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
    let top_h = (bento_top - gap - body.y).max(0.0);
    let timer_h = painter
        .px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS * 2.0)
        .round();
    if top_h >= timer_h + gap + painter.px(72.0) {
        let prof_h = (top_h - timer_h - gap).max(0.0);
        profile(
            canvas,
            painter,
            config,
            rect(body.x, body.y, body.width, prof_h),
        );
        focus_timer_card(
            canvas,
            painter,
            state,
            rect(body.x, body.y + prof_h + gap, body.width, timer_h),
        );
    } else {
        profile(
            canvas,
            painter,
            config,
            rect(body.x, body.y, body.width, top_h),
        );
    }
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

    let power_glyph = match state.model.power_profile_name.to_ascii_lowercase().as_str() {
        "power-saver" | "powersaver" | "power saver" => "leaf",
        "performance" => "flame",
        _ => "scale",
    };
    let default_shortcuts = [
        HomeShortcutConfig {
            id: "toggle:0".to_owned(),
            label: "Wi-Fi".to_owned(),
            glyph: if state.model.wifi {
                "wifi"
            } else {
                "wifi-question"
            }
            .to_owned(),
            active: state.model.wifi,
            forced: false,
            subtitle: if state.model.wifi {
                state.model.network_status.clone()
            } else {
                String::new()
            },
        },
        HomeShortcutConfig {
            id: "toggle:1".to_owned(),
            label: "Bluetooth".to_owned(),
            glyph: if state.model.bluetooth {
                "bluetooth"
            } else {
                "bluetooth-off"
            }
            .to_owned(),
            active: state.model.bluetooth,
            forced: false,
            subtitle: String::new(),
        },
        HomeShortcutConfig {
            id: "toggle:3".to_owned(),
            label: "Caffeine".to_owned(),
            glyph: "mug".to_owned(),
            active: state.model.caffeine,
            forced: false,
            subtitle: String::new(),
        },
        HomeShortcutConfig {
            id: "toggle:4".to_owned(),
            label: if state.model.nightlight_forced {
                "Night Light (Forced)".to_owned()
            } else {
                "Night Light".to_owned()
            },
            glyph: if state.model.night_light {
                "moon"
            } else {
                "moon-off"
            }
            .to_owned(),
            active: state.model.night_light,
            forced: state.model.nightlight_forced,
            subtitle: String::new(),
        },
        HomeShortcutConfig {
            id: "toggle:2".to_owned(),
            label: "DND".to_owned(),
            glyph: if state.model.dnd { "bell-off" } else { "bell" }.to_owned(),
            active: state.model.dnd,
            forced: false,
            subtitle: String::new(),
        },
        HomeShortcutConfig {
            id: "toggle:5".to_owned(),
            label: if state.model.power_profile_name.is_empty() {
                "Power".to_owned()
            } else {
                state.model.power_profile_name.clone()
            },
            glyph: power_glyph.to_owned(),
            active: state.model.power_profile,
            forced: false,
            subtitle: String::new(),
        },
    ];
    let shortcuts: &[HomeShortcutConfig] = if config.shortcuts.is_empty() {
        &default_shortcuts
    } else {
        &config.shortcuts
    };
    let rows = shortcuts.len().clamp(1, 6).div_ceil(2).max(3);
    let cell_height = (bento_height - (rows - 1) as f32 * gap) / rows as f32;
    for (index, shortcut) in shortcuts.iter().take(6).enumerate() {
        let col = if canvas.rtl { 1 - index % 2 } else { index % 2 };
        let y = (index / 2) as f32 * (cell_height + gap);
        let area = rect(
            right + col as f32 * (cell_width + gap),
            bento_top + y.round(),
            cell_width,
            (y + cell_height).round() - y.round(),
        );
        let id = shortcut.id.as_str();
        let input = painter.interaction.state(id);
        let (fill, role) = foreground(canvas, shortcut.active, input.hovered || input.pressed);
        let radius = canvas.theme.radius(Style::RADIUS_XL);
        if let Some(fill) = fill {
            canvas.rect(area, radius, fill);
        } else {
            painter.card(canvas, area);
        }
        if shortcut.forced {
            canvas.border(
                area,
                radius,
                canvas.color(ColorRole::Secondary),
                Style::BORDER_WIDTH * 1.5,
            );
        }
        if input.focused {
            canvas.border(
                area,
                radius,
                canvas.color(ColorRole::Secondary),
                Style::FOCUS_RING_WIDTH,
            );
        }
        canvas.hit(id, area, input);
        let pad = painter.px(Style::SPACE_XS);
        let glyph_size = painter.px(Style::FONT_SIZE_TITLE * 1.35);
        let caption = if config.show_shortcut_labels {
            painter.px(Style::FONT_SIZE_MINI + Style::SPACE_XS)
        } else {
            0.0
        };
        let total_h = glyph_size
            + if config.show_shortcut_labels {
                painter.px(Style::SPACE_XS) + caption
            } else {
                0.0
            };
        let content = centered(area, area.width - 2.0 * pad, total_h);
        canvas.clipped(area, 0.0, |canvas| {
            canvas.glyph(
                rect(content.x, content.y, content.width, glyph_size),
                nonempty(&shortcut.glyph, "bolt"),
                glyph_size,
                canvas.color(role),
            );
            if config.show_shortcut_labels {
                let text = nonempty(&shortcut.subtitle, &shortcut.label);
                centered_label(painter.label(canvas, text, Style::FONT_SIZE_MINI, 400, role)).draw(
                    canvas,
                    rect(content.x, bottom(content) - caption, content.width, caption),
                );
            }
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
    let border = if state.focused {
        Some((ColorRole::Secondary, Style::FOCUS_RING_WIDTH))
    } else if state.hovered {
        Some((ColorRole::Hover, Style::BORDER_WIDTH))
    } else {
        canvas
            .theme
            .card_borders
            .then_some((ColorRole::OutlineVariant, Style::BORDER_WIDTH))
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
            border_color: border.map_or_else(ColorF::transparent, |(role, _)| canvas.color(role)),
            border_width: border.map_or(0.0, |(_, width)| width),
            ..RectStyle::default()
        },
    );
    canvas.hit(id, area, state);
}

fn focus_timer_card(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    area: Rect,
) {
    painter.card(canvas, area);
    let pad_x = painter.px(Style::SPACE_MD);
    let pad_y = painter.px(Style::SPACE_XS);
    let gap = painter.px(Style::SPACE_XS);
    let inner = inset(area, pad_x, pad_y);
    let btn_h = inner.height.max(painter.px(24.0));
    if state.timer_active {
        let elapsed_frac = if state.timer_total_secs > 0 {
            (1.0 - state.timer_remaining_secs as f32 / state.timer_total_secs as f32)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        if elapsed_frac > 0.001 {
            let fill_color = canvas
                .color(if state.timer_paused {
                    ColorRole::Tertiary
                } else {
                    ColorRole::Primary
                })
                .multiply_alpha(0.14);
            let rad = canvas.theme.radius(Style::RADIUS_XL);
            canvas.clipped(area, rad, |canvas| {
                canvas.rect(
                    rect(area.x, area.y, area.width * elapsed_frac, area.height),
                    0.0,
                    fill_color,
                );
            });
        }
        let icon_w = btn_h;
        let stop_x = (right(inner) - icon_w).max(inner.x);
        painter.icon(
            canvas,
            "timer-stop",
            "player-stop",
            rect(stop_x, inner.y, icon_w, btn_h),
            ButtonVariant::Danger,
        );
        let toggle_x = (stop_x - gap - icon_w).max(inner.x);
        painter.icon(
            canvas,
            "timer-toggle",
            if state.timer_paused {
                "play"
            } else {
                "player-pause"
            },
            rect(toggle_x, inner.y, icon_w, btn_h),
            if state.timer_paused {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Tonal
            },
        );
        let add_w = painter.px(44.0);
        let add_x = toggle_x - gap - add_w;
        let left_limit = if add_x >= inner.x + painter.px(96.0) {
            Button {
                state: painter.interaction.state("timer-add:5"),
                font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                ..Button::new("timer-add:5", "+5m", ButtonVariant::Tonal)
            }
            .draw(canvas, rect(add_x, inner.y, add_w, btn_h));
            add_x - gap
        } else {
            toggle_x - gap
        };
        let glyph_s = painter.px(Style::BASE_GLYPH_SIZE);
        let accent = if state.timer_paused {
            ColorRole::Tertiary
        } else {
            ColorRole::Primary
        };
        canvas.glyph(
            rect(inner.x, inner.y, glyph_s, inner.height),
            "clock",
            glyph_s,
            canvas.color(accent),
        );
        let text_x = inner.x + glyph_s + painter.px(Style::SPACE_SM);
        let mins = state.timer_remaining_secs / 60;
        let secs = state.timer_remaining_secs % 60;
        let readout = format!("{mins:02}:{secs:02}");
        let label_text = if state.timer_paused {
            "Paused"
        } else {
            nonempty(state.timer_label, "Focus")
        };
        let combined = format!("{readout}  {label_text}");
        let avail_w = (left_limit - text_x).max(0.0);
        if avail_w > 4.0 {
            painter
                .label(canvas, &combined, Style::FONT_SIZE_BODY, 700, accent)
                .draw(canvas, rect(text_x, inner.y, avail_w, inner.height));
        }
    } else {
        let icon_w = btn_h;
        let dnd_x = (right(inner) - icon_w).max(inner.x);
        painter.icon(
            canvas,
            "timer-dnd-toggle",
            if state.timer_dnd { "bell-off" } else { "bell" },
            rect(dnd_x, inner.y, icon_w, btn_h),
            if state.timer_dnd {
                ButtonVariant::TabActive
            } else {
                ButtonVariant::Tonal
            },
        );
        let mut cursor_x = dnd_x;
        let pill_w = painter.px(48.0);
        let min_left_w = painter.px(76.0);
        for (id, label) in [
            ("timer-preset:45", "45m"),
            ("timer-preset:25", "25m"),
            ("timer-preset:15", "15m"),
            ("timer-preset:5", "5m"),
        ] {
            let next_x = cursor_x - gap - pill_w;
            if next_x >= inner.x + min_left_w {
                Button {
                    state: painter.interaction.state(id),
                    font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                    ..Button::new(id, label, ButtonVariant::Tonal)
                }
                .draw(canvas, rect(next_x, inner.y, pill_w, btn_h));
                cursor_x = next_x;
            } else {
                break;
            }
        }
        let glyph_s = painter.px(Style::BASE_GLYPH_SIZE);
        canvas.glyph(
            rect(inner.x, inner.y, glyph_s, inner.height),
            "clock",
            glyph_s,
            canvas.color(ColorRole::OnSurfaceVariant),
        );
        let text_x = inner.x + glyph_s + painter.px(Style::SPACE_SM);
        let avail_w = (cursor_x - gap - text_x).max(0.0);
        if avail_w > 4.0 {
            painter
                .label(
                    canvas,
                    "Focus",
                    Style::FONT_SIZE_CAPTION,
                    600,
                    ColorRole::OnSurfaceVariant,
                )
                .draw(canvas, rect(text_x, inner.y, avail_w, inner.height));
        }
    }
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
                color: surface.multiply_alpha(0.94),
            },
            GradientStop {
                position: 0.55,
                color: surface.multiply_alpha(0.88),
            },
            GradientStop {
                position: 0.85,
                color: surface.multiply_alpha(0.72),
            },
            GradientStop {
                position: 1.0,
                color: surface.multiply_alpha(0.48),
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
    let avatar_state = painter.interaction.state("avatar");
    if let Some(texture) = image_texture(canvas, config.avatar_path.as_deref(), avatar) {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = avatar_size * 0.5;
        if config.show_avatar_border || avatar_state.hovered || avatar_state.focused {
            image.style.border_color = canvas.color(if avatar_state.focused {
                ColorRole::Secondary
            } else {
                ColorRole::Primary
            });
            image.style.border_width = painter.px(Style::FOCUS_RING_WIDTH);
        }
        image.draw(canvas, avatar);
    } else {
        canvas.rect(
            avatar,
            avatar_size * 0.5,
            canvas
                .color(ColorRole::SurfaceContainerHigh)
                .multiply_alpha(0.75),
        );
        if config.show_avatar_border || avatar_state.hovered || avatar_state.focused {
            canvas.border(
                avatar,
                avatar_size * 0.5,
                canvas.color(if avatar_state.focused {
                    ColorRole::Secondary
                } else {
                    ColorRole::Primary
                }),
                painter.px(Style::FOCUS_RING_WIDTH),
            );
        }
        canvas.glyph(
            avatar,
            "user",
            avatar_size * 0.52,
            canvas.color(ColorRole::OnSurfaceVariant),
        );
    }
    canvas.hit("avatar", avatar, avatar_state);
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
                    500,
                    ColorRole::OnSurface,
                    caption_h,
                    0.45,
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
    let time = painter.label(
        canvas,
        state.time_text,
        Style::FONT_SIZE_TITLE * 1.7,
        700,
        ColorRole::Primary,
    );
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
    let right_w = (right(inner) - x).max(0.0);
    let has_weather = !state.model.weather_temp.is_empty()
        && !state.unavailable_tabs.contains(&ControlCenterTab::Weather)
        && !config.hidden_tabs.contains(&ControlCenterTab::Weather);
    if has_weather {
        let row_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
        let gap = painter.px(Style::SPACE_XS);
        let stack = centered(inner, right_w, 2.0 * row_h + gap);
        let mut date = painter.label(
            canvas,
            date,
            Style::FONT_SIZE_BODY * 0.9,
            400,
            ColorRole::OnSurface,
        );
        date.ellipsis = true;
        date.draw(canvas, rect(stack.x, stack.y, stack.width, row_h));
        let wx_y = stack.y + row_h + gap;
        let wx_icon = row_h;
        canvas.glyph(
            rect(stack.x, wx_y, wx_icon, row_h),
            nonempty(state.weather_glyph, "weather-cloud-sun"),
            wx_icon * 0.9,
            canvas.color(ColorRole::Primary),
        );
        let wx_text = if state.model.weather_desc.is_empty() {
            state.model.weather_temp.clone()
        } else {
            format!("{}  {}", state.model.weather_temp, state.model.weather_desc)
        };
        let mut wx = painter.label(
            canvas,
            &wx_text,
            Style::FONT_SIZE_CAPTION,
            400,
            ColorRole::OnSurfaceVariant,
        );
        wx.ellipsis = true;
        wx.draw(
            canvas,
            rect(
                stack.x + wx_icon + gap,
                wx_y,
                (stack.width - wx_icon - gap).max(0.0),
                row_h,
            ),
        );
    } else {
        let mut date = painter.label(
            canvas,
            date,
            Style::FONT_SIZE_BODY * 0.9,
            400,
            ColorRole::OnSurface,
        );
        date.ellipsis = true;
        date.draw(canvas, rect(x, inner.y, right_w, inner.height));
    }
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
    for (index, (title, fallback, device, id, mute, value, muted, overdrive)) in [
        (
            "Output",
            "No output selected",
            state.output_device,
            "volume",
            "audio-mute",
            state.model.volume,
            state.model.audio_muted,
            state.volume_overdrive,
        ),
        (
            "Input",
            "No input selected",
            state.input_device,
            "mic",
            "mic-mute",
            state.model.mic_volume,
            state.model.mic_muted,
            false,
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
            matches!(
                (id, state.audio_device_menu),
                ("volume", Some(AudioMenuTarget::Output)) | ("mic", Some(AudioMenuTarget::Input))
            ),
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
        let max_val = if overdrive { 1.5 } else { 1.0 };
        let value = if disabled {
            0.0
        } else {
            value.clamp(0.0, max_val)
        };
        let slider_id = format!("slider:{id}");
        let mut slider = Slider::new(
            ValueRange::new(0.0, f64::from(max_val), 0.01),
            f64::from(value),
        );
        if overdrive {
            slider = slider.with_overdrive(1.0);
        }
        slider.draw(
            canvas,
            &slider_id,
            track,
            ControlState {
                disabled,
                ..painter.interaction.state(&slider_id)
            },
        );
        let value_label = format!("{:.0}%", value * 100.0);
        let mut value_label = painter.label(
            canvas,
            &value_label,
            Style::FONT_SIZE_BODY,
            700,
            if overdrive && value > 1.001 {
                ColorRole::Error
            } else {
                ColorRole::OnSurface
            },
        );
        value_label.align = TextAlign::End;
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
    let mut y = body.y + card_h + pad;
    if let Some(target) = state.audio_device_menu {
        let menu_p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
        let draw_audio_menu = |canvas: &mut ControlCanvas<'_>| {
            let menu_area = rect(body.x, y, body.width, (bottom(body) - y).max(0.0));
            let (title, devices, is_input, stream_id) = match target {
                AudioMenuTarget::Output => {
                    ("Select Output Device", state.output_devices, false, None)
                }
                AudioMenuTarget::Input => ("Select Input Device", state.input_devices, true, None),
                AudioMenuTarget::Stream(sid) => (
                    "Route Stream To Output",
                    state.output_devices,
                    false,
                    Some(sid),
                ),
            };
            painter.card(canvas, menu_area);
            let inner = inset(menu_area, pad, pad);
            let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
            painter
                .label(
                    canvas,
                    title,
                    Style::FONT_SIZE_TITLE,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(
                    canvas,
                    rect(
                        inner.x,
                        inner.y,
                        (inner.width - btn_h - gap).max(0.0),
                        btn_h,
                    ),
                );
            painter.icon(
                canvas,
                "audio-menu-close",
                "x",
                rect(right(inner) - btn_h, inner.y, btn_h, btn_h),
                ButtonVariant::Ghost,
            );
            let list = rect(
                inner.x,
                inner.y + btn_h + gap,
                inner.width,
                (bottom(inner) - inner.y - btn_h - gap).max(0.0),
            );
            if devices.is_empty() {
                line_label(
                    canvas,
                    painter,
                    "No audio devices available",
                    rect(list.x, list.y, list.width, btn_h),
                    ColorRole::OnSurfaceVariant,
                );
            } else {
                let row_h = painter.px(Style::CONTROL_HEIGHT);
                painter.scroll(
                    canvas,
                    "audio-menu-scrollbar",
                    list,
                    rows_extent(row_h, gap, devices.len()),
                    state.scroll_offset,
                    |canvas, offset| {
                        for (idx, dev) in devices.iter().enumerate() {
                            let Some(row) = visible_row(list, row_h, gap, idx, offset) else {
                                continue;
                            };
                            let id = if let Some(sid) = stream_id {
                                format!("audio-route:{sid}:{}", dev.id)
                            } else if is_input {
                                format!("audio-select:input:{}", dev.id)
                            } else {
                                format!("audio-select:output:{}", dev.id)
                            };
                            let glyph = if dev.is_default {
                                "check"
                            } else if is_input {
                                "microphone"
                            } else {
                                "volume"
                            };
                            list_row(
                                canvas,
                                painter,
                                row,
                                &id,
                                glyph,
                                dev.name,
                                if dev.is_default { "Default" } else { "" },
                                dev.is_default,
                            );
                        }
                    },
                );
            }
        };
        if menu_p < 0.999 {
            let alpha = kaze_render::animation::Easing::EmphasizedDecel
                .sample((menu_p * 1.3).clamp(0.0, 1.0));
            canvas.opacity(alpha, |canvas| {
                canvas.translated(0.0, -12.0 * (1.0 - menu_p), draw_audio_menu);
            });
        } else {
            draw_audio_menu(canvas);
        }
        return;
    }
    if !state.audio_effects_profiles.is_empty() || !state.audio_effects_input_profiles.is_empty() {
        let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
        let head_h = painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5);
        let rows = usize::from(!state.audio_effects_profiles.is_empty())
            + usize::from(!state.audio_effects_input_profiles.is_empty());
        let eff_h = 2.0 * pad + head_h + gap + rows as f32 * btn_h + (rows - 1) as f32 * row_gap;
        let eff_area = rect(body.x, y, body.width, eff_h);
        let mut eff_rest = section(canvas, painter, "Audio Effects", eff_area, eff_h);
        for (kind, profiles, active_name) in [
            (
                "output",
                state.audio_effects_profiles,
                state.active_audio_effects,
            ),
            (
                "input",
                state.audio_effects_input_profiles,
                state.active_audio_effects_input,
            ),
        ] {
            if profiles.is_empty() {
                continue;
            }
            let shown = profiles.len().min(4);
            let pill_w =
                ((eff_rest.width - gap * (shown.saturating_sub(1) as f32)) / shown as f32).max(1.0);
            for (idx, profile) in profiles.iter().take(shown).enumerate() {
                let active = *profile == active_name;
                let id = format!("effects:{kind}:{profile}");
                Button {
                    state: painter.interaction.state(&id),
                    ..Button::new(
                        &id,
                        profile,
                        if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                }
                .draw(
                    canvas,
                    rect(
                        eff_rest.x + idx as f32 * (pill_w + gap),
                        eff_rest.y,
                        pill_w,
                        btn_h,
                    ),
                );
            }
            eff_rest.y += btn_h + row_gap;
        }
        y = bottom(eff_area) + pad;
    }
    let apps = rect(body.x, y, body.width, (bottom(body) - y).max(0.0));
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
                let mute_x = right(inner) - button;
                let route_x = mute_x - button - row_gap;
                line_label(
                    canvas,
                    painter,
                    stream.title,
                    rect(
                        inner.x,
                        inner.y,
                        (route_x - inner.x - row_gap).max(0.0),
                        button,
                    ),
                    ColorRole::OnSurface,
                );
                let id = format!("slider:app:{}", stream.id);
                Slider::new(ValueRange::new(0.0, 1.0, 0.01), f64::from(stream.volume)).draw(
                    canvas,
                    &id,
                    rect(
                        inner.x,
                        inner.y + button,
                        (route_x - inner.x - gap).max(1.0),
                        button,
                    ),
                    painter.interaction.state(&id),
                );
                audio_icon(
                    canvas,
                    painter,
                    &format!("audio-device:app:{}", stream.id),
                    "arrows-exchange",
                    rect(route_x, inner.y + button, button, button),
                    state.output_devices.is_empty(),
                    false,
                );
                audio_icon(
                    canvas,
                    painter,
                    &format!("app-mute:{}", stream.id),
                    if stream.muted { "volume-off" } else { "volume" },
                    rect(mute_x, inner.y + button, button, button),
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
            "{}...{}",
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
    let gap = painter.px(Style::SPACE_SM);
    let button = painter.px(Style::CONTROL_HEIGHT_SM);
    let title_h = painter.px(Style::CONTROL_HEIGHT_LG + Style::SPACE_XS * 0.5);
    let available = state.network_available
        || !state.network_details.is_empty()
        || !state.access_points.is_empty()
        || !state.vpns.is_empty()
        || !state.modems.is_empty();
    let any_connected = state.access_points.iter().any(|ap| ap.connected);
    let height = title_h + if available { button } else { 0.0 };
    let details = section(canvas, painter, "Current Connection", body, height);
    if available {
        let message = nonempty(&state.model.network_status, "Not connected");
        let status = if state.network_details.is_empty() {
            message
        } else {
            state.network_details
        };
        let disc_btn = Button {
            state: painter.interaction.state("wifi-disconnect"),
            ..Button::new("wifi-disconnect", "Disconnect", ButtonVariant::Tonal)
        };
        let disc_w = if any_connected {
            disc_btn
                .measure(canvas)
                .width
                .ceil()
                .max(painter.px(92.0))
                .min(details.width * 0.5)
        } else {
            0.0
        };
        let status_w = (details.width - if any_connected { disc_w + gap } else { 0.0 }).max(0.0);
        line_label(
            canvas,
            painter,
            status,
            rect(details.x, details.y, status_w, button),
            ColorRole::OnSurfaceVariant,
        );
        if any_connected {
            disc_btn.draw(
                canvas,
                rect(right(details) - disc_w, details.y, disc_w, button),
            );
        }
    }
    let mut y = body.y + height + pad;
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
    let toggle_w = painter.px(Style::CONTROL_HEIGHT_LG);
    let scan_w = button;
    line_label(
        canvas,
        painter,
        "Wi-Fi",
        rect(
            row.x,
            row.y,
            (row.width - toggle_w - scan_w - 2.0 * gap).max(0.0),
            row.height,
        ),
        ColorRole::OnSurface,
    );
    let scan_rect = rect(
        right(row) - toggle_w - gap - scan_w,
        row.y,
        scan_w,
        row.height,
    );
    if state.network_scanning {
        Spinner {
            elapsed_ms: state.scan_elapsed_ms,
            size: painter.px(Style::BASE_GLYPH_SIZE),
            ..Spinner::default()
        }
        .draw(canvas, scan_rect);
        canvas.hit(
            "wifi-scan",
            scan_rect,
            painter.interaction.state("wifi-scan"),
        );
    } else {
        painter.icon(
            canvas,
            "wifi-scan",
            "refresh",
            scan_rect,
            ButtonVariant::Ghost,
        );
    }
    draw_toggle(
        canvas,
        painter,
        "wifi",
        rect(right(row) - toggle_w, row.y, toggle_w, row.height),
        state.model.wifi,
        false,
    );
    y = bottom(row) + pad;
    if let Some(prompt) = &state.network_password_prompt {
        let input_h = painter.px(Style::CONTROL_HEIGHT);
        let err_h = if prompt.error.is_empty() {
            0.0
        } else {
            painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS) + gap
        };
        let sub_h = if prompt.subtitle.is_empty() {
            0.0
        } else {
            painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS)
        };
        let ent_h = if prompt.is_enterprise {
            input_h + gap
        } else {
            0.0
        };
        let card_h = 2.0 * pad
            + painter.px(Style::FONT_SIZE_TITLE + Style::SPACE_XS)
            + sub_h
            + gap
            + ent_h
            + input_h
            + gap
            + err_h
            + button;
        let card = rect(body.x, y, body.width, card_h);
        let prompt_p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
        let draw_prompt = |canvas: &mut ControlCanvas<'_>| {
            painter.card(canvas, card);
            let inner = inset(card, pad, pad);
            let mut cy = inner.y;
            let title_h = painter.px(Style::FONT_SIZE_TITLE + Style::SPACE_XS);
            painter
                .label(
                    canvas,
                    nonempty(prompt.title, "Enter Password"),
                    Style::FONT_SIZE_TITLE,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(canvas, rect(inner.x, cy, inner.width, title_h));
            cy += title_h;
            if !prompt.subtitle.is_empty() {
                painter
                    .label(
                        canvas,
                        prompt.subtitle,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    )
                    .draw(canvas, rect(inner.x, cy, inner.width, sub_h));
                cy += sub_h;
            }
            cy += gap;
            let identity_focused = prompt.identity_input.is_some_and(TextInput::focused)
                || painter.interaction.focused == Some("network-identity-input");
            if prompt.is_enterprise {
                let mut user_input = prompt
                    .identity_input
                    .cloned()
                    .unwrap_or_else(|| TextInput::new(prompt.username));
                if user_input.placeholder.is_empty() {
                    user_input.placeholder = "Identity / Username".to_owned();
                }
                user_input.set_password(false);
                user_input.draw(
                    canvas,
                    "network-identity-input",
                    rect(inner.x, cy, inner.width, input_h),
                    TextInputStyle {
                        font_family: &painter.style.font_family,
                        surface_opacity: painter.style.card_opacity,
                        ..TextInputStyle::default()
                    },
                    painter.interaction.state("network-identity-input"),
                    state.now_ms,
                );
                cy += input_h + gap;
            }
            let mut pass_input = prompt.input.cloned().unwrap_or_else(|| {
                let mut ti = TextInput::new("");
                ti.set_password(true);
                if prompt.revealed {
                    ti.set_password(false);
                }
                ti.set_value(prompt.password);
                if !identity_focused {
                    ti.focus(true, state.now_ms);
                }
                ti
            });
            if pass_input.placeholder.is_empty() {
                pass_input.placeholder = "Password".to_owned();
            }
            pass_input.set_password(!prompt.revealed);
            let eye_w = input_h;
            let pass_ctrl = painter.interaction.state("network-password-input");
            pass_input.draw(
                canvas,
                "network-password-input",
                rect(inner.x, cy, (inner.width - eye_w - gap).max(1.0), input_h),
                TextInputStyle {
                    font_family: &painter.style.font_family,
                    surface_opacity: painter.style.card_opacity,
                    ..TextInputStyle::default()
                },
                ControlState {
                    focused: pass_ctrl.focused || (!identity_focused && prompt.input.is_none()),
                    ..pass_ctrl
                },
                state.now_ms,
            );
            painter.icon(
                canvas,
                "network-password-reveal",
                if prompt.revealed { "eye-off" } else { "eye" },
                rect(right(inner) - eye_w, cy, eye_w, input_h),
                ButtonVariant::Tonal,
            );
            cy += input_h + gap;
            if !prompt.error.is_empty() {
                let eh = painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS);
                painter
                    .label(
                        canvas,
                        prompt.error,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::Error,
                    )
                    .draw(canvas, rect(inner.x, cy, inner.width, eh));
                cy += eh + gap;
            }
            let btn_w = ((inner.width - gap) * 0.5).max(1.0);
            Button {
                state: painter.interaction.state("network-password-cancel"),
                ..Button::new("network-password-cancel", "Cancel", ButtonVariant::Tonal)
            }
            .draw(canvas, rect(inner.x, cy, btn_w, button));
            Button {
                state: painter.interaction.state("network-password-submit"),
                ..Button::new("network-password-submit", "Connect", ButtonVariant::Primary)
            }
            .draw(canvas, rect(inner.x + btn_w + gap, cy, btn_w, button));
        };
        if prompt_p < 0.999 {
            let alpha = kaze_render::animation::Easing::EmphasizedDecel
                .sample((prompt_p * 1.3).clamp(0.0, 1.0));
            canvas.opacity(alpha, |canvas| {
                canvas.translated(0.0, -12.0 * (1.0 - prompt_p), draw_prompt);
            });
        } else {
            draw_prompt(canvas);
        }
        y = bottom(card) + pad;
    }
    let list = rect(body.x, y, body.width, (bottom(body) - y).max(0.0));
    let row_h = painter.px(Style::CONTROL_HEIGHT_LG);
    let head_h = painter.px(Style::CONTROL_HEIGHT_SM * 0.75);
    let mut aps: Vec<_> = state.access_points.iter().collect();
    aps.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then((b.signal / 20).cmp(&(a.signal / 20)))
            .then(a.ssid.cmp(b.ssid))
    });
    enum NetItem<'a> {
        Header(&'a str),
        Modem(&'a ModemInfo<'a>),
        Vpn(&'a VpnConnection<'a>),
        Ap(&'a NetworkAccessPoint<'a>),
    }
    let mut items = Vec::new();
    if !state.modems.is_empty() {
        items.push((head_h, NetItem::Header("Cellular Modems")));
        for modem in state.modems {
            items.push((row_h, NetItem::Modem(modem)));
        }
    }
    if !state.vpns.is_empty() {
        items.push((head_h, NetItem::Header("VPN Connections")));
        for vpn in state.vpns {
            items.push((row_h, NetItem::Vpn(vpn)));
        }
    }
    if !aps.is_empty() && (!state.vpns.is_empty() || !state.modems.is_empty()) {
        items.push((head_h, NetItem::Header("Wi-Fi Networks")));
    }
    for ap in aps {
        items.push((row_h, NetItem::Ap(ap)));
    }
    let total_extent: f32 =
        items.iter().map(|(h, _)| h + gap).sum::<f32>() - if items.is_empty() { 0.0 } else { gap };
    painter.scroll(
        canvas,
        "network-scrollbar",
        list,
        total_extent.max(0.0),
        state.scroll_offset,
        |canvas, offset| {
            let mut cy = list.y - offset;
            for (item_h, item) in items {
                let row = rect(list.x, cy, list.width, item_h);
                cy += item_h + gap;
                if bottom(row) <= list.y || row.y >= bottom(list) {
                    continue;
                }
                match item {
                    NetItem::Header(title) => {
                        painter
                            .label(
                                canvas,
                                title,
                                Style::FONT_SIZE_CAPTION,
                                700,
                                ColorRole::OnSurfaceVariant,
                            )
                            .draw(canvas, row);
                    }
                    NetItem::Modem(modem) => {
                        let detail = if modem.operator.is_empty() {
                            format!("{}%", modem.signal.min(100))
                        } else {
                            format!("{}  {}%", modem.operator, modem.signal.min(100))
                        };
                        list_row(
                            canvas,
                            painter,
                            row,
                            &format!("modem:{}", modem.id),
                            "antenna",
                            nonempty(modem.name, "Modem"),
                            &detail,
                            modem.connected,
                        );
                    }
                    NetItem::Vpn(vpn) => {
                        let detail = if vpn.active {
                            "Connected"
                        } else {
                            nonempty(vpn.kind, "VPN")
                        };
                        list_row(
                            canvas,
                            painter,
                            row,
                            &format!("vpn:{}", vpn.id),
                            if vpn.active { "shield-check" } else { "shield" },
                            vpn.name,
                            detail,
                            vpn.active,
                        );
                    }
                    NetItem::Ap(ap) => {
                        let signal = format!("{}%", ap.signal.min(100));
                        let glyph = match ap.signal {
                            0..=19 => "wifi-0",
                            20..=39 => "wifi-1",
                            40..=59 => "wifi-2",
                            _ => "wifi",
                        };
                        let metric = if ap.connected {
                            format!("Connected  {signal}")
                        } else if ap.saved {
                            format!("Saved  {signal}")
                        } else if ap.secure {
                            format!("Secure  {signal}")
                        } else {
                            signal
                        };
                        let trailing = if ap.connected || ap.saved {
                            button + gap
                        } else {
                            0.0
                        };
                        let ap_id = format!("ap:{}", ap.id);
                        list_row_with_reserve(
                            canvas,
                            painter,
                            row,
                            &ap_id,
                            glyph,
                            ap.ssid,
                            &metric,
                            ap.connected,
                            trailing,
                        );
                        if ap.connected || ap.saved {
                            let forget_id = format!("ap-forget:{}", ap.id);
                            let forget_rect = rect(
                                right(row) - pad - button,
                                row.y + (row.height - button) * 0.5,
                                button,
                                button,
                            );
                            painter.icon(
                                canvas,
                                &forget_id,
                                "trash",
                                forget_rect,
                                ButtonVariant::Ghost,
                            );
                        }
                    }
                }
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
    let refresh_width = painter.px(Style::CONTROL_HEIGHT_SM);
    let timer_w =
        if state.bluetooth_scanning && enabled && state.bluetooth_scan_remaining_secs.is_some() {
            painter.px(28.0)
        } else {
            0.0
        };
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
        let text_w = toggle_x
            - gap
            - inner.x
            - if index == 0 {
                refresh_width + gap + timer_w
            } else {
                0.0
            };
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
        if let Some(secs) = state.bluetooth_scan_remaining_secs {
            let countdown = format!("{secs}s");
            painter
                .label(
                    canvas,
                    &countdown,
                    Style::FONT_SIZE_MINI,
                    600,
                    ColorRole::Primary,
                )
                .draw(canvas, rect(scan.x - timer_w, inner.y, timer_w, side));
        }
        Spinner {
            elapsed_ms: state.scan_elapsed_ms,
            size: painter.px(Style::BASE_GLYPH_SIZE),
            ..Spinner::default()
        }
        .draw(canvas, scan);
        canvas.hit(
            "bluetooth-scan",
            scan,
            painter.interaction.state("bluetooth-scan"),
        );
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
    let mut y = bottom(card) + pad;
    if let Some(pair) = &state.bluetooth_pairing {
        let input_h = painter.px(Style::CONTROL_HEIGHT);
        let needs_input = matches!(
            pair.kind,
            BluetoothPairingKind::RequestPin | BluetoothPairingKind::RequestPasskey
        );
        let show_pin = !pair.pin.is_empty();
        let title_h = painter.px(Style::FONT_SIZE_TITLE + Style::SPACE_XS);
        let pin_h = if show_pin {
            painter.px(Style::FONT_SIZE_HEADER + Style::SPACE_SM)
        } else {
            0.0
        };
        let field_h = if needs_input { input_h + gap } else { 0.0 };
        let pair_h = 2.0 * pad + title_h + gap + pin_h + field_h + side;
        let pair_card = rect(body.x, y, body.width, pair_h);
        let pair_p = state.popup_progress.unwrap_or(1.0).clamp(0.0, 1.0);
        let draw_pair = |canvas: &mut ControlCanvas<'_>| {
            painter.card(canvas, pair_card);
            let inner = inset(pair_card, pad, pad);
            let mut cy = inner.y;
            let prompt_title = match pair.kind {
                BluetoothPairingKind::ConfirmPin => format!("Pair with {}?", pair.device_name),
                BluetoothPairingKind::DisplayPin => format!("Enter PIN on {}", pair.device_name),
                BluetoothPairingKind::RequestPin => format!("PIN for {}", pair.device_name),
                BluetoothPairingKind::RequestPasskey => format!("Passkey for {}", pair.device_name),
                BluetoothPairingKind::Authorize => format!("Authorize {}?", pair.device_name),
            };
            painter
                .label(
                    canvas,
                    &prompt_title,
                    Style::FONT_SIZE_BODY,
                    700,
                    ColorRole::OnSurface,
                )
                .draw(canvas, rect(inner.x, cy, inner.width, title_h));
            cy += title_h + gap;
            if show_pin {
                centered_label(painter.label(
                    canvas,
                    pair.pin,
                    Style::FONT_SIZE_HEADER,
                    700,
                    ColorRole::Primary,
                ))
                .draw(canvas, rect(inner.x, cy, inner.width, pin_h));
                cy += pin_h;
            }
            if needs_input {
                let mut input = pair.input.cloned().unwrap_or_else(|| {
                    let mut ti = TextInput::new(pair.response);
                    ti.focus(true, state.now_ms);
                    ti
                });
                if input.placeholder.is_empty() {
                    input.placeholder = "Enter PIN / Passkey".to_owned();
                }
                input.draw(
                    canvas,
                    "bluetooth-pair-input",
                    rect(inner.x, cy, inner.width, input_h),
                    TextInputStyle {
                        font_family: &painter.style.font_family,
                        surface_opacity: painter.style.card_opacity,
                        ..TextInputStyle::default()
                    },
                    ControlState {
                        focused: true,
                        ..painter.interaction.state("bluetooth-pair-input")
                    },
                    state.now_ms,
                );
                cy += input_h + gap;
            }
            let btn_w = ((inner.width - gap) * 0.5).max(1.0);
            Button {
                state: painter.interaction.state("bluetooth-pair-reject"),
                ..Button::new("bluetooth-pair-reject", "Reject", ButtonVariant::Tonal)
            }
            .draw(canvas, rect(inner.x, cy, btn_w, side));
            Button {
                state: painter.interaction.state("bluetooth-pair-accept"),
                ..Button::new("bluetooth-pair-accept", "Pair", ButtonVariant::Primary)
            }
            .draw(canvas, rect(inner.x + btn_w + gap, cy, btn_w, side));
        };
        if pair_p < 0.999 {
            let alpha = kaze_render::animation::Easing::EmphasizedDecel
                .sample((pair_p * 1.3).clamp(0.0, 1.0));
            canvas.opacity(alpha, |canvas| {
                canvas.translated(0.0, -12.0 * (1.0 - pair_p), draw_pair);
            });
        } else {
            draw_pair(canvas);
        }
        y = bottom(pair_card) + pad;
    }
    let list = rect(body.x, y, body.width, (bottom(body) - y).max(0.0));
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
    let head_h = painter.px(Style::CONTROL_HEIGHT_SM * 0.75);
    enum BtItem<'a> {
        Header(&'a str),
        Device(&'a BluetoothDevice<'a>),
    }
    let mut items = Vec::new();
    let mut last_state: Option<BluetoothDeviceState> = None;
    for device in devices {
        if last_state != Some(device.state) {
            last_state = Some(device.state);
            let title = match device.state {
                BluetoothDeviceState::Connected => "Connected",
                BluetoothDeviceState::Paired => "Paired",
                BluetoothDeviceState::Available => "Available",
            };
            items.push((head_h, BtItem::Header(title)));
        }
        items.push((height, BtItem::Device(device)));
    }
    let total_extent: f32 =
        items.iter().map(|(h, _)| h + gap).sum::<f32>() - if items.is_empty() { 0.0 } else { gap };
    painter.scroll(
        canvas,
        "bluetooth-scrollbar",
        list,
        total_extent.max(0.0),
        state.scroll_offset,
        |canvas, offset| {
            let mut cy = list.y - offset;
            for (item_h, item) in items {
                let row = rect(list.x, cy, list.width, item_h);
                cy += item_h + gap;
                if bottom(row) <= list.y || row.y >= bottom(list) {
                    continue;
                }
                match item {
                    BtItem::Header(title) => {
                        painter
                            .label(
                                canvas,
                                title,
                                Style::FONT_SIZE_CAPTION,
                                700,
                                ColorRole::OnSurfaceVariant,
                            )
                            .draw(canvas, row);
                    }
                    BtItem::Device(device) => {
                        let status = match device.state {
                            BluetoothDeviceState::Connected => "Connected",
                            BluetoothDeviceState::Paired => "Paired",
                            BluetoothDeviceState::Available => "Available",
                        };
                        let detail = device.battery.map_or_else(
                            || status.to_owned(),
                            |percent| format!("{status}  {}%", percent.min(100)),
                        );
                        let paired_or_conn = matches!(
                            device.state,
                            BluetoothDeviceState::Connected | BluetoothDeviceState::Paired
                        );
                        let trailing = if paired_or_conn {
                            2.0 * side + 2.0 * gap
                        } else {
                            0.0
                        };
                        list_row_with_reserve(
                            canvas,
                            painter,
                            row,
                            &format!("device:{}", device.id),
                            nonempty(device.glyph, "bluetooth"),
                            device.title,
                            &detail,
                            device.state == BluetoothDeviceState::Connected,
                            trailing,
                        );
                        if paired_or_conn {
                            let forget_rect = rect(
                                right(row) - pad - side,
                                row.y + (row.height - side) * 0.5,
                                side,
                                side,
                            );
                            let trust_rect =
                                rect(forget_rect.x - gap - side, forget_rect.y, side, side);
                            painter.icon(
                                canvas,
                                &format!("bluetooth-trust:{}", device.id),
                                "shield-check",
                                trust_rect,
                                ButtonVariant::Ghost,
                            );
                            painter.icon(
                                canvas,
                                &format!("bluetooth-forget:{}", device.id),
                                "trash",
                                forget_rect,
                                ButtonVariant::Ghost,
                            );
                        }
                    }
                }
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
    list_row_with_reserve(canvas, painter, row, id, glyph, label, detail, active, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn list_row_with_reserve(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    row: Rect,
    id: &str,
    glyph: &str,
    label: &str,
    detail: &str,
    active: bool,
    trailing_reserve: f32,
) {
    let input = painter.interaction.state(id);
    let radius = canvas.theme.radius(Style::RADIUS_MD);
    row_background(canvas, row);
    if input.focused {
        canvas.border(
            row,
            radius,
            canvas.color(ColorRole::Secondary),
            Style::FOCUS_RING_WIDTH,
        );
    } else if input.hovered {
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
    let max_detail_w = (row.width - trailing_reserve).max(0.0) * 0.4;
    let width = caption.measure(canvas, None).width.min(max_detail_w);
    let x = right(row) - pad - trailing_reserve - width;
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
    text.draw(
        canvas,
        rect(text_x, row.y, (x - pad - text_x).max(0.0), row.height),
    );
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
    let gap = painter.px(Style::SPACE_SM);
    let side = painter.px(Style::CONTROL_HEIGHT_SM);
    let track_h = painter.px(Style::SLIDER_TRACK_HEIGHT);
    let head_h = painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5);
    let profiles = if state.power_profiles.is_empty() && !state.model.power_profile_name.is_empty()
    {
        &["Power Saver", "Balanced", "Performance"][..]
    } else {
        state.power_profiles
    };
    let mut total_h = 0.0;
    let battery_h = state.model.battery_percent.map(|_| {
        3.0 * pad
            + side
            + track_h
            + if state.battery_details.is_empty() {
                0.0
            } else {
                side
            }
    });
    if let Some(h) = battery_h {
        total_h += h + pad;
    }
    let health_h = (state.battery_health_percent.is_some() || state.battery_cycles.is_some())
        .then_some(2.0 * pad + head_h + gap + side);
    if let Some(h) = health_h {
        total_h += h + pad;
    }
    let charge_h = state
        .charge_threshold_supported
        .then_some(2.0 * pad + head_h + gap + side);
    if let Some(h) = charge_h {
        total_h += h + pad;
    }
    let profile_h = (!profiles.is_empty()).then(|| {
        4.0 * pad
            + painter.px(Style::CONTROL_HEIGHT_SM + Style::CONTROL_HEIGHT)
            + if state.performance_inhibited.is_empty() {
                0.0
            } else {
                side
            }
    });
    if let Some(h) = profile_h {
        total_h += h + pad;
    }
    let periph_h = (!state.peripheral_batteries.is_empty()).then_some(
        2.0 * pad + head_h + gap + state.peripheral_batteries.len() as f32 * (side + track_h + gap),
    );
    if let Some(h) = periph_h {
        total_h += h + pad;
    }
    total_h = (total_h - pad).max(0.0);
    if total_h <= 0.0 {
        return;
    }
    painter.scroll(
        canvas,
        "power-scrollbar",
        body,
        total_h,
        state.scroll_offset,
        |canvas, offset| {
            let mut y = body.y - offset;
            if let (Some(percent), Some(h)) = (state.model.battery_percent, battery_h) {
                let area = rect(body.x, y, body.width, h);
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
                painter
                    .label(
                        canvas,
                        &level,
                        Style::FONT_SIZE_TITLE,
                        700,
                        ColorRole::OnSurface,
                    )
                    .draw(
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
                label.align = TextAlign::End;
                label.draw(
                    canvas,
                    rect(
                        inner.x + inner.width * 0.5,
                        inner.y,
                        inner.width * 0.5,
                        side,
                    ),
                );
                let track = rect(inner.x, inner.y + side + pad, inner.width, track_h);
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
                y += h + pad;
            }
            if let Some(h) = health_h {
                let area = rect(body.x, y, body.width, h);
                let rest = section(canvas, painter, "Battery Health", area, h);
                let text = match (state.battery_health_percent, state.battery_cycles) {
                    (Some(hp), Some(c)) => format!("Health: {hp}%  ({c} cycles)"),
                    (Some(hp), None) => format!("Health: {hp}%"),
                    (None, Some(c)) => format!("{c} charge cycles"),
                    (None, None) => String::new(),
                };
                line_label(
                    canvas,
                    painter,
                    &text,
                    rect(rest.x, rest.y, rest.width, side),
                    ColorRole::OnSurface,
                );
                y += h + pad;
            }
            if let Some(h) = charge_h {
                let area = rect(body.x, y, body.width, h);
                let rest = section(canvas, painter, "Charge Limit", area, h);
                let toggle_w = painter.px(Style::CONTROL_HEIGHT_LG - Style::SPACE_XS);
                let label = if let Some(limit) = state.charge_threshold_percent {
                    format!("Limit charging to {limit}%")
                } else {
                    "Enable battery charge threshold".to_owned()
                };
                line_label(
                    canvas,
                    painter,
                    &label,
                    rect(rest.x, rest.y, (rest.width - toggle_w - gap).max(0.0), side),
                    ColorRole::OnSurface,
                );
                draw_toggle(
                    canvas,
                    painter,
                    "charge-threshold",
                    rect(right(rest) - toggle_w, rest.y, toggle_w, side),
                    state.charge_threshold_enabled,
                    false,
                );
                y += h + pad;
            }
            if let Some(h) = profile_h {
                let area = rect(body.x, y, body.width, h);
                let name = &state.model.power_profile_name;
                let active = profiles
                    .iter()
                    .position(|profile| {
                        profile.eq_ignore_ascii_case(name)
                            || profile.replace(' ', "-").eq_ignore_ascii_case(name)
                    })
                    .unwrap_or(0);
                let input = section(canvas, painter, "Power Profiles", area, h);
                let ctrl_h = painter.px(Style::CONTROL_HEIGHT);
                painter.segments(
                    canvas,
                    "profile",
                    rect(input.x, input.y, input.width, ctrl_h),
                    profiles,
                    active,
                    false,
                );
                if !state.performance_inhibited.is_empty() {
                    let msg = format!("Performance inhibited: {}", state.performance_inhibited);
                    line_label(
                        canvas,
                        painter,
                        &msg,
                        rect(input.x, input.y + ctrl_h + gap * 0.5, input.width, side),
                        ColorRole::Error,
                    );
                }
                y += h + pad;
            }
            if let Some(h) = periph_h {
                let area = rect(body.x, y, body.width, h);
                let mut rest = section(canvas, painter, "Peripheral Batteries", area, h);
                for dev in state.peripheral_batteries {
                    let pct = format!("{}%", dev.percent.min(100));
                    line_label(
                        canvas,
                        painter,
                        &format!(
                            "{}  {}",
                            dev.name,
                            if dev.charging {
                                format!("{pct} (Charging)")
                            } else {
                                pct
                            }
                        ),
                        rect(rest.x, rest.y, rest.width, side),
                        ColorRole::OnSurface,
                    );
                    ProgressBar {
                        progress: Progress::Determinate(f32::from(dev.percent.min(100)) / 100.0),
                        ..ProgressBar::default()
                    }
                    .draw(canvas, rect(rest.x, rest.y + side, rest.width, track_h));
                    rest.y += side + track_h + gap;
                }
            }
        },
    );
}

fn notifications(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) {
    let pad = painter.px(Style::SPACE_MD);
    let gap = painter.px(Style::SPACE_SM);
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
    let meta_for = |id: &str| state.notification_meta.iter().find(|m| m.id == id);
    let is_replying = |id: &str| {
        state
            .replying_notification_id
            .is_some_and(|rid| id.parse::<u32>().ok() == Some(rid))
    };
    let btn_sm = painter.px(28.0);
    let action_h = painter.px(Style::CONTROL_HEIGHT_SM);
    let reply_h = painter.px(Style::CONTROL_HEIGHT);
    enum NotifRow<'a> {
        GroupHeader {
            app: &'a str,
            count: usize,
            collapsed: bool,
        },
        Card(&'a NotificationEntry<'a>, Option<&'a NotificationMeta<'a>>),
    }
    let mut rows: Vec<(f32, NotifRow<'_>)> = Vec::new();
    let group_h = painter.px(Style::CONTROL_HEIGHT_SM);
    if state.notifications_grouped {
        let mut group_order: Vec<&str> = Vec::new();
        for entry in &history {
            let app = meta_for(entry.id)
                .map(|m| m.app_name)
                .filter(|s| !s.is_empty())
                .unwrap_or("General");
            if !group_order.contains(&app) {
                group_order.push(app);
            }
        }
        for app in group_order {
            let entries: Vec<_> = history
                .iter()
                .copied()
                .filter(|entry| {
                    meta_for(entry.id)
                        .map(|m| m.app_name)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("General")
                        == app
                })
                .collect();
            let collapsed = state.collapsed_notification_apps.contains(&app);
            if entries.len() > 1 {
                rows.push((
                    group_h,
                    NotifRow::GroupHeader {
                        app,
                        count: entries.len(),
                        collapsed,
                    },
                ));
            }
            if !collapsed || entries.len() <= 1 {
                for entry in entries {
                    let meta = meta_for(entry.id);
                    let extra = meta.map_or(0.0, |m| {
                        let exp = if m.expanded { painter.px(36.0) } else { 0.0 };
                        let act = if m.actions.is_empty() {
                            0.0
                        } else {
                            action_h + gap
                        };
                        exp + act
                    }) + if is_replying(entry.id) {
                        reply_h + gap
                    } else {
                        0.0
                    };
                    rows.push((row_h + extra, NotifRow::Card(entry, meta)));
                }
            }
        }
    } else {
        for entry in history {
            let meta = meta_for(entry.id);
            let extra = meta.map_or(0.0, |m| {
                let exp = if m.expanded { painter.px(36.0) } else { 0.0 };
                let act = if m.actions.is_empty() {
                    0.0
                } else {
                    action_h + gap
                };
                exp + act
            }) + if is_replying(entry.id) {
                reply_h + gap
            } else {
                0.0
            };
            rows.push((row_h + extra, NotifRow::Card(entry, meta)));
        }
    }
    let total_extent: f32 =
        rows.iter().map(|(h, _)| h + pad).sum::<f32>() - if rows.is_empty() { 0.0 } else { pad };
    painter.scroll(
        canvas,
        "notifications-scrollbar",
        list,
        total_extent.max(0.0),
        state.scroll_offset,
        |canvas, offset| {
            let mut cy = list.y - offset;
            for (item_h, item) in rows {
                let row = rect(list.x, cy, list.width, item_h);
                cy += item_h + pad;
                if bottom(row) <= list.y || row.y >= bottom(list) {
                    continue;
                }
                match item {
                    NotifRow::GroupHeader {
                        app,
                        count,
                        collapsed,
                    } => {
                        let gid = format!("notification-group:{app}");
                        let gstate = painter.interaction.state(&gid);
                        painter.card(canvas, row);
                        if gstate.hovered || gstate.focused {
                            canvas.border(
                                row,
                                canvas.theme.radius(Style::RADIUS_XL),
                                canvas.color(if gstate.focused {
                                    ColorRole::Secondary
                                } else {
                                    ColorRole::Hover
                                }),
                                if gstate.focused {
                                    Style::FOCUS_RING_WIDTH
                                } else {
                                    Style::BORDER_WIDTH
                                },
                            );
                        }
                        canvas.hit(&gid, row, gstate);
                        let inner = inset(row, pad, 0.0);
                        let clear_id = format!("notification-group-clear:{app}");
                        let clear_w = btn_sm;
                        let show_mute = !app.is_empty();
                        let mute_w = if show_mute { btn_sm } else { 0.0 };
                        let mute_x = right(inner) - clear_w - gap - mute_w;
                        let chevron_x = if show_mute {
                            mute_x - gap - btn_sm
                        } else {
                            right(inner) - clear_w - gap - btn_sm
                        };
                        let app_muted = show_mute
                            && state
                                .muted_notification_apps
                                .iter()
                                .any(|m| m.eq_ignore_ascii_case(app));
                        let text = format!("{app} ({count})");
                        painter
                            .label(
                                canvas,
                                &text,
                                Style::FONT_SIZE_BODY,
                                700,
                                ColorRole::OnSurface,
                            )
                            .draw(
                                canvas,
                                rect(
                                    inner.x,
                                    inner.y,
                                    (chevron_x - inner.x - gap).max(0.0),
                                    inner.height,
                                ),
                            );
                        canvas.glyph(
                            rect(chevron_x, inner.y, btn_sm, inner.height),
                            if collapsed {
                                "chevron-right"
                            } else {
                                "chevron-down"
                            },
                            painter.px(Style::BASE_GLYPH_SIZE),
                            canvas.color(ColorRole::OnSurfaceVariant),
                        );
                        if show_mute {
                            let mute_id = format!("notification-group-mute:{app}");
                            painter.icon(
                                canvas,
                                &mute_id,
                                if app_muted { "bell-off" } else { "bell" },
                                rect(
                                    mute_x,
                                    inner.y + (inner.height - btn_sm) * 0.5,
                                    mute_w,
                                    btn_sm,
                                ),
                                if app_muted {
                                    ButtonVariant::TabActive
                                } else {
                                    ButtonVariant::Ghost
                                },
                            );
                        }
                        painter.icon(
                            canvas,
                            &clear_id,
                            "trash",
                            rect(
                                right(inner) - clear_w,
                                inner.y + (inner.height - btn_sm) * 0.5,
                                clear_w,
                                btn_sm,
                            ),
                            ButtonVariant::Ghost,
                        );
                    }
                    NotifRow::Card(entry, meta) => {
                        painter.card(canvas, row);
                        let id = format!("notification:{}", entry.id);
                        let card_state = painter.interaction.state(&id);
                        if card_state.focused || card_state.hovered {
                            canvas.border(
                                row,
                                canvas.theme.radius(Style::RADIUS_XL),
                                canvas.color(if card_state.focused {
                                    ColorRole::Secondary
                                } else {
                                    ColorRole::Hover
                                }),
                                if card_state.focused {
                                    Style::FOCUS_RING_WIDTH
                                } else {
                                    Style::BORDER_WIDTH
                                },
                            );
                        }
                        canvas.hit(&id, row, card_state);
                        let inner = inset(row, pad, pad);
                        let side = painter.px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS);
                        let icon_rect = rect(inner.x, inner.y, side, side);
                        if let Some(tex) = meta.and_then(|m| m.icon) {
                            let mut img = Image::new(tex, ImageFitMode::Cover);
                            img.style.radius = canvas.theme.radius(Style::RADIUS_MD);
                            img.draw(canvas, icon_rect);
                        } else {
                            canvas.glyph(
                                icon_rect,
                                nonempty(entry.glyph, "bell"),
                                painter.px(TAB_GLYPH),
                                canvas.color(ColorRole::OnSurfaceVariant),
                            );
                        }
                        let x = inner.x + side + pad;
                        let delete_rect = rect(right(inner) - btn_sm, inner.y, btn_sm, btn_sm);
                        let expand_rect =
                            rect(delete_rect.x - gap - btn_sm, inner.y, btn_sm, btn_sm);
                        let ts_text = meta.map_or("", |m| m.timestamp_text);
                        let ts_w = if ts_text.is_empty() {
                            0.0
                        } else {
                            painter
                                .label(
                                    canvas,
                                    ts_text,
                                    Style::FONT_SIZE_MINI,
                                    400,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .measure(canvas, None)
                                .width
                                + gap
                        };
                        let title_w = (expand_rect.x - x - ts_w - gap).max(0.0);
                        let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                        painter
                            .label(
                                canvas,
                                nonempty(entry.title, "Untitled"),
                                Style::FONT_SIZE_BODY,
                                700,
                                ColorRole::OnSurface,
                            )
                            .draw(canvas, rect(x, inner.y, title_w, title_h));
                        if !ts_text.is_empty() {
                            painter
                                .label(
                                    canvas,
                                    ts_text,
                                    Style::FONT_SIZE_MINI,
                                    400,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .draw(
                                    canvas,
                                    rect(x + title_w + gap * 0.5, inner.y, ts_w, title_h),
                                );
                        }
                        let expanded = meta.is_some_and(|m| m.expanded);
                        painter.icon(
                            canvas,
                            &format!("notification-expand:{}", entry.id),
                            if expanded {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            expand_rect,
                            ButtonVariant::Ghost,
                        );
                        painter.icon(
                            canvas,
                            &format!("notification-delete:{}", entry.id),
                            "x",
                            delete_rect,
                            ButtonVariant::Ghost,
                        );
                        let width = (right(inner) - x).max(0.0);
                        let body_lines = if expanded { 4 } else { 2 };
                        let replying = is_replying(entry.id);
                        let reply_reserved = if replying { reply_h + gap } else { 0.0 };
                        let actions_reserved = meta.map_or(0.0, |m| {
                            if m.actions.is_empty() {
                                0.0
                            } else {
                                action_h + gap
                            }
                        }) + reply_reserved;
                        painter
                            .label(
                                canvas,
                                entry.body,
                                Style::FONT_SIZE_CAPTION,
                                400,
                                ColorRole::OnSurfaceVariant,
                            )
                            .multiline(TextWrap::WordOrGlyph, body_lines, true)
                            .draw(
                                canvas,
                                rect(
                                    x,
                                    inner.y + title_h,
                                    width,
                                    (inner.height - title_h - actions_reserved).max(0.0),
                                ),
                            );
                        if let Some(meta) = meta.filter(|m| !m.actions.is_empty()) {
                            let mut ax = x;
                            let ay = bottom(inner) - reply_reserved - action_h;
                            for &(key, label) in meta.actions.iter().take(3) {
                                let bw = (painter
                                    .label(
                                        canvas,
                                        label,
                                        Style::FONT_SIZE_CAPTION,
                                        400,
                                        ColorRole::OnSurface,
                                    )
                                    .measure(canvas, None)
                                    .width
                                    + 2.0 * gap)
                                    .min((right(inner) - ax).max(0.0));
                                if bw <= 4.0 {
                                    break;
                                }
                                let aid = format!("notification-action:{}:{key}", entry.id);
                                Button {
                                    state: painter.interaction.state(&aid),
                                    font_size: Some(painter.px(Style::FONT_SIZE_CAPTION)),
                                    padding_x: Some(gap),
                                    ..Button::new(&aid, label, ButtonVariant::Tonal)
                                }
                                .draw(canvas, rect(ax, ay, bw, action_h));
                                ax += bw + gap;
                            }
                        }
                        if replying {
                            let ry = bottom(inner) - reply_h;
                            let btn_w = reply_h;
                            let xs = painter.px(Style::SPACE_XS);
                            let input_w = (width - 2.0 * btn_w - 2.0 * xs).max(1.0);
                            let mut input = state.reply_input.cloned().unwrap_or_else(|| {
                                let mut ti = TextInput::new("");
                                ti.focus(true, state.now_ms);
                                ti
                            });
                            if input.placeholder.is_empty() {
                                input.placeholder = "Reply...".to_owned();
                            }
                            let mut rstate = painter.interaction.state("notification-reply-input");
                            rstate.focused = true;
                            input.draw(
                                canvas,
                                "notification-reply-input",
                                rect(x, ry, input_w, reply_h),
                                TextInputStyle {
                                    font_family: &painter.style.font_family,
                                    surface_opacity: painter.style.card_opacity,
                                    ..TextInputStyle::default()
                                },
                                rstate,
                                state.now_ms,
                            );
                            painter.icon(
                                canvas,
                                &format!("notification-reply-send:{}", entry.id),
                                "send",
                                rect(x + input_w + xs, ry, btn_w, reply_h),
                                ButtonVariant::Primary,
                            );
                            painter.icon(
                                canvas,
                                &format!("notification-reply-cancel:{}", entry.id),
                                "x",
                                rect(right(inner) - btn_w, ry, btn_w, reply_h),
                                ButtonVariant::Tonal,
                            );
                        }
                    }
                }
            }
        },
    );
}

fn format_mm_ss(us: i64) -> String {
    let total_secs = (us.max(0) / 1_000_000) as u64;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

fn draw_sparkline(canvas: &mut ControlCanvas<'_>, bounds: Rect, samples: &[f32], role: ColorRole) {
    if samples.is_empty() || bounds.width <= 2.0 || bounds.height <= 2.0 {
        return;
    }
    canvas.rect(
        bounds,
        canvas.theme.radius(Style::RADIUS_SM),
        canvas.color(ColorRole::SurfaceContainerHigh),
    );
    let count = samples.len().min(32);
    let slice = &samples[samples.len() - count..];
    let gap = 2.0;
    let bar_w = ((bounds.width - gap * (count.saturating_sub(1) as f32)) / count as f32).max(1.5);
    let color = canvas.color(role);
    for (idx, &val) in slice.iter().enumerate() {
        let frac = (val / 100.0).clamp(0.04, 1.0);
        let h = (bounds.height * frac).max(2.0);
        let x = bounds.x + idx as f32 * (bar_w + gap);
        let y = bottom(bounds) - h;
        canvas.rect(rect(x, y, bar_w, h), bar_w * 0.35, color);
    }
}

fn cc_days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn cc_days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month = i32::from(month);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i32::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    i64::from(era * 146097 + day_of_era - 719468)
}

fn cc_iso_week(year: i32, month: u8, day: u8) -> u8 {
    let ordinal_days = cc_days_from_civil(year, month, day);
    let jan1 = cc_days_from_civil(year, 1, 1);
    let doy = (ordinal_days - jan1) as i32 + 1;
    let dow = ((ordinal_days + 3).rem_euclid(7) + 1) as i32;
    let week = (doy - dow + 10) / 7;
    if week < 1 {
        let prev_dec31 = cc_days_from_civil(year - 1, 12, 31);
        let prev_jan1 = cc_days_from_civil(year - 1, 1, 1);
        let prev_doy = (prev_dec31 - prev_jan1) as i32 + 1;
        let prev_dow = ((prev_dec31 + 3).rem_euclid(7) + 1) as i32;
        ((prev_doy - prev_dow + 10) / 7).clamp(1, 53) as u8
    } else if week > 52 {
        let dec31 = cc_days_from_civil(year, 12, 31);
        let dec31_dow = ((dec31 + 3).rem_euclid(7) + 1) as i32;
        if dec31_dow < 4 {
            1
        } else {
            53
        }
    } else {
        week as u8
    }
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
    let gap = painter.px(Style::SPACE_SM);
    let track_h = painter.px(Style::SLIDER_TRACK_HEIGHT);
    match tab {
        ControlCenterTab::System => {
            let overview_primary = {
                let who = match (config.username.is_empty(), config.host.is_empty()) {
                    (false, false) => format!("{}@{}", config.username, config.host),
                    (false, true) => config.username.clone(),
                    (true, false) => config.host.clone(),
                    (true, true) => String::new(),
                };
                match (who.is_empty(), config.compositor_label.is_empty()) {
                    (false, false) => format!("{who}  |  {}", config.compositor_label),
                    (false, true) => who,
                    (true, false) => config.compositor_label.clone(),
                    (true, true) => String::new(),
                }
            };
            let overview_secondary = match (config.uptime.is_empty(), config.version.is_empty()) {
                (false, false) => format!("{}  |  {}", config.uptime, config.version),
                (false, true) => config.uptime.clone(),
                (true, false) => config.version.clone(),
                (true, true) => String::new(),
            };
            let line_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
            let chip_h = painter.px(22.0);
            let has_health = !state.service_health.is_empty();
            let overview_lines = usize::from(!overview_primary.is_empty())
                + usize::from(!overview_secondary.is_empty());
            let section_title_h = painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM);
            let overview_h = (overview_lines > 0 || has_health).then_some(
                2.0 * pad
                    + section_title_h
                    + gap
                    + overview_lines as f32 * line_h
                    + if overview_lines > 1 { gap * 0.5 } else { 0.0 }
                    + if has_health {
                        chip_h + if overview_lines > 0 { gap * 0.75 } else { 0.0 }
                    } else {
                        0.0
                    },
            );
            let spark_h = painter.px(28.0);
            let core_h = if state.cpu_cores.is_empty() {
                0.0
            } else {
                painter.px(20.0) + gap * 0.6
            };
            let stat_card_h = 2.0 * side
                + pad
                + if state.cpu_history.is_empty() && state.ram_history.is_empty() {
                    0.0
                } else {
                    spark_h + gap
                }
                + core_h;
            let gpu_h = (state.gpu_percent.is_some()
                || !state.gpu_history.is_empty()
                || !state.gpu_vram_detail.is_empty())
            .then_some(
                2.0 * side
                    + pad
                    + if state.gpu_history.is_empty() {
                        0.0
                    } else {
                        spark_h + gap
                    },
            );
            let net_load_h = (!state.net_rx_rate.is_empty()
                || !state.net_tx_rate.is_empty()
                || !state.load_avg.is_empty())
            .then_some(2.0 * pad + section_title_h + gap + line_h);
            let proc_row_h = painter.px(Style::CONTROL_HEIGHT_SM);
            let proc_gap = painter.px(Style::SPACE_XS);
            let proc_count = state.top_processes.len().min(5);
            let proc_h = (proc_count > 0).then_some(
                2.0 * pad
                    + section_title_h
                    + gap
                    + proc_count as f32 * proc_row_h
                    + proc_count.saturating_sub(1) as f32 * proc_gap,
            );
            let row_h = painter.px(Style::CONTROL_HEIGHT_SM);
            let disks_h = (!state.disks.is_empty()).then_some(
                2.0 * pad
                    + section_title_h
                    + gap
                    + state.disks.len() as f32 * (row_h + track_h + gap),
            );
            let tool_btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
            let tools_h = 2.0 * pad + section_title_h + gap + tool_btn_h;
            let total_h = overview_h.map_or(0.0, |h| h + pad)
                + stat_card_h
                + pad
                + gpu_h.map_or(0.0, |h| h + pad)
                + net_load_h.map_or(0.0, |h| h + pad)
                + proc_h.map_or(0.0, |h| h + pad)
                + disks_h.map_or(0.0, |h| h + pad)
                + tools_h;
            painter.scroll(
                canvas,
                "system-scrollbar",
                body,
                total_h,
                state.scroll_offset,
                |canvas, offset| {
                    let mut y = body.y - offset;
                    if let Some(h) = overview_h {
                        let area = rect(body.x, y, body.width, h);
                        let mut rest = section(canvas, painter, "System Status", area, h);
                        if !overview_primary.is_empty() {
                            line_label(
                                canvas,
                                painter,
                                &overview_primary,
                                rect(rest.x, rest.y, rest.width, line_h),
                                ColorRole::OnSurface,
                            );
                            rest.y += line_h + gap * 0.5;
                        }
                        if !overview_secondary.is_empty() {
                            line_label(
                                canvas,
                                painter,
                                &overview_secondary,
                                rect(rest.x, rest.y, rest.width, line_h),
                                ColorRole::OnSurfaceVariant,
                            );
                            rest.y += line_h + gap * 0.75;
                        }
                        if has_health {
                            let count = state.service_health.len().min(4);
                            let chip_gap = painter.px(Style::SPACE_XS);
                            let chip_w = ((rest.width - chip_gap * count.saturating_sub(1) as f32)
                                / count as f32)
                                .max(1.0);
                            let dot_sz = painter.px(6.0);
                            let chip_r = canvas.theme.radius(Style::RADIUS_MD);
                            for (idx, &(svc_name, ok)) in
                                state.service_health.iter().take(count).enumerate()
                            {
                                let chip = rect(
                                    rest.x + idx as f32 * (chip_w + chip_gap),
                                    rest.y,
                                    chip_w,
                                    chip_h,
                                );
                                canvas.rect(
                                    chip,
                                    chip_r,
                                    canvas.color(ColorRole::SurfaceContainerHigh),
                                );
                                let dot_x = chip.x + painter.px(7.0);
                                let dot_y = chip.y + (chip.height - dot_sz) * 0.5;
                                canvas.rect(
                                    rect(dot_x, dot_y, dot_sz, dot_sz),
                                    dot_sz * 0.5,
                                    canvas.color(if ok {
                                        ColorRole::Primary
                                    } else {
                                        ColorRole::Error
                                    }),
                                );
                                painter
                                    .label(
                                        canvas,
                                        svc_name,
                                        Style::FONT_SIZE_MINI,
                                        600,
                                        if ok {
                                            ColorRole::OnSurface
                                        } else {
                                            ColorRole::OnSurfaceVariant
                                        },
                                    )
                                    .draw(
                                        canvas,
                                        rect(
                                            dot_x + dot_sz + painter.px(5.0),
                                            chip.y,
                                            (chip.width - dot_sz - painter.px(16.0)).max(1.0),
                                            chip.height,
                                        ),
                                    );
                            }
                        }
                        y += h + pad;
                    }
                    let w = ((body.width - pad) * 0.5).floor();
                    let cpu_sub = match (state.cpu_temp_c, state.cpu_freq_ghz) {
                        (Some(t), Some(f)) => {
                            format!("{:.0}% {t:.0}C {f:.2}GHz", state.model.cpu_percent)
                        }
                        (Some(t), None) => format!("{:.0}% {t:.0}C", state.model.cpu_percent),
                        (None, Some(f)) => format!("{:.0}% {f:.2}GHz", state.model.cpu_percent),
                        (None, None) => format!("{:.0}%", state.model.cpu_percent),
                    };
                    let ram_sub = match (state.ram_detail.is_empty(), state.swap_percent) {
                        (false, Some(s)) => {
                            format!(
                                "{:.0}% {} Swap {:.0}%",
                                state.model.ram_percent, state.ram_detail, s
                            )
                        }
                        (false, None) => {
                            format!("{:.0}% {}", state.model.ram_percent, state.ram_detail)
                        }
                        (true, Some(s)) => {
                            format!("{:.0}% Swap {:.0}%", state.model.ram_percent, s)
                        }
                        (true, None) => format!("{:.0}%", state.model.ram_percent),
                    };
                    for (index, (name, value, subtitle, history)) in [
                        ("CPU", state.model.cpu_percent, cpu_sub, state.cpu_history),
                        (
                            "Memory",
                            state.model.ram_percent,
                            ram_sub,
                            state.ram_history,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let area = rect(body.x + index as f32 * (w + pad), y, w, stat_card_h);
                        let rest = section(canvas, painter, name, area, stat_card_h);
                        let frac = (value / 100.0).clamp(0.0, 1.0);
                        ProgressBar {
                            progress: Progress::Determinate(frac),
                            ..ProgressBar::default()
                        }
                        .draw(canvas, rect(rest.x, rest.y, rest.width, track_h));
                        let label_h = painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS);
                        painter
                            .label(
                                canvas,
                                &subtitle,
                                Style::FONT_SIZE_MINI,
                                400,
                                ColorRole::OnSurfaceVariant,
                            )
                            .draw(
                                canvas,
                                rect(rest.x, rest.y + track_h + gap * 0.5, rest.width, label_h),
                            );
                        let mut sub_y = rest.y + track_h + gap * 0.5 + label_h + gap * 0.5;
                        if !history.is_empty() {
                            draw_sparkline(
                                canvas,
                                rect(rest.x, sub_y, rest.width, spark_h),
                                history,
                                if index == 0 {
                                    ColorRole::Primary
                                } else {
                                    ColorRole::Secondary
                                },
                            );
                            sub_y += spark_h + gap * 0.6;
                        }
                        if index == 0 && !state.cpu_cores.is_empty() {
                            let cores = state.cpu_cores.len().min(32);
                            let bars_h = painter.px(18.0);
                            let slot_w = (rest.width / cores as f32).max(2.0);
                            let bar_w = (slot_w - painter.px(2.0)).max(2.0);
                            let bg = canvas.color(ColorRole::SurfaceContainerHigh);
                            let fg = canvas.color(ColorRole::Primary);
                            let warn = canvas.color(ColorRole::Error);
                            for (c_idx, &pct) in state.cpu_cores.iter().take(cores).enumerate() {
                                let bx = rest.x + c_idx as f32 * slot_w;
                                canvas.rect(rect(bx, sub_y, bar_w, bars_h), 1.5, bg);
                                let bh = (bars_h * (pct / 100.0).clamp(0.06, 1.0)).max(2.0);
                                canvas.rect(
                                    rect(bx, sub_y + bars_h - bh, bar_w, bh),
                                    1.5,
                                    if pct >= 85.0 { warn } else { fg },
                                );
                            }
                        } else if index == 1 && core_h > 0.0 {
                            let cores_txt = if state.cpu_cores.is_empty() {
                                String::new()
                            } else {
                                format!("{} cores online", state.cpu_cores.len())
                            };
                            if !cores_txt.is_empty() {
                                painter
                                    .label(
                                        canvas,
                                        &cores_txt,
                                        Style::FONT_SIZE_MINI,
                                        500,
                                        ColorRole::OnSurfaceVariant,
                                    )
                                    .draw(
                                        canvas,
                                        rect(rest.x, sub_y, rest.width, painter.px(18.0)),
                                    );
                            }
                        }
                    }
                    y += stat_card_h + pad;
                    if let Some(h) = gpu_h {
                        let area = rect(body.x, y, body.width, h);
                        let rest = section(canvas, painter, "GPU", area, h);
                        let val = state.gpu_percent.unwrap_or(0.0);
                        ProgressBar {
                            progress: Progress::Determinate((val / 100.0).clamp(0.0, 1.0)),
                            ..ProgressBar::default()
                        }
                        .draw(canvas, rect(rest.x, rest.y, rest.width, track_h));
                        let mut parts = Vec::new();
                        if state.gpu_percent.is_some() {
                            parts.push(format!("{val:.0}%"));
                        }
                        if let Some(t) = state.gpu_temp_c {
                            parts.push(format!("{t:.0}C"));
                        }
                        if !state.gpu_vram_detail.is_empty() {
                            parts.push(format!("VRAM {}", state.gpu_vram_detail));
                        }
                        let sub = parts.join("  ");
                        let label_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                        line_label(
                            canvas,
                            painter,
                            &sub,
                            rect(rest.x, rest.y + track_h + gap * 0.5, rest.width, label_h),
                            ColorRole::OnSurfaceVariant,
                        );
                        if !state.gpu_history.is_empty() {
                            draw_sparkline(
                                canvas,
                                rect(
                                    rest.x,
                                    rest.y + track_h + gap * 0.5 + label_h + gap * 0.5,
                                    rest.width,
                                    spark_h,
                                ),
                                state.gpu_history,
                                ColorRole::Tertiary,
                            );
                        }
                        y += h + pad;
                    }
                    if let Some(h) = net_load_h {
                        let area = rect(body.x, y, body.width, h);
                        let rest = section(canvas, painter, "Network & Load", area, h);
                        let net_line =
                            if !state.net_rx_rate.is_empty() || !state.net_tx_rate.is_empty() {
                                format!(
                                    "Rx {}   Tx {}{}",
                                    nonempty(state.net_rx_rate, "0 B/s"),
                                    nonempty(state.net_tx_rate, "0 B/s"),
                                    if state.load_avg.is_empty() {
                                        String::new()
                                    } else {
                                        format!("   Load {}", state.load_avg)
                                    }
                                )
                            } else {
                                format!("Load: {}", state.load_avg)
                            };
                        line_label(
                            canvas,
                            painter,
                            &net_line,
                            rest,
                            ColorRole::OnSurfaceVariant,
                        );
                        y += h + pad;
                    }
                    if let Some(h) = proc_h {
                        let area = rect(body.x, y, body.width, h);
                        painter.card(canvas, area);
                        let inner = inset(area, pad, pad);
                        let sort_w = painter.px(44.0);
                        let sort_gap = painter.px(Style::SPACE_XS);
                        painter
                            .label(
                                canvas,
                                "Top Processes",
                                Style::FONT_SIZE_CAPTION,
                                700,
                                ColorRole::Primary,
                            )
                            .draw(
                                canvas,
                                rect(
                                    inner.x,
                                    inner.y,
                                    (inner.width - 2.0 * sort_w - sort_gap - gap).max(1.0),
                                    section_title_h,
                                ),
                            );
                        let ram_x = right(inner) - sort_w;
                        let cpu_x = ram_x - sort_gap - sort_w;
                        for (id, text, x, active) in [
                            ("sys-sort:cpu", "CPU", cpu_x, !state.process_sort_ram),
                            ("sys-sort:ram", "RAM", ram_x, state.process_sort_ram),
                        ] {
                            Button {
                                state: painter.interaction.state(id),
                                font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                                padding_x: Some(painter.px(Style::SPACE_XS)),
                                ..Button::new(
                                    id,
                                    text,
                                    if active {
                                        ButtonVariant::TabActive
                                    } else {
                                        ButtonVariant::Tonal
                                    },
                                )
                            }
                            .draw(canvas, rect(x, inner.y, sort_w, section_title_h));
                        }
                        let mut py = inner.y + section_title_h + gap;
                        let kill_sz = painter.px(26.0);
                        let stats_w = painter.px(116.0);
                        for proc_item in state.top_processes.iter().take(5) {
                            let row = rect(inner.x, py, inner.width, proc_row_h);
                            row_background(canvas, row);
                            let ri = inset(row, painter.px(8.0), 0.0);
                            let name_w = (ri.width - stats_w - kill_sz - gap).max(1.0);
                            painter
                                .label(
                                    canvas,
                                    proc_item.name,
                                    Style::FONT_SIZE_CAPTION,
                                    600,
                                    ColorRole::OnSurface,
                                )
                                .draw(canvas, rect(ri.x, ri.y, name_w, ri.height));
                            let metric =
                                format!("{:4.1}%  {:4}M", proc_item.cpu_percent, proc_item.ram_mb);
                            let mut mlbl = painter.label(
                                canvas,
                                &metric,
                                Style::FONT_SIZE_MINI,
                                500,
                                ColorRole::OnSurfaceVariant,
                            );
                            mlbl.align = TextAlign::End;
                            mlbl.draw(
                                canvas,
                                rect(
                                    right(ri) - kill_sz - gap * 0.5 - stats_w,
                                    ri.y,
                                    stats_w,
                                    ri.height,
                                ),
                            );
                            let kill_id = format!("sys-kill:{}", proc_item.pid);
                            painter.icon(
                                canvas,
                                &kill_id,
                                "x",
                                rect(
                                    right(ri) - kill_sz,
                                    ri.y + (ri.height - kill_sz) * 0.5,
                                    kill_sz,
                                    kill_sz,
                                ),
                                ButtonVariant::Ghost,
                            );
                            py += proc_row_h + proc_gap;
                        }
                        y += h + pad;
                    }
                    if let Some(h) = disks_h {
                        let area = rect(body.x, y, body.width, h);
                        let mut rest = section(canvas, painter, "Storage", area, h);
                        for disk in state.disks {
                            let label = if disk.detail.is_empty() {
                                format!("{}  {:.0}%", disk.mount, disk.used_percent)
                            } else {
                                format!(
                                    "{}  {} ({:.0}%)",
                                    disk.mount, disk.detail, disk.used_percent
                                )
                            };
                            line_label(
                                canvas,
                                painter,
                                &label,
                                rect(rest.x, rest.y, rest.width, row_h),
                                ColorRole::OnSurface,
                            );
                            ProgressBar {
                                progress: Progress::Determinate(
                                    (disk.used_percent / 100.0).clamp(0.0, 1.0),
                                ),
                                ..ProgressBar::default()
                            }
                            .draw(canvas, rect(rest.x, rest.y + row_h, rest.width, track_h));
                            rest.y += row_h + track_h + gap;
                        }
                        y += h + pad;
                    }
                    let tools_area = rect(body.x, y, body.width, tools_h);
                    let tools_rest = section(canvas, painter, "Quick Tools", tools_area, tools_h);
                    let tool_gap = painter.px(Style::SPACE_XS);
                    let tools = [
                        ("sys-tool:btop", "btop", "terminal"),
                        ("sys-tool:mirror", "Mirrors", "server"),
                        ("sys-tool:vm", "VMs", "cpu"),
                        ("sys-tool:theme-hub", "Themes", "palette"),
                        ("sys-tool:keybinds", "Keys", "keyboard"),
                    ];
                    let tw = ((tools_rest.width - tool_gap * (tools.len() - 1) as f32)
                        / tools.len() as f32)
                        .max(1.0);
                    for (idx, (id, label, glyph)) in tools.into_iter().enumerate() {
                        Button {
                            state: painter.interaction.state(id),
                            leading: Some(glyph),
                            glyph_size: Some(painter.px(14.0)),
                            font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(painter.px(Style::SPACE_XS)),
                            ..Button::new(id, label, ButtonVariant::Tonal)
                        }
                        .draw(
                            canvas,
                            rect(
                                tools_rest.x + idx as f32 * (tw + tool_gap),
                                tools_rest.y,
                                tw,
                                tool_btn_h,
                            ),
                        );
                    }
                },
            );
        }
        ControlCenterTab::Capture => {
            let section_title_h = painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM);
            let btn_h = painter.px(Style::CONTROL_HEIGHT_SM);
            let btn_gap = painter.px(Style::SPACE_XS);
            let rec_h = 2.0 * pad + section_title_h + gap + 2.0 * btn_h + btn_gap;
            let disp_h = 2.0 * pad + section_title_h + gap + 2.0 * btn_h + btn_gap;
            let shot_h = 2.0 * pad + section_title_h + gap + btn_h;
            let total_h = rec_h + pad + disp_h + pad + shot_h;
            painter.scroll(
                canvas,
                "capture-scrollbar",
                body,
                total_h,
                state.scroll_offset,
                |canvas, offset| {
                    let mut y = body.y - offset;
                    let draw_header =
                        |canvas: &mut ControlCanvas<'_>,
                         inner: Rect,
                         title: &str,
                         active: bool,
                         status: &str,
                         active_role: ColorRole| {
                            let badge_w = painter.px(88.0);
                            painter
                                .label(
                                    canvas,
                                    title,
                                    Style::FONT_SIZE_CAPTION,
                                    700,
                                    ColorRole::Primary,
                                )
                                .draw(
                                    canvas,
                                    rect(
                                        inner.x,
                                        inner.y,
                                        (inner.width - badge_w - gap).max(1.0),
                                        section_title_h,
                                    ),
                                );
                            let badge =
                                rect(right(inner) - badge_w, inner.y, badge_w, section_title_h);
                            canvas.rect(
                                badge,
                                canvas.theme.radius(Style::RADIUS_MD),
                                canvas.color(if active {
                                    active_role
                                } else {
                                    ColorRole::SurfaceContainerHigh
                                }),
                            );
                            centered_label(painter.label(
                                canvas,
                                status,
                                Style::FONT_SIZE_MINI,
                                700,
                                if active {
                                    ColorRole::OnPrimary
                                } else {
                                    ColorRole::OnSurfaceVariant
                                },
                            ))
                            .draw(canvas, badge);
                        };

                    let rec_card = rect(body.x, y, body.width, rec_h);
                    painter.card(canvas, rec_card);
                    let rec_in = inset(rec_card, pad, pad);
                    draw_header(
                        canvas,
                        rec_in,
                        "Screen Recording",
                        state.recording_active,
                        if state.recording_active {
                            nonempty(state.recording_label, "Recording")
                        } else {
                            "Idle"
                        },
                        ColorRole::Error,
                    );
                    let ry1 = rec_in.y + section_title_h + gap;
                    let w3 = ((rec_in.width - 2.0 * btn_gap) / 3.0).max(1.0);
                    for (idx, (id, label, glyph)) in [
                        ("cap-record:full", "Full Screen", "video"),
                        ("cap-record:region", "Region", "crop"),
                        ("cap-record:gif", "GIF", "photo"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        Button {
                            state: painter.interaction.state(id),
                            leading: Some(glyph),
                            glyph_size: Some(painter.px(14.0)),
                            font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(painter.px(Style::SPACE_XS)),
                            ..Button::new(id, label, ButtonVariant::Tonal)
                        }
                        .draw(
                            canvas,
                            rect(rec_in.x + idx as f32 * (w3 + btn_gap), ry1, w3, btn_h),
                        );
                    }
                    let ry2 = ry1 + btn_h + btn_gap;
                    let w2 = ((rec_in.width - btn_gap) * 0.5).max(1.0);
                    Button {
                        state: painter.interaction.state("cap-record:audio"),
                        leading: Some("mic"),
                        glyph_size: Some(painter.px(14.0)),
                        font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                        padding_x: Some(painter.px(Style::SPACE_XS)),
                        ..Button::new("cap-record:audio", "With Audio", ButtonVariant::Tonal)
                    }
                    .draw(canvas, rect(rec_in.x, ry2, w2, btn_h));
                    Button {
                        state: painter.interaction.state("cap-record:stop"),
                        leading: Some("player-stop"),
                        glyph_size: Some(painter.px(14.0)),
                        font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                        padding_x: Some(painter.px(Style::SPACE_XS)),
                        ..Button::new(
                            "cap-record:stop",
                            "Stop Recording",
                            if state.recording_active {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Tonal
                            },
                        )
                    }
                    .draw(canvas, rect(rec_in.x + w2 + btn_gap, ry2, w2, btn_h));
                    y += rec_h + pad;

                    let disp_card = rect(body.x, y, body.width, disp_h);
                    painter.card(canvas, disp_card);
                    let disp_in = inset(disp_card, pad, pad);
                    draw_header(
                        canvas,
                        disp_in,
                        "Display & Share",
                        state.sharing_active,
                        if state.sharing_active {
                            nonempty(state.sharing_label, "Active")
                        } else {
                            "Idle"
                        },
                        ColorRole::Primary,
                    );
                    let dy1 = disp_in.y + section_title_h + gap;
                    for (idx, (id, label, glyph)) in [
                        ("cap-display:menu", "Display Menu", "device-desktop"),
                        ("cap-display:present", "Present", "presentation"),
                        ("cap-display:virtual", "Virtual Share", "screen-share"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        Button {
                            state: painter.interaction.state(id),
                            leading: Some(glyph),
                            glyph_size: Some(painter.px(14.0)),
                            font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(painter.px(Style::SPACE_XS)),
                            ..Button::new(id, label, ButtonVariant::Tonal)
                        }
                        .draw(
                            canvas,
                            rect(disp_in.x + idx as f32 * (w3 + btn_gap), dy1, w3, btn_h),
                        );
                    }
                    let dy2 = dy1 + btn_h + btn_gap;
                    for (idx, (id, label, glyph, variant)) in [
                        (
                            "cap-display:push",
                            "Push/Pull Win",
                            "external-link",
                            ButtonVariant::Tonal,
                        ),
                        (
                            "cap-display:preview",
                            "Preview",
                            "eye",
                            ButtonVariant::Tonal,
                        ),
                        (
                            "cap-display:stop",
                            "Stop Share",
                            "x",
                            if state.sharing_active {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Tonal
                            },
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        Button {
                            state: painter.interaction.state(id),
                            leading: Some(glyph),
                            glyph_size: Some(painter.px(14.0)),
                            font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(painter.px(Style::SPACE_XS)),
                            ..Button::new(id, label, variant)
                        }
                        .draw(
                            canvas,
                            rect(disp_in.x + idx as f32 * (w3 + btn_gap), dy2, w3, btn_h),
                        );
                    }
                    y += disp_h + pad;

                    let shot_card = rect(body.x, y, body.width, shot_h);
                    let shot_rest =
                        section(canvas, painter, "Screenshots & Color", shot_card, shot_h);
                    let w4 = ((shot_rest.width - 3.0 * btn_gap) / 4.0).max(1.0);
                    for (idx, (id, label, glyph)) in [
                        ("cap-shot:full", "Full", "device-desktop"),
                        ("cap-shot:region", "Region", "crop"),
                        ("cap-shot:window", "Window", "app-window"),
                        ("cap-shot:color", "Color", "color-picker"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        Button {
                            state: painter.interaction.state(id),
                            leading: Some(glyph),
                            glyph_size: Some(painter.px(14.0)),
                            font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                            padding_x: Some(painter.px(Style::SPACE_XS)),
                            ..Button::new(id, label, ButtonVariant::Tonal)
                        }
                        .draw(
                            canvas,
                            rect(
                                shot_rest.x + idx as f32 * (w4 + btn_gap),
                                shot_rest.y,
                                w4,
                                btn_h,
                            ),
                        );
                    }
                },
            );
        }
        ControlCenterTab::Monitor => {
            let min_floor = f64::from(state.minimum_brightness.clamp(0.0, 0.99));
            if state.monitors.is_empty() {
                let rest = section(
                    canvas,
                    painter,
                    "Display Brightness",
                    body,
                    2.0 * side + pad,
                );
                let val = f64::from(state.model.brightness).max(min_floor);
                Slider::new(ValueRange::new(min_floor, 1.0, 0.01), val).draw(
                    canvas,
                    "slider:brightness",
                    rest,
                    painter.interaction.state("slider:brightness"),
                );
            } else {
                let has_sub = !state.monitor_subtitles.is_empty()
                    || !state.monitor_disabled_reasons.is_empty();
                let sub_h = if has_sub {
                    painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS)
                } else {
                    0.0
                };
                let card_h = 2.0 * side + pad + sub_h;
                let slider_h = painter.px(Style::CONTROL_HEIGHT);
                let value_w = painter.px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS);
                let glyph_w = painter.px(Style::BASE_GLYPH_SIZE);
                painter.scroll(
                    canvas,
                    "monitor-scrollbar",
                    body,
                    rows_extent(card_h, pad, state.monitors.len()),
                    state.scroll_offset,
                    |canvas, offset| {
                        for (index, monitor) in state.monitors.iter().enumerate() {
                            let Some(card) = visible_row(body, card_h, pad, index, offset) else {
                                continue;
                            };
                            let label = nonempty(monitor.label, nonempty(monitor.id, "Display"));
                            let mut rest = section(canvas, painter, label, card, card_h);
                            if let Some(sub) = state
                                .monitor_subtitles
                                .get(index)
                                .copied()
                                .filter(|s| !s.is_empty())
                            {
                                painter
                                    .label(
                                        canvas,
                                        sub,
                                        Style::FONT_SIZE_CAPTION,
                                        400,
                                        ColorRole::OnSurfaceVariant,
                                    )
                                    .draw(canvas, rect(rest.x, rest.y, rest.width, sub_h));
                                rest.y += sub_h;
                                rest.height = (rest.height - sub_h).max(0.0);
                            }
                            let slider_id = format!("slider:monitor:{index}");
                            let clamped = monitor.brightness.clamp(min_floor as f32, 1.0);
                            let sh = slider_h.min(rest.height);
                            canvas.glyph(
                                rect(rest.x, rest.y, glyph_w, sh),
                                "brightness-low",
                                glyph_w,
                                canvas.color(ColorRole::OnSurfaceVariant),
                            );
                            let track_x = rest.x + glyph_w + gap * 0.5;
                            let track = rect(
                                track_x,
                                rest.y,
                                (right(rest) - track_x - glyph_w - value_w - gap * 1.5).max(1.0),
                                sh,
                            );
                            Slider::new(ValueRange::new(min_floor, 1.0, 0.01), f64::from(clamped))
                                .draw(
                                    canvas,
                                    &slider_id,
                                    track,
                                    ControlState {
                                        disabled: !monitor.controllable,
                                        ..painter.interaction.state(&slider_id)
                                    },
                                );
                            canvas.glyph(
                                rect(right(track) + gap * 0.5, rest.y, glyph_w, sh),
                                "brightness-high",
                                glyph_w,
                                canvas.color(ColorRole::OnSurfaceVariant),
                            );
                            let pct = if monitor.controllable {
                                format!("{:.0}%", clamped * 100.0)
                            } else {
                                "N/A".to_owned()
                            };
                            let mut pct_label = painter.label(
                                canvas,
                                &pct,
                                Style::FONT_SIZE_BODY,
                                700,
                                ColorRole::OnSurface,
                            );
                            pct_label.align = TextAlign::End;
                            pct_label
                                .draw(canvas, rect(right(rest) - value_w, rest.y, value_w, sh));
                            if !monitor.controllable {
                                if let Some(reason) = state
                                    .monitor_disabled_reasons
                                    .get(index)
                                    .copied()
                                    .filter(|s| !s.is_empty())
                                {
                                    painter
                                        .label(
                                            canvas,
                                            reason,
                                            Style::FONT_SIZE_MINI,
                                            400,
                                            ColorRole::OnSurfaceVariant,
                                        )
                                        .draw(canvas, rect(rest.x, rest.y + sh, rest.width, sub_h));
                                }
                            }
                        }
                    },
                );
            }
        }
        ControlCenterTab::Media => {
            let rest = section(canvas, painter, "Now Playing", body, body.height);
            let mut top_y = rest.y;
            if state.media_players.len() > 1 {
                let chip_h = painter.px(Style::CONTROL_HEIGHT_SM);
                let shown = state.media_players.len().min(4);
                let chip_w =
                    ((rest.width - gap * (shown.saturating_sub(1) as f32)) / shown as f32).max(1.0);
                for (idx, player) in state.media_players.iter().take(shown).enumerate() {
                    let active = *player == state.active_media_player;
                    let id = format!("media-player:{idx}");
                    Button {
                        state: painter.interaction.state(&id),
                        ..Button::new(
                            &id,
                            player,
                            if active {
                                ButtonVariant::TabActive
                            } else {
                                ButtonVariant::Tonal
                            },
                        )
                    }
                    .draw(
                        canvas,
                        rect(rest.x + idx as f32 * (chip_w + gap), top_y, chip_w, chip_h),
                    );
                }
                top_y += chip_h + gap;
            }
            let avail_h = (bottom(rest) - top_y).max(0.0);
            let has_spectrum = config.media_show_visualizer && !state.media_spectrum.is_empty();
            let spec_h = if has_spectrum {
                painter.px(24.0) + gap
            } else {
                0.0
            };
            let seek_h = painter.px(Style::CONTROL_HEIGHT_SM) + gap;
            let width = (rest.width * 0.42)
                .min(avail_h - 2.6 * side - seek_h - spec_h)
                .max(48.0);
            let art = rect(
                centered(rest, width, width).x,
                top_y + pad * 0.35,
                width,
                width,
            );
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
            let mut y = bottom(art) + pad * 0.75;
            let title = nonempty(&state.model.media_title, "Nothing Playing");
            centered_label(painter.label(
                canvas,
                title,
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            ))
            .draw(canvas, rect(rest.x, y, rest.width, side * 0.75));
            y += side * 0.75;
            centered_label(painter.label(
                canvas,
                &state.model.media_artist,
                Style::FONT_SIZE_CAPTION,
                400,
                ColorRole::OnSurfaceVariant,
            ))
            .draw(canvas, rect(rest.x, y, rest.width, side * 0.45));
            y += side * 0.55;
            if has_spectrum {
                let spec_rect = rect(rest.x, y, rest.width, painter.px(22.0));
                let bars = state.media_spectrum.len().min(32);
                let bar_gap = painter.px(2.0);
                let bar_w = ((spec_rect.width - bar_gap * (bars.saturating_sub(1) as f32))
                    / bars as f32)
                    .max(2.0);
                let bar_color = canvas.color(ColorRole::Primary).multiply_alpha(0.85);
                for (idx, &amp) in state.media_spectrum.iter().take(bars).enumerate() {
                    let h = (spec_rect.height * amp.clamp(0.05, 1.0)).max(2.0);
                    canvas.rect(
                        rect(
                            spec_rect.x + idx as f32 * (bar_w + bar_gap),
                            bottom(spec_rect) - h,
                            bar_w,
                            h,
                        ),
                        bar_w * 0.4,
                        bar_color,
                    );
                }
                y += spec_h;
            }
            let seek_row_h = painter.px(Style::CONTROL_HEIGHT_SM);
            let time_w = painter.px(42.0);
            let pos_str = format_mm_ss(state.media_position_us);
            let len_str = format_mm_ss(state.media_length_us);
            let seek_frac = if state.media_length_us > 0 {
                (state.media_position_us as f64 / state.media_length_us as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            painter
                .label(
                    canvas,
                    &pos_str,
                    Style::FONT_SIZE_MINI,
                    400,
                    ColorRole::OnSurfaceVariant,
                )
                .draw(canvas, rect(rest.x, y, time_w, seek_row_h));
            let seek_track = rect(
                rest.x + time_w + gap,
                y,
                (rest.width - 2.0 * time_w - 2.0 * gap).max(1.0),
                seek_row_h,
            );
            Slider::new(ValueRange::new(0.0, 1.0, 0.005), seek_frac).draw(
                canvas,
                "slider:media-seek",
                seek_track,
                ControlState {
                    disabled: state.media_length_us <= 0,
                    ..painter.interaction.state("slider:media-seek")
                },
            );
            let mut end_lbl = painter.label(
                canvas,
                &len_str,
                Style::FONT_SIZE_MINI,
                400,
                ColorRole::OnSurfaceVariant,
            );
            end_lbl.align = TextAlign::End;
            end_lbl.draw(canvas, rect(right(rest) - time_w, y, time_w, seek_row_h));
            y += seek_row_h + gap * 0.5;
            let small = painter.px(Style::CONTROL_HEIGHT_SM);
            let loop_active =
                !state.media_loop.is_empty() && !state.media_loop.eq_ignore_ascii_case("none");
            let loop_glyph = if state.media_loop.eq_ignore_ascii_case("track") {
                "repeat-once"
            } else {
                "repeat"
            };
            let controls_w = 3.0 * side + 2.0 * small + 4.0 * gap;
            let x = centered(rest, controls_w, side).x;
            let ctrl_y = y;
            let small_y = ctrl_y + ((side - small) * 0.5).floor();
            painter.icon(
                canvas,
                "media-shuffle",
                "arrows-shuffle",
                rect(x, small_y, small, small),
                if state.media_shuffle {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Ghost
                },
            );
            let mid_x = x + small + gap;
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
                    rect(mid_x + index as f32 * (side + gap), ctrl_y, side, side),
                    if index == 1 {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    },
                );
            }
            painter.icon(
                canvas,
                "media-loop",
                loop_glyph,
                rect(mid_x + 3.0 * (side + gap), small_y, small, small),
                if loop_active {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Ghost
                },
            );
        }
        ControlCenterTab::Calendar => {
            if state.calendar_year > 0 {
                let month = state.calendar_month.clamp(1, 12);
                let month_names = [
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December",
                ];
                let heading_text = format!(
                    "{} {}",
                    month_names[usize::from(month - 1)],
                    state.calendar_year
                );
                let btn_sm = painter.px(Style::CONTROL_HEIGHT_SM);
                let day_row_h = painter.px(30.0);
                let grid_h = 2.0 * pad + btn_sm + gap + painter.px(18.0) + 6.0 * day_row_h;
                let grid_card = rect(body.x, body.y, body.width, grid_h);
                painter.card(canvas, grid_card);
                let inner = inset(grid_card, pad, pad);
                painter.icon(
                    canvas,
                    "cc-cal-prev",
                    "chevron-left",
                    rect(inner.x, inner.y, btn_sm, btn_sm),
                    ButtonVariant::Tonal,
                );
                let today_w = painter.px(56.0);
                painter.icon(
                    canvas,
                    "cc-cal-next",
                    "chevron-right",
                    rect(right(inner) - btn_sm, inner.y, btn_sm, btn_sm),
                    ButtonVariant::Tonal,
                );
                Button {
                    state: painter.interaction.state("cc-cal-today"),
                    font_size: Some(painter.px(Style::FONT_SIZE_MINI)),
                    padding_x: Some(painter.px(Style::SPACE_SM)),
                    ..Button::new("cc-cal-today", "Today", ButtonVariant::Tonal)
                }
                .draw(
                    canvas,
                    rect(
                        right(inner) - btn_sm - gap - today_w,
                        inner.y,
                        today_w,
                        btn_sm,
                    ),
                );
                centered_label(painter.label(
                    canvas,
                    &heading_text,
                    Style::FONT_SIZE_BODY,
                    700,
                    ColorRole::Primary,
                ))
                .draw(
                    canvas,
                    rect(
                        inner.x + btn_sm + gap,
                        inner.y,
                        (inner.width - 2.0 * btn_sm - today_w - 3.0 * gap).max(0.0),
                        btn_sm,
                    ),
                );
                let wk_w = if config.calendar_show_week_numbers {
                    painter.px(24.0)
                } else {
                    0.0
                };
                let grid_x = inner.x + wk_w;
                let col_w = (inner.width - wk_w) / 7.0;
                let wd_y = inner.y + btn_sm + gap;
                let weekdays = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
                let start_wd = config.calendar_first_weekday % 7;
                for col in 0..7 {
                    let wd = (start_wd + col) % 7;
                    centered_label(painter.label(
                        canvas,
                        weekdays[wd],
                        Style::FONT_SIZE_MINI,
                        500,
                        ColorRole::OnSurfaceVariant,
                    ))
                    .draw(
                        canvas,
                        rect(grid_x + col as f32 * col_w, wd_y, col_w, painter.px(18.0)),
                    );
                }
                let first_dow =
                    (cc_days_from_civil(state.calendar_year, month, 1) + 3).rem_euclid(7) as usize;
                let offset = (first_dow + 7 - start_wd) % 7;
                let last_day = cc_days_in_month(state.calendar_year, month);
                let date_y = wd_y + painter.px(18.0);
                for slot in 0..42 {
                    let row = slot / 7;
                    let col = slot % 7;
                    if col == 0 && config.calendar_show_week_numbers {
                        let ref_day = if slot < offset {
                            1
                        } else {
                            (slot - offset + 1).min(usize::from(last_day)) as u8
                        };
                        let wk = cc_iso_week(state.calendar_year, month, ref_day);
                        let wk_str = format!("{wk}");
                        centered_label(painter.label(
                            canvas,
                            &wk_str,
                            Style::FONT_SIZE_MINI,
                            400,
                            ColorRole::OnSurfaceVariant,
                        ))
                        .draw(
                            canvas,
                            rect(inner.x, date_y + row as f32 * day_row_h, wk_w, day_row_h),
                        );
                    }
                    if slot < offset || slot >= offset + usize::from(last_day) {
                        continue;
                    }
                    let day = (slot - offset + 1) as u8;
                    let cell = rect(
                        grid_x + col as f32 * col_w,
                        date_y + row as f32 * day_row_h,
                        col_w,
                        day_row_h,
                    );
                    let day_btn = centered(cell, painter.px(28.0), painter.px(28.0));
                    let id = format!("cc-cal-day:{day}");
                    let dstate = painter.interaction.state(&id);
                    let is_sel = state.calendar_selected_day == Some(day);
                    let is_today = state.calendar_today == Some(day);
                    let role = if is_sel {
                        canvas.rect(
                            day_btn,
                            day_btn.height * 0.5,
                            canvas.color(ColorRole::Primary),
                        );
                        ColorRole::OnPrimary
                    } else if dstate.hovered || dstate.focused {
                        canvas.rect(
                            day_btn,
                            canvas.theme.radius(Style::RADIUS_MD),
                            canvas.color(ColorRole::Hover),
                        );
                        ColorRole::OnHover
                    } else if is_today {
                        ColorRole::Primary
                    } else {
                        ColorRole::OnSurface
                    };
                    let d_str = day.to_string();
                    centered_label(painter.label(
                        canvas,
                        &d_str,
                        Style::FONT_SIZE_CAPTION,
                        if is_sel || is_today { 700 } else { 400 },
                        role,
                    ))
                    .draw(canvas, day_btn);
                    if state.calendar_event_days.contains(&day) {
                        let dot = painter.px(3.0);
                        canvas.rect(
                            rect(
                                day_btn.x + (day_btn.width - dot) * 0.5,
                                bottom(day_btn) - dot - 1.0,
                                dot,
                                dot,
                            ),
                            dot * 0.5,
                            canvas.color(if is_sel {
                                ColorRole::OnPrimary
                            } else {
                                ColorRole::Primary
                            }),
                        );
                    }
                    canvas.hit(&id, cell, dstate);
                }
                let ev_y = bottom(grid_card) + pad;
                let avail_h = (bottom(body) - ev_y).max(2.0 * side + pad);
                let rest = section(
                    canvas,
                    painter,
                    "Events",
                    rect(body.x, ev_y, body.width, avail_h),
                    avail_h,
                );
                if state.calendar_events.is_empty() {
                    line_label(
                        canvas,
                        painter,
                        "No upcoming events",
                        rest,
                        ColorRole::OnSurfaceVariant,
                    );
                } else {
                    let row_h = painter.px(Style::CONTROL_HEIGHT_SM);
                    let gap = painter.px(Style::SPACE_XS);
                    painter.scroll(
                        canvas,
                        "calendar-events-scrollbar",
                        rest,
                        rows_extent(row_h, gap, state.calendar_events.len()),
                        state.scroll_offset,
                        |canvas, offset| {
                            for (index, event_line) in state.calendar_events.iter().enumerate() {
                                let Some(row) = visible_row(rest, row_h, gap, index, offset) else {
                                    continue;
                                };
                                row_background(canvas, row);
                                let inner = inset(row, pad * 0.75, 0.0);
                                line_label(
                                    canvas,
                                    painter,
                                    event_line,
                                    inner,
                                    ColorRole::OnSurface,
                                );
                            }
                        },
                    );
                }
            } else {
                let rest = section(canvas, painter, "Today", body, 2.0 * side + pad);
                line_label(
                    canvas,
                    painter,
                    nonempty(&config.date_text, &state.model.date_text),
                    rest,
                    ColorRole::OnSurface,
                );
                let y = body.y + 2.0 * side + 2.0 * pad;
                let avail_h = (bottom(body) - y).max(2.0 * side + pad);
                let rest = section(
                    canvas,
                    painter,
                    "Events",
                    rect(body.x, y, body.width, avail_h),
                    avail_h,
                );
                if state.calendar_events.is_empty() {
                    line_label(
                        canvas,
                        painter,
                        "No upcoming events",
                        rest,
                        ColorRole::OnSurfaceVariant,
                    );
                } else {
                    let row_h = painter.px(Style::CONTROL_HEIGHT_SM);
                    let gap = painter.px(Style::SPACE_XS);
                    painter.scroll(
                        canvas,
                        "calendar-events-scrollbar",
                        rest,
                        rows_extent(row_h, gap, state.calendar_events.len()),
                        state.scroll_offset,
                        |canvas, offset| {
                            for (index, event_line) in state.calendar_events.iter().enumerate() {
                                let Some(row) = visible_row(rest, row_h, gap, index, offset) else {
                                    continue;
                                };
                                row_background(canvas, row);
                                let inner = inset(row, pad * 0.75, 0.0);
                                line_label(
                                    canvas,
                                    painter,
                                    event_line,
                                    inner,
                                    ColorRole::OnSurface,
                                );
                            }
                        },
                    );
                }
            }
        }
        ControlCenterTab::Weather => {
            let has_details = !state.weather_feels_like.is_empty()
                || !state.weather_humidity.is_empty()
                || !state.weather_wind.is_empty();
            let cond_h = 3.0 * side + if has_details { side } else { pad };
            let cond_card = rect(body.x, body.y, body.width, cond_h);
            let title_text = if state.weather_location.is_empty() {
                "Current Conditions".to_owned()
            } else {
                format!("Current Conditions  ({})", state.weather_location)
            };
            let rest = section(canvas, painter, &title_text, cond_card, cond_h);
            let btn_sm = painter.px(Style::CONTROL_HEIGHT_SM);
            painter.icon(
                canvas,
                "weather-refresh",
                "refresh",
                rect(right(rest) - btn_sm, rest.y, btn_sm, btn_sm),
                ButtonVariant::Ghost,
            );
            let glyph = rect(rest.x, rest.y, side, side);
            canvas.glyph(
                glyph,
                nonempty(state.weather_glyph, "weather-cloud-sun"),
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
                    rect(
                        right(glyph) + pad,
                        rest.y,
                        (rest.width - side - pad - btn_sm - gap).max(0.0),
                        side,
                    ),
                );
            line_label(
                canvas,
                painter,
                &state.model.weather_desc,
                rect(rest.x, rest.y + side, rest.width, side * 0.7),
                ColorRole::OnSurfaceVariant,
            );
            if has_details {
                let mut parts = Vec::new();
                if !state.weather_feels_like.is_empty() {
                    parts.push(format!("Feels {}", state.weather_feels_like));
                }
                if !state.weather_humidity.is_empty() {
                    parts.push(format!("Humidity {}", state.weather_humidity));
                }
                if !state.weather_wind.is_empty() {
                    parts.push(format!("Wind {}", state.weather_wind));
                }
                painter
                    .label(
                        canvas,
                        &parts.join("   "),
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    )
                    .draw(
                        canvas,
                        rect(rest.x, rest.y + side * 1.75, rest.width, side * 0.7),
                    );
            }
            if !state.weather_daily.is_empty() || !state.weather_hourly.is_empty() {
                let mode_y = bottom(cond_card) + pad;
                let seg_h = painter.px(Style::CONTROL_HEIGHT_SM);
                painter.segments(
                    canvas,
                    "weather-forecast-mode",
                    rect(body.x, mode_y, body.width, seg_h),
                    &["Daily", "Hourly"],
                    state.weather_forecast_mode.min(1),
                    true,
                );
                let list_y = mode_y + seg_h + pad;
                let list_rect = rect(body.x, list_y, body.width, (bottom(body) - list_y).max(0.0));
                let rows = if state.weather_forecast_mode == 1 {
                    state.weather_hourly
                } else {
                    state.weather_daily
                };
                let row_h = painter.px(Style::CONTROL_HEIGHT);
                painter.scroll(
                    canvas,
                    "weather-scrollbar",
                    list_rect,
                    rows_extent(row_h, gap, rows.len()),
                    state.scroll_offset,
                    |canvas, offset| {
                        for (idx, item) in rows.iter().enumerate() {
                            let Some(row) = visible_row(list_rect, row_h, gap, idx, offset) else {
                                continue;
                            };
                            list_row(
                                canvas,
                                painter,
                                row,
                                &format!("weather-row:{idx}"),
                                nonempty(item.glyph, "weather-cloud-sun"),
                                item.label,
                                &format!("{}  {}", item.temp, item.detail),
                                false,
                            );
                        }
                    },
                );
            }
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
            let mut y = body.y + side + pad;
            let bar_h = if state.screen_time_bars.is_empty() {
                0.0
            } else {
                painter.px(56.0) + gap
            };
            let summary_h = 2.0 * side + pad + bar_h;
            let rest = section(
                canvas,
                painter,
                "Usage",
                rect(body.x, y, body.width, summary_h),
                summary_h,
            );
            let total_text = nonempty(
                state.screen_time_total,
                nonempty(state.screen_time_text, "No usage data"),
            );
            line_label(
                canvas,
                painter,
                total_text,
                rect(
                    rest.x,
                    rest.y,
                    rest.width,
                    painter.px(Style::CONTROL_HEIGHT_SM),
                ),
                ColorRole::OnSurface,
            );
            if !state.screen_time_bars.is_empty() {
                let chart = rect(
                    rest.x,
                    rest.y + painter.px(Style::CONTROL_HEIGHT_SM) + gap * 0.5,
                    rest.width,
                    painter.px(52.0),
                );
                let count = state.screen_time_bars.len().min(24);
                let col_w = (chart.width / count as f32).max(2.0);
                let bar_w = (col_w - painter.px(2.0)).max(2.0);
                let color = canvas.color(ColorRole::Primary);
                for (idx, (_, frac)) in state.screen_time_bars.iter().take(count).enumerate() {
                    let h = (chart.height * frac.clamp(0.03, 1.0)).max(2.0);
                    canvas.rect(
                        rect(chart.x + idx as f32 * col_w, bottom(chart) - h, bar_w, h),
                        bar_w * 0.3,
                        color,
                    );
                }
            }
            y += summary_h + pad;
            if !state.screen_time_apps.is_empty() && y < bottom(body) {
                let apps_rect = rect(body.x, y, body.width, (bottom(body) - y).max(0.0));
                let apps_rest = section(
                    canvas,
                    painter,
                    "Most Used Applications",
                    apps_rect,
                    apps_rect.height,
                );
                let row_h = painter.px(Style::CONTROL_HEIGHT);
                painter.scroll(
                    canvas,
                    "screentime-scrollbar",
                    apps_rest,
                    rows_extent(row_h, gap, state.screen_time_apps.len()),
                    state.scroll_offset,
                    |canvas, offset| {
                        for (idx, app) in state.screen_time_apps.iter().enumerate() {
                            let Some(row) = visible_row(apps_rest, row_h, gap, idx, offset) else {
                                continue;
                            };
                            row_background(canvas, row);
                            let inner = inset(row, pad * 0.75, painter.px(Style::SPACE_XS));
                            let label_h = (inner.height - track_h - 2.0).max(12.0);
                            let dur_w = painter
                                .label(
                                    canvas,
                                    app.duration_text,
                                    Style::FONT_SIZE_CAPTION,
                                    500,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .measure(canvas, None)
                                .width
                                + gap;
                            line_label(
                                canvas,
                                painter,
                                app.name,
                                rect(inner.x, inner.y, (inner.width - dur_w).max(0.0), label_h),
                                ColorRole::OnSurface,
                            );
                            let mut dur = painter.label(
                                canvas,
                                app.duration_text,
                                Style::FONT_SIZE_CAPTION,
                                500,
                                ColorRole::OnSurfaceVariant,
                            );
                            dur.align = TextAlign::End;
                            dur.draw(canvas, rect(right(inner) - dur_w, inner.y, dur_w, label_h));
                            ProgressBar {
                                progress: Progress::Determinate(app.fraction.clamp(0.0, 1.0)),
                                ..ProgressBar::default()
                            }
                            .draw(
                                canvas,
                                rect(inner.x, bottom(inner) - track_h, inner.width, track_h),
                            );
                        }
                    },
                );
            }
        }
        _ => {}
    }
}
