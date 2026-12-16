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
use kaze_ui::kit_layout::{OverlayScrollbar, ScrollState, Style};
use kaze_ui::{ColorRole, HitRegion, Palette, Point, Rect};

use crate::control_center::{ControlCenter, ControlCenterTab};

use super::{
    bottom, centered, centered_label, clip_hits_to_rect, foreground, inset, pill_radius, rect,
    render_panel, right, Painter, PanelInteraction, PanelRenderStyle, StyledButton, SurfaceLevel,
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
    pub calendar_show_events_card: bool,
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
            calendar_show_events_card: true,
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
    pub calendar_hidden_past_count: usize,
    pub calendar_show_hidden_past: bool,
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
    let (scene, hits, _) = render_control_center_measured(config, state, palette);
    (scene, hits)
}

pub fn render_control_center_measured(
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    palette: &Palette,
) -> (Scene, Vec<HitRegion>, Option<Rect>) {
    let (scene, hits, metrics) = render_control_center_with_metrics(config, state, palette);
    (scene, hits, metrics.sidebar)
}

#[derive(Clone, Copy, Debug)]
pub struct ControlCenterScrollMetrics {
    pub viewport: Rect,
    pub extent: f32,
    pub offset: f32,
    pub scale: f32,
}

impl ControlCenterScrollMetrics {
    pub fn max_offset(self) -> f32 {
        (self.extent - self.viewport.height).max(0.0)
    }
}

#[derive(Default)]
pub struct ControlCenterMetrics {
    pub sidebar: Option<Rect>,
    pub notification_scroll_max: Option<f32>,
    pub network_scroll: Option<ControlCenterScrollMetrics>,
    pub weather_scroll: Option<ControlCenterScrollMetrics>,
}

pub fn render_control_center_with_metrics(
    config: &ControlCenterRenderConfig,
    state: &ControlCenterRenderState<'_>,
    palette: &Palette,
) -> (Scene, Vec<HitRegion>, ControlCenterMetrics) {
    let painter = Painter {
        style: &config.style,
        interaction: state.interaction,
    };
    let popup = config
        .style
        .popup(config.width, config.height, config.shadow_enabled);
    let mut rail = None;
    let mut notification_scroll_max = None;
    let mut network_scroll = None;
    let mut weather_scroll = None;
    let (scene, hits) = render_panel(
        popup,
        &config.style,
        config.border_width,
        palette,
        |canvas, panel| {
            let pad = painter.px(if painter.tonal_expressive() {
                Style::SPACE_LG
            } else {
                Style::PANEL_PADDING
            });
            let inner = inset(panel, pad, pad);
            rail = sidebar(canvas, painter, config, state, inner, pad);
            let reserved = rail.map_or(0.0, |bounds| bounds.width + pad);
            let content = rect(
                inner.x + if canvas.rtl { 0.0 } else { reserved },
                inner.y,
                (inner.width - reserved).max(0.0),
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
                (content.height - header_height - gap).max(0.0),
            );
            let body_contents = rect(
                body.x,
                body.y + state.tab_offset_y,
                body.width,
                (body.height - VIEWPORT_INSET).floor().max(0.0),
            );
            let body_hit_start = canvas.hits.len();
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
                    ControlCenterTab::Network => {
                        network_scroll = Some(network(canvas, painter, state, body_contents));
                    }
                    ControlCenterTab::Bluetooth => bluetooth(canvas, painter, state, body_contents),
                    ControlCenterTab::Power => power(canvas, painter, state, body_contents),
                    ControlCenterTab::Notifications => {
                        notification_scroll_max =
                            Some(notifications(canvas, painter, state, body_contents));
                    }
                    tab => {
                        weather_scroll =
                            extra_tab(canvas, painter, config, state, tab, body_contents);
                    }
                }
                if fade > 0.001 {
                    canvas.ops.push(kaze_render::PaintOp::PopOpacity);
                }
            });
            clip_hits_to_rect(canvas.hits, body_hit_start, body);
        },
    );
    (
        scene,
        hits,
        ControlCenterMetrics {
            sidebar: rail,
            notification_scroll_max,
            network_scroll,
            weather_scroll,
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
    panel_gap: f32,
) -> Option<Rect> {
    let mode = if state.model.active_tab == ControlCenterTab::Home {
        config.sidebar
    } else {
        config.sidebar_section_mode.unwrap_or(config.sidebar)
    };
    if mode == SidebarMode::None {
        return None;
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
    let hpad = painter.px(Style::SPACE_SM);
    let extent = ((side + gap) * tabs.len() as f32 - gap).max(0.0);
    let overflow = extent > avail;
    let gutter = if overflow {
        OverlayScrollbar::gutter(painter.style.scale())
    } else {
        0.0
    };
    let min_card_width = painter.px(3.0 * Style::CONTROL_HEIGHT_SM + Style::SPACE_SM);
    let min_body_width = 2.0 * min_card_width + pad;
    let button_budget = inner.width - panel_gap - min_body_width - 2.0 * pad - gutter;
    let full = mode == SidebarMode::Full && button_budget >= glyph_size + 3.0 * hpad + side;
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
        (longest + 3.0 * hpad + glyph_size)
            .max(side)
            .min(button_budget)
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
    let expressive = painter.tonal_expressive();
    if expressive && !full {
        painter.card_surface(
            canvas,
            rail,
            ColorRole::SurfaceContainer,
            (rail_width * 0.5).min(painter.px(28.0)),
        );
    } else {
        painter.card(canvas, rail);
    }
    let view = inset(rail, pad, pad);
    let sidebar_hit_start = canvas.hits.len();
    painter.scroll(
        canvas,
        "sidebar-scrollbar",
        view,
        extent,
        state.sidebar_scroll_offset,
        |canvas, offset| {
            let radius = if expressive {
                side * 0.5
            } else {
                canvas.theme.radius(Style::RADIUS_LG)
            };
            let active_visible = tabs.contains(&state.model.active_tab);
            let indicator = state
                .sidebar_indicator
                .filter(|_| active_visible && !tabs.is_empty())
                .map(|index| {
                    rect(
                        view.x + if canvas.rtl { gutter } else { 0.0 },
                        view.y + (side + gap) * index - offset,
                        view.width - gutter,
                        side,
                    )
                });
            let mut indicator_layer = canvas.ops.len();
            let mut covered = [None, None];
            if let Some(bounds) = indicator {
                canvas.rect(bounds, radius, canvas.color(ColorRole::Primary));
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
                let (fill, role) = if expressive {
                    if is_active {
                        (Some(canvas.color(ColorRole::Primary)), ColorRole::OnPrimary)
                    } else if input.pressed {
                        (
                            Some(canvas.color(ColorRole::SecondaryContainer)),
                            ColorRole::OnSecondaryContainer,
                        )
                    } else if input.hovered {
                        (
                            Some(painter.tonal_fill(
                                canvas,
                                ColorRole::SurfaceContainer,
                                ColorRole::SurfaceContainerHigh,
                                ColorRole::SurfaceContainerHighest,
                            )),
                            ColorRole::OnSurface,
                        )
                    } else {
                        (None, ColorRole::OnSurfaceVariant)
                    }
                } else {
                    foreground(canvas, is_active, input.hovered || input.pressed)
                };
                let fill = fill.filter(|_| !(is_active && indicator.is_some()));
                if let Some(fill) = fill {
                    canvas.rect(button, radius, fill);
                }
                if input.focused && *tab != state.model.active_tab {
                    canvas.border(
                        button,
                        radius,
                        canvas.color(if expressive {
                            ColorRole::Primary
                        } else {
                            ColorRole::Secondary
                        }),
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
                let draw = move |canvas: &mut ControlCanvas<'_>, role| {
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
                            .label(
                                canvas,
                                tab.title(),
                                Style::FONT_SIZE_BODY,
                                if expressive && !is_active { 600 } else { 700 },
                                role,
                            )
                            .draw(canvas, label);
                    }
                };
                if let Some(bounds) = indicator
                    .filter(|_| fill.is_none() && canvas.color(ColorRole::Primary).a == 1.0)
                {
                    if bounds == button {
                        draw(canvas, ColorRole::OnPrimary);
                    } else {
                        let base = if expressive {
                            ColorRole::OnSurfaceVariant
                        } else {
                            ColorRole::OnSurface
                        };
                        let ink_start = canvas.ops.len();
                        draw(canvas, base);
                        if bounds.y < bottom(button)
                            && button.y < bottom(bounds)
                            && canvas.color(base) != canvas.color(ColorRole::OnPrimary)
                        {
                            let ink_len = canvas.ops.len() - ink_start;
                            canvas.ops[indicator_layer..].rotate_right(ink_len);
                            indicator_layer += ink_len;
                            covered[usize::from(covered[0].is_some())] = Some(draw);
                        }
                    }
                } else {
                    draw(canvas, role);
                }
            }
            if let (Some(bounds), [Some(first), second]) = (indicator, covered) {
                canvas.clipped(bounds, radius, |canvas| {
                    first(canvas, ColorRole::OnPrimary);
                    if let Some(next) = second {
                        next(canvas, ColorRole::OnPrimary);
                    }
                });
            }
        },
    );
    clip_hits_to_rect(canvas.hits, sidebar_hit_start, view);
    Some(rail)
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
    let side = area.height.min(area.width);
    let mut icon = |show: bool, id, glyph, variant| {
        if !show || side <= 0.0 {
            return;
        }
        let x = if canvas.rtl { edge } else { edge - side };
        if x < area.x - 0.1 || x + side > right(area) + 0.1 {
            return;
        }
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
        rect(edge, area.y, (right(area) - edge).max(0.0), area.height)
    } else {
        rect(area.x, area.y, (edge - area.x).max(0.0), area.height)
    };
    let expressive = painter.tonal_expressive();
    let notif_total = if expressive && tab == ControlCenterTab::Notifications {
        state
            .notifications
            .len()
            .max(state.model.notification_count as usize)
    } else {
        0
    };
    if notif_total > 0 && title.width > painter.px(48.0) {
        let count_txt = notif_total.to_string();
        let pill_h = painter.px(22.0).min(title.height);
        let pill_w = (painter
            .label(
                canvas,
                &count_txt,
                Style::FONT_SIZE_MINI,
                700,
                ColorRole::OnSecondaryContainer,
            )
            .measure(canvas, None)
            .width
            + painter.px(12.0))
        .max(pill_h);
        let label = painter.label(
            canvas,
            tab.title(),
            Style::FONT_SIZE_TITLE,
            700,
            ColorRole::OnSurface,
        );
        let text_w = label
            .measure(canvas, None)
            .width
            .min((title.width - pill_w - gap).max(0.0));
        if canvas.rtl {
            let tx = right(title) - text_w;
            label.draw(canvas, rect(tx, title.y, text_w, title.height));
            let bx = tx - gap - pill_w;
            if bx >= title.x {
                let badge = rect(bx, title.y + (title.height - pill_h) * 0.5, pill_w, pill_h);
                canvas.rect(
                    badge,
                    pill_h * 0.5,
                    canvas.color(ColorRole::SecondaryContainer),
                );
                centered_label(painter.label(
                    canvas,
                    &count_txt,
                    Style::FONT_SIZE_MINI,
                    700,
                    ColorRole::OnSecondaryContainer,
                ))
                .draw(canvas, badge);
            }
        } else {
            label.draw(canvas, rect(title.x, title.y, text_w, title.height));
            let bx = title.x + text_w + gap;
            if bx + pill_w <= right(title) {
                let badge = rect(bx, title.y + (title.height - pill_h) * 0.5, pill_w, pill_h);
                canvas.rect(
                    badge,
                    pill_h * 0.5,
                    canvas.color(ColorRole::SecondaryContainer),
                );
                centered_label(painter.label(
                    canvas,
                    &count_txt,
                    Style::FONT_SIZE_MINI,
                    700,
                    ColorRole::OnSecondaryContainer,
                ))
                .draw(canvas, badge);
            }
        }
    } else {
        painter
            .label(
                canvas,
                tab.title(),
                Style::FONT_SIZE_TITLE,
                700,
                if expressive {
                    ColorRole::OnSurface
                } else {
                    ColorRole::Primary
                },
            )
            .draw(canvas, title);
    }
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
    let pad = painter.px(Style::SPACE_XS);
    let glyph_size = painter.px(Style::FONT_SIZE_TITLE * 1.35);
    let caption = painter.px(Style::FONT_SIZE_MINI + Style::SPACE_XS);
    let label_stack = glyph_size + pad + caption;
    let min_height = if config.show_shortcut_labels {
        label_stack + 2.0 * pad
    } else {
        glyph_size + 2.0 * pad
    };
    let cell_target = (cell_width * SHORTCUT_ASPECT).max(min_height.ceil());
    let bento_height = (3.0 * cell_target + 2.0 * gap)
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
    let expressive = painter.tonal_expressive();
    let rows = shortcuts.len().clamp(1, 6).div_ceil(2).max(3);
    let cell_height = (bento_height - (rows - 1) as f32 * gap) / rows as f32;
    let labels = config.show_shortcut_labels && cell_height.floor() >= label_stack;
    let total_h = if labels { label_stack } else { glyph_size };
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
        let (fill, role, label_role, radius) = if expressive {
            let min_side = area.height.min(area.width);
            let idle_r = painter.card_radius(canvas).min(min_side * 0.32);
            let active_r = (min_side * 0.48).min(painter.px(24.0)).max(idle_r);
            if shortcut.active {
                let base = canvas.color(ColorRole::Primary);
                let fg = canvas.color(ColorRole::OnPrimary);
                let fill = if input.pressed {
                    base.lerp_srgb(fg, 0.16)
                } else if input.hovered {
                    base.lerp_srgb(fg, 0.08)
                } else {
                    base
                };
                (
                    Some(fill),
                    ColorRole::OnPrimary,
                    ColorRole::OnPrimary,
                    active_r,
                )
            } else if input.pressed {
                (
                    Some(canvas.color(ColorRole::SecondaryContainer)),
                    ColorRole::OnSecondaryContainer,
                    ColorRole::OnSecondaryContainer,
                    idle_r,
                )
            } else if input.hovered {
                (
                    Some(
                        painter
                            .tonal_fill(
                                canvas,
                                ColorRole::SurfaceContainer,
                                ColorRole::SurfaceContainerHigh,
                                ColorRole::SurfaceContainerHighest,
                            )
                            .multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0)),
                    ),
                    ColorRole::OnSurface,
                    ColorRole::OnSurface,
                    idle_r,
                )
            } else {
                (
                    None,
                    ColorRole::OnSurface,
                    ColorRole::OnSurfaceVariant,
                    idle_r,
                )
            }
        } else {
            let (fill, role) = foreground(canvas, shortcut.active, input.hovered || input.pressed);
            (fill, role, role, canvas.theme.radius(Style::RADIUS_XL))
        };
        if let Some(fill) = fill {
            canvas.rect(area, radius, fill);
        } else {
            painter.card_surface(canvas, area, ColorRole::SurfaceContainer, radius);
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
                canvas.color(if expressive {
                    ColorRole::Primary
                } else {
                    ColorRole::Secondary
                }),
                Style::FOCUS_RING_WIDTH,
            );
        }
        canvas.hit(id, area, input);
        let content = centered(area, area.width - 2.0 * pad, total_h);
        canvas.clipped(area, 0.0, |canvas| {
            canvas.glyph(
                rect(content.x, content.y, content.width, glyph_size),
                nonempty(&shortcut.glyph, "bolt"),
                glyph_size,
                canvas.color(role),
            );
            if labels {
                let text = nonempty(&shortcut.subtitle, &shortcut.label);
                centered_label(painter.label(
                    canvas,
                    text,
                    Style::FONT_SIZE_MINI,
                    if expressive && shortcut.active {
                        700
                    } else {
                        400
                    },
                    label_role,
                ))
                .draw(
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
    let expressive = painter.tonal_expressive();
    let state = painter.interaction.state(id);
    let border = if state.focused {
        Some((
            if expressive {
                ColorRole::Primary
            } else {
                ColorRole::Secondary
            },
            Style::FOCUS_RING_WIDTH,
        ))
    } else if state.hovered && !expressive {
        Some((ColorRole::Hover, Style::BORDER_WIDTH))
    } else {
        canvas
            .theme
            .card_borders
            .then_some((ColorRole::OutlineVariant, Style::BORDER_WIDTH))
    };
    let fill = if wallpaper {
        ColorF::transparent()
    } else if expressive && (state.hovered || state.pressed) {
        painter
            .tonal_fill(
                canvas,
                ColorRole::SurfaceContainer,
                ColorRole::SurfaceContainerHigh,
                ColorRole::SurfaceContainerHighest,
            )
            .multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0))
    } else {
        canvas
            .color(ColorRole::SurfaceContainer)
            .multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0))
    };
    canvas.sdf_rect(
        area,
        RectStyle {
            fill: FillStyle::Solid(fill),
            radii: Radii::uniform(painter.card_radius(canvas)),
            border_color: border.map_or_else(ColorF::transparent, |(role, _)| canvas.color(role)),
            border_width: border.map_or(0.0, |(_, width)| width),
            ..RectStyle::default()
        },
    );
    canvas.hit(id, area, state);
}

fn focus_timer_pill_layout(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    labels: &[&str],
    default_width: f32,
) -> (f32, Option<f32>) {
    let expressive = painter.tonal_expressive();
    let required = labels
        .iter()
        .map(|text| {
            kaze_ui::kit_controls::Label {
                family: if expressive {
                    &painter.style.font_family
                } else {
                    ""
                },
                size: painter.px(Style::FONT_SIZE_MINI),
                weight: if expressive { 600 } else { 700 },
                ..kaze_ui::kit_controls::Label::new(text)
            }
            .measure(canvas, None)
            .width
        })
        .fold(0.0, f32::max);
    let pad = if expressive {
        painter.px(Style::SPACE_MD)
    } else {
        canvas.theme.px(Style::SPACE_MD)
    };
    let width = painter.px(default_width);
    if required + 2.0 * pad <= width {
        (width, None)
    } else {
        let snug_pad = painter.px(Style::SPACE_XS);
        (width.max(required + 2.0 * snug_pad), Some(snug_pad))
    }
}

fn focus_timer_countdown_reserve(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    total_secs: u64,
    accent: ColorRole,
) -> f32 {
    let digit = |canvas: &mut ControlCanvas<'_>, s| {
        painter
            .label(canvas, s, Style::FONT_SIZE_BODY, 700, accent)
            .measure(canvas, None)
            .width
    };
    let max_digit = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
        .iter()
        .map(|s| digit(canvas, s))
        .fold(0.0, f32::max);
    let minutes = total_secs / 60;
    let minute_chars = if minutes == 0 {
        2
    } else {
        2.max(minutes.ilog10() + 1)
    };
    max_digit * (minute_chars + 2) as f32 + digit(canvas, ":")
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
    let btn_h = inner
        .height
        .min(painter.px(Style::CONTROL_HEIGHT_SM))
        .max(painter.px(20.0))
        .min(inner.height);
    let btn_y = inner.y + (inner.height - btn_h) * 0.5;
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
                .multiply_alpha(if painter.tonal_expressive() {
                    0.18
                } else {
                    0.14
                });
            let rad = painter.card_radius(canvas);
            let fill_w = area.width * elapsed_frac;
            let fill_x = if canvas.rtl {
                right(area) - fill_w
            } else {
                area.x
            };
            canvas.clipped(area, rad, |canvas| {
                canvas.rect(rect(fill_x, area.y, fill_w, area.height), 0.0, fill_color);
            });
        }
        let icon_w = btn_h.min(inner.width);
        let mut edge = if canvas.rtl { inner.x } else { right(inner) };
        if icon_w > 0.0 {
            let stop_x = if canvas.rtl { edge } else { edge - icon_w };
            painter.card_icon(
                canvas,
                "timer-stop",
                "player-stop",
                rect(stop_x, btn_y, icon_w, btn_h),
                ButtonVariant::Danger,
            );
            edge += if canvas.rtl {
                icon_w + gap
            } else {
                -(icon_w + gap)
            };
        }
        let toggle_fits = if canvas.rtl {
            edge + icon_w <= right(inner) + 0.1
        } else {
            edge - icon_w >= inner.x - 0.1
        };
        if icon_w > 0.0 && toggle_fits {
            let toggle_x = if canvas.rtl { edge } else { edge - icon_w };
            painter.card_icon(
                canvas,
                "timer-toggle",
                if state.timer_paused {
                    "play"
                } else {
                    "player-pause"
                },
                rect(toggle_x, btn_y, icon_w, btn_h),
                if state.timer_paused {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Tonal
                },
            );
            edge += if canvas.rtl {
                icon_w + gap
            } else {
                -(icon_w + gap)
            };
        }
        let accent = if state.timer_paused {
            ColorRole::Tertiary
        } else {
            ColorRole::Primary
        };
        let mins = state.timer_remaining_secs / 60;
        let secs = state.timer_remaining_secs % 60;
        let readout = format!("{mins:02}:{secs:02}");
        let readout_label = painter.label(canvas, &readout, Style::FONT_SIZE_BODY, 700, accent);
        let readout_width = readout_label.measure(canvas, None).width;
        let readout_reserve =
            focus_timer_countdown_reserve(canvas, painter, state.timer_total_secs, accent)
                .max(readout_width);
        let add_reserve = painter.px(96.0).max(readout_reserve);
        let (add_w, add_pad) = focus_timer_pill_layout(canvas, painter, &["+5m"], 44.0);
        let add_fits = if canvas.rtl {
            edge + add_w + add_reserve + gap <= right(inner)
        } else {
            edge - add_w >= inner.x + add_reserve + gap
        };
        if add_fits {
            let add_x = if canvas.rtl { edge } else { edge - add_w };
            let mut button = StyledButton::new("timer-add:5", "+5m", ButtonVariant::Tonal);
            button.state = painter.interaction.state("timer-add:5");
            button.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
            button.padding_x = add_pad;
            button.surface = SurfaceLevel::Card;
            painter.draw_button(canvas, button, rect(add_x, btn_y, add_w, btn_h));
            edge += if canvas.rtl {
                add_w + gap
            } else {
                -(add_w + gap)
            };
        }
        let track_x = if canvas.rtl { edge } else { inner.x };
        let track_right = if canvas.rtl { right(inner) } else { edge };
        let mut track = rect(
            track_x,
            inner.y,
            (track_right - track_x).max(0.0),
            inner.height,
        );
        let glyph_s = painter.px(Style::BASE_GLYPH_SIZE);
        let glyph_gap = painter.px(Style::SPACE_SM);
        if track.width >= glyph_s + glyph_gap + readout_reserve {
            let gx = if canvas.rtl {
                right(track) - glyph_s
            } else {
                track.x
            };
            canvas.glyph(
                rect(gx, inner.y, glyph_s, inner.height),
                "clock",
                glyph_s,
                canvas.color(accent),
            );
            track.width -= glyph_s + glyph_gap;
            if !canvas.rtl {
                track.x += glyph_s + glyph_gap;
            }
        }
        if track.width > 4.0 {
            let label_text = if state.timer_paused {
                "Paused"
            } else {
                nonempty(state.timer_label, "Focus")
            };
            let combined = format!("{readout}  {label_text}");
            let combined_label =
                painter.label(canvas, &combined, Style::FONT_SIZE_BODY, 700, accent);
            if combined_label.measure(canvas, None).width <= track.width {
                combined_label.draw(canvas, track);
            } else {
                readout_label.draw(canvas, track);
            }
        }
    } else {
        let icon_w = btn_h.min(inner.width);
        let mut cursor_x = if canvas.rtl { inner.x } else { right(inner) };
        if icon_w > 0.0 {
            let dnd_x = if canvas.rtl {
                cursor_x
            } else {
                cursor_x - icon_w
            };
            painter.card_icon(
                canvas,
                "timer-dnd-toggle",
                if state.timer_dnd { "bell-off" } else { "bell" },
                rect(dnd_x, btn_y, icon_w, btn_h),
                if state.timer_dnd {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Tonal
                },
            );
            cursor_x += if canvas.rtl { icon_w } else { -icon_w };
        }
        let (pill_w, pill_pad) =
            focus_timer_pill_layout(canvas, painter, &["45m", "25m", "15m", "5m"], 48.0);
        let available = (inner.width - icon_w).max(0.0);
        let preferred_heading = painter.px(76.0);
        let default_stride = painter.px(48.0) + gap;
        let previous_count = (1..=4)
            .take_while(|&n| n as f32 * default_stride + preferred_heading <= available)
            .count();
        let min_left_w =
            (available - previous_count as f32 * (pill_w + gap)).clamp(0.0, preferred_heading);
        for (id, label) in [
            ("timer-preset:45", "45m"),
            ("timer-preset:25", "25m"),
            ("timer-preset:15", "15m"),
            ("timer-preset:5", "5m"),
        ] {
            if canvas.rtl {
                let next_x = cursor_x + gap;
                if next_x + pill_w + min_left_w <= right(inner) {
                    let mut button = StyledButton::new(id, label, ButtonVariant::Tonal);
                    button.state = painter.interaction.state(id);
                    button.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                    button.padding_x = pill_pad;
                    button.surface = SurfaceLevel::Card;
                    painter.draw_button(canvas, button, rect(next_x, btn_y, pill_w, btn_h));
                    cursor_x = next_x + pill_w;
                } else {
                    break;
                }
            } else {
                let next_x = cursor_x - gap - pill_w;
                if next_x >= inner.x + min_left_w {
                    let mut button = StyledButton::new(id, label, ButtonVariant::Tonal);
                    button.state = painter.interaction.state(id);
                    button.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                    button.padding_x = pill_pad;
                    button.surface = SurfaceLevel::Card;
                    painter.draw_button(canvas, button, rect(next_x, btn_y, pill_w, btn_h));
                    cursor_x = next_x;
                } else {
                    break;
                }
            }
        }
        let glyph_s = painter.px(Style::BASE_GLYPH_SIZE);
        if canvas.rtl {
            let gx = right(inner) - glyph_s;
            if gx >= cursor_x + gap {
                canvas.glyph(
                    rect(gx, inner.y, glyph_s, inner.height),
                    "clock",
                    glyph_s,
                    canvas.color(ColorRole::OnSurfaceVariant),
                );
                let tx = cursor_x + gap;
                let avail_w = (gx - painter.px(Style::SPACE_SM) - tx).max(0.0);
                if avail_w > 4.0 {
                    painter
                        .label(
                            canvas,
                            "Focus",
                            Style::FONT_SIZE_CAPTION,
                            600,
                            ColorRole::OnSurfaceVariant,
                        )
                        .draw(canvas, rect(tx, inner.y, avail_w, inner.height));
                }
            }
        } else if inner.x + glyph_s <= cursor_x - gap {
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
}

fn profile(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    config: &ControlCenterRenderConfig,
    area: Rect,
) {
    let expressive = painter.tonal_expressive();
    let line = if canvas.theme.card_borders {
        Style::BORDER_WIDTH
    } else {
        0.0
    };
    let wallpaper_area = inset(area, line, line);
    let wallpaper = image_texture(canvas, config.wallpaper_path.as_deref(), wallpaper_area);
    let has_wallpaper = wallpaper.is_some();
    home_card(canvas, painter, area, "wallpaper", has_wallpaper);
    let surface = canvas.color(if expressive {
        ColorRole::SurfaceContainer
    } else {
        ColorRole::Surface
    });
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
        angle_rad: if canvas.rtl {
            std::f32::consts::PI
        } else {
            0.0
        },
    };
    if let Some(texture) = wallpaper {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = (painter.card_radius(canvas) - line).max(0.0);
        image.style.scrim = Some(scrim);
        image.draw(canvas, wallpaper_area);
    }
    let pad = painter.px(Style::SPACE_MD);
    let inner = inset(area, pad, pad);
    let avatar_size = painter
        .px(Style::CONTROL_HEIGHT_LG * 2.6)
        .min(inner.height)
        .min(inner.width * 0.5)
        .round()
        .max(0.0);
    let avatar_slot_x = if canvas.rtl {
        right(inner) - avatar_size
    } else {
        inner.x
    };
    let avatar = centered(
        rect(avatar_slot_x, inner.y, avatar_size, inner.height),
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
    } else if avatar_size > 0.0 {
        canvas.rect(
            avatar,
            avatar_size * 0.5,
            if expressive {
                canvas.color(ColorRole::SecondaryContainer)
            } else {
                canvas
                    .color(ColorRole::SurfaceContainerHigh)
                    .multiply_alpha(0.75)
            },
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
            canvas.color(if expressive {
                ColorRole::OnSecondaryContainer
            } else {
                ColorRole::OnSurfaceVariant
            }),
        );
    }
    if avatar.width > 0.0 && avatar.height > 0.0 {
        canvas.hit("avatar", avatar, avatar_state);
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
    let (x, width) = if canvas.rtl {
        (inner.x, (avatar.x - pad - inner.x).max(0.0))
    } else {
        let tx = right(avatar) + pad;
        (tx, (right(inner) - tx).max(0.0))
    };
    let mut y = stack.y.max(inner.y);
    let meta_role = if expressive && !has_wallpaper {
        ColorRole::OnSurfaceVariant
    } else {
        ColorRole::OnSurface
    };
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
                    if expressive { 400 } else { 500 },
                    meta_role,
                    caption_h,
                    0.45,
                )
            }),
    );
    canvas.clipped(area, 0.0, |canvas| {
        for (text, size, weight, role, height, alpha) in entries {
            let label = painter.label(canvas, text, size, weight, role);
            if !expressive || has_wallpaper {
                let mut shadow = label.clone();
                shadow.color = Some(canvas.color(ColorRole::Shadow).multiply_alpha(alpha));
                shadow.draw(canvas, rect(x, y + painter.px(1.0), width, height));
            }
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
    let expressive = painter.tonal_expressive();
    home_card(canvas, painter, area, "tab:media", false);
    let pad = painter.px(Style::SPACE_MD);
    let inner = inset(area, pad, pad);
    let side = inner.height.min(inner.width * 0.5).max(0.0);
    let art_x = if canvas.rtl {
        right(inner) - side
    } else {
        inner.x
    };
    let art = rect(art_x, inner.y, side, side);
    let art_r = if expressive {
        painter.row_radius(canvas).min(side * 0.5)
    } else {
        canvas.theme.radius(Style::RADIUS_LG)
    };
    if let Some(texture) = image_texture(canvas, state.media_art, art) {
        let mut image = Image::new(&texture, ImageFitMode::Cover);
        image.style.radius = art_r;
        image.draw(canvas, art);
    } else if expressive {
        let fallback_bg = painter.tonal_fill(
            canvas,
            ColorRole::SurfaceContainer,
            ColorRole::SurfaceContainerHigh,
            ColorRole::SurfaceContainerHighest,
        );
        canvas.rect(art, art_r, fallback_bg);
        canvas.glyph(
            art,
            "disc",
            side * 0.52,
            canvas.color(if state.model.media_playing {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            }),
        );
    } else {
        canvas.glyph(
            art,
            "disc",
            side * 0.55,
            canvas.color(ColorRole::OnSurfaceVariant),
        );
    }
    let gap = painter.px(Style::SPACE_SM);
    let (tx, tw) = if canvas.rtl {
        (inner.x, (art.x - gap - inner.x).max(0.0))
    } else {
        let x = right(art) + gap;
        (x, (right(inner) - x).max(0.0))
    };
    let text = centered(
        rect(tx, inner.y, tw, inner.height),
        tw,
        painter.px(Style::CONTROL_HEIGHT_LG).min(inner.height),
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
    let title_role =
        if expressive && state.model.media_playing && !state.model.media_title.is_empty() {
            ColorRole::Primary
        } else {
            ColorRole::OnSurface
        };
    let mut name = painter.label(
        canvas,
        title,
        Style::FONT_SIZE_BODY * 0.95,
        if expressive { 600 } else { 400 },
        title_role,
    );
    name.ellipsis = true;
    name.draw(canvas, rect(text.x, text.y, text.width, text.height * 0.5));
    painter
        .label(
            canvas,
            status,
            Style::FONT_SIZE_CAPTION,
            400,
            if expressive && state.model.media_playing && state.model.media_artist.is_empty() {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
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
    let time_x = if canvas.rtl {
        right(inner) - width
    } else {
        inner.x
    };
    time.draw(canvas, rect(time_x, inner.y, width, inner.height));
    let legacy_date = config
        .date_text
        .is_empty()
        .then(|| legacy_clock_date(&state.model.date_text, current_local_year))
        .flatten();
    let date = legacy_date
        .as_deref()
        .unwrap_or_else(|| nonempty(&config.date_text, &state.model.date_text));
    let space_sep = if width > 0.0 {
        painter.px(Style::SPACE_LG)
    } else {
        0.0
    };
    let (x, right_w) = if canvas.rtl {
        (inner.x, (time_x - space_sep - inner.x).max(0.0))
    } else {
        let sx = inner.x + width + space_sep;
        (sx, (right(inner) - sx).max(0.0))
    };
    if right_w < painter.px(24.0) {
        return;
    }
    let has_weather = !state.model.weather_temp.is_empty()
        && !state.unavailable_tabs.contains(&ControlCenterTab::Weather)
        && !config.hidden_tabs.contains(&ControlCenterTab::Weather);
    let expressive = painter.tonal_expressive();
    if has_weather {
        let row_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
        let gap = painter.px(Style::SPACE_XS);
        let stack = centered(
            rect(x, inner.y, right_w, inner.height),
            right_w,
            (2.0 * row_h + gap).min(inner.height),
        );
        let mut date_lbl = painter.label(
            canvas,
            date,
            Style::FONT_SIZE_BODY * 0.9,
            if expressive { 600 } else { 400 },
            ColorRole::OnSurface,
        );
        date_lbl.ellipsis = true;
        date_lbl.draw(canvas, rect(stack.x, stack.y, stack.width, row_h));
        let wx_y = stack.y + row_h + gap;
        let wx_icon = row_h;
        let wx_icon_x = if canvas.rtl {
            right(stack) - wx_icon
        } else {
            stack.x
        };
        canvas.glyph(
            rect(wx_icon_x, wx_y, wx_icon, row_h),
            nonempty(state.weather_glyph, "weather-cloud-sun"),
            wx_icon * 0.9,
            canvas.color(if expressive {
                ColorRole::Tertiary
            } else {
                ColorRole::Primary
            }),
        );
        let (wx_tx, wx_tw) = if canvas.rtl {
            (stack.x, (wx_icon_x - gap - stack.x).max(0.0))
        } else {
            (
                stack.x + wx_icon + gap,
                (stack.width - wx_icon - gap).max(0.0),
            )
        };
        if expressive && !state.model.weather_desc.is_empty() {
            let temp_lbl = painter.label(
                canvas,
                &state.model.weather_temp,
                Style::FONT_SIZE_CAPTION,
                700,
                ColorRole::Primary,
            );
            let temp_w = temp_lbl.measure(canvas, None).width.min(wx_tw);
            if canvas.rtl {
                let tx = wx_tx + wx_tw - temp_w;
                temp_lbl.draw(canvas, rect(tx, wx_y, temp_w, row_h));
                let desc_w = (tx - gap - wx_tx).max(0.0);
                if desc_w > 4.0 {
                    let mut desc = painter.label(
                        canvas,
                        &state.model.weather_desc,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    );
                    desc.ellipsis = true;
                    desc.draw(canvas, rect(wx_tx, wx_y, desc_w, row_h));
                }
            } else {
                temp_lbl.draw(canvas, rect(wx_tx, wx_y, temp_w, row_h));
                let dx = wx_tx + temp_w + gap;
                let desc_w = (wx_tx + wx_tw - dx).max(0.0);
                if desc_w > 4.0 {
                    let mut desc = painter.label(
                        canvas,
                        &state.model.weather_desc,
                        Style::FONT_SIZE_CAPTION,
                        400,
                        ColorRole::OnSurfaceVariant,
                    );
                    desc.ellipsis = true;
                    desc.draw(canvas, rect(dx, wx_y, desc_w, row_h));
                }
            }
        } else {
            let wx_text = if state.model.weather_desc.is_empty() {
                state.model.weather_temp.clone()
            } else {
                format!("{}  {}", state.model.weather_temp, state.model.weather_desc)
            };
            let mut wx = painter.label(
                canvas,
                &wx_text,
                Style::FONT_SIZE_CAPTION,
                if expressive { 600 } else { 400 },
                if expressive {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurfaceVariant
                },
            );
            wx.ellipsis = true;
            wx.draw(canvas, rect(wx_tx, wx_y, wx_tw, row_h));
        }
    } else {
        let mut date_lbl = painter.label(
            canvas,
            date,
            Style::FONT_SIZE_BODY * 0.9,
            if expressive { 600 } else { 400 },
            ColorRole::OnSurface,
        );
        date_lbl.ellipsis = true;
        date_lbl.draw(canvas, rect(x, inner.y, right_w, inner.height));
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

fn slider_value_width(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    alternate: &str,
) -> f32 {
    ["100%", alternate]
        .into_iter()
        .map(|text| {
            painter
                .label(
                    canvas,
                    text,
                    Style::FONT_SIZE_BODY,
                    700,
                    ColorRole::OnSurface,
                )
                .measure(canvas, None)
                .width
        })
        .fold(0.0, f32::max)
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
    let button_size = painter.px(Style::CONTROL_HEIGHT_SM);
    let value_w = button_size.max(slider_value_width(canvas, painter, "150%"));
    let value_slot = (button_size + gap + row_gap).max(value_w + row_gap);
    let value_inset = ((value_slot - value_w) * 0.5).min(row_gap);
    let min_track =
        painter.px(SliderMetrics::default().thumb_size) + 2.0 * SliderMetrics::HORIZONTAL_PADDING;
    let narrow = left_w < 2.0 * pad + button_size + value_slot + min_track;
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
        let inner = if narrow {
            inset(area, row_gap, row_gap)
        } else {
            inset(area, pad, pad)
        };
        let value_w = value_w.min(inner.width);
        let button_x = right(inner) - button_size;
        let title_w = button_x - if narrow { row_gap } else { gap } - inner.x;
        let heading_h = if narrow {
            button_size
        } else {
            painter.px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5)
        };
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
        let controls = rect(inner.x, bottom(inner) - slider_h, inner.width, slider_h);
        let subtitle_bounds = rect(
            inner.x,
            inner.y + heading_h,
            if narrow {
                (inner.width - value_w - row_gap).max(0.0)
            } else {
                title_w
            },
            if narrow {
                controls.y - inner.y - heading_h
            } else {
                painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS)
            },
        );
        draw_middle_ellipsized(canvas, subtitle, subtitle_bounds);
        let menu_id = format!("audio-device:{id}");
        audio_icon(
            canvas,
            painter,
            &menu_id,
            "dots-vertical",
            rect(
                button_x,
                inner.y + if narrow { 0.0 } else { row_gap },
                button_size,
                button_size,
            ),
            device.is_none(),
            matches!(
                (id, state.audio_device_menu),
                ("volume", Some(AudioMenuTarget::Output)) | ("mic", Some(AudioMenuTarget::Input))
            ),
            SurfaceLevel::Card,
        );
        let track = rect(
            controls.x,
            controls.y,
            controls.width - button_size - if narrow { gap } else { value_slot },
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
        let value_bounds = if narrow {
            rect(
                right(inner) - value_w,
                subtitle_bounds.y,
                value_w,
                subtitle_bounds.height,
            )
        } else {
            rect(right(track) + value_inset, controls.y, value_w, slider_h)
        };
        value_label.draw(canvas, value_bounds);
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
            SurfaceLevel::Card,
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
            painter.card_icon(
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
                            list_row_on_card(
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
                let mut button = StyledButton::new(
                    &id,
                    profile,
                    if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Tonal
                    },
                );
                button.state = painter.interaction.state(&id);
                button.surface = SurfaceLevel::Card;
                painter.draw_button(
                    canvas,
                    button,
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
        painter.nested_row(canvas, row);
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
                painter.nested_row(canvas, row);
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
                    SurfaceLevel::CardHigh,
                );
                audio_icon(
                    canvas,
                    painter,
                    &format!("app-mute:{}", stream.id),
                    if stream.muted { "volume-off" } else { "volume" },
                    rect(mute_x, inner.y + button, button, button),
                    false,
                    stream.muted,
                    SurfaceLevel::CardHigh,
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

#[allow(clippy::too_many_arguments)]
fn audio_icon(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    id: &str,
    glyph: &str,
    area: Rect,
    disabled: bool,
    active: bool,
    surface: SurfaceLevel,
) {
    let mut button = StyledButton::new(
        id,
        "",
        if active {
            ButtonVariant::TabActive
        } else {
            ButtonVariant::Tonal
        },
    );
    button.leading = Some(glyph);
    button.glyph_size = Some(painter.px(Style::BASE_GLYPH_SIZE));
    button.state = ControlState {
        disabled,
        ..painter.interaction.state(id)
    };
    button.surface = surface;
    painter.draw_button(canvas, button, area);
}

fn rows_extent(height: f32, gap: f32, count: usize) -> f32 {
    count as f32 * height + count.saturating_sub(1) as f32 * gap
}

fn visible_row(view: Rect, height: f32, gap: f32, index: usize, offset: f32) -> Option<Rect> {
    let y = view.y + index as f32 * (height + gap) - offset;
    (y < bottom(view) && y + height > view.y).then(|| rect(view.x, y, view.width, height))
}

fn row_background(canvas: &mut ControlCanvas<'_>, painter: Painter<'_>, row: Rect) {
    painter.nested_row(canvas, row);
}

fn network(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    state: &ControlCenterRenderState<'_>,
    body: Rect,
) -> ControlCenterScrollMetrics {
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
            let mut disc = StyledButton::new("wifi-disconnect", "Disconnect", ButtonVariant::Tonal);
            disc.state = painter.interaction.state("wifi-disconnect");
            disc.surface = SurfaceLevel::Card;
            painter.draw_button(
                canvas,
                disc,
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
        return ControlCenterScrollMetrics {
            viewport: rect(body.x, y, body.width, 0.0),
            extent: 0.0,
            offset: 0.0,
            scale: painter.style.scale(),
        };
    }
    let expressive = painter.tonal_expressive();
    let row = rect(body.x, y, body.width, button);
    let row_inner = if expressive {
        painter.card_surface(canvas, row, ColorRole::SurfaceContainer, pill_radius(row));
        inset(row, pad, 0.0)
    } else {
        row
    };
    let toggle_w = painter.px(Style::CONTROL_HEIGHT_LG);
    let scan_w = button;
    line_label(
        canvas,
        painter,
        "Wi-Fi",
        rect(
            row_inner.x,
            row_inner.y,
            (row_inner.width - toggle_w - scan_w - 2.0 * gap).max(0.0),
            row_inner.height,
        ),
        ColorRole::OnSurface,
    );
    let scan_size = if expressive {
        (button - painter.px(4.0)).max(painter.px(24.0))
    } else {
        button
    };
    let scan_rect = rect(
        right(row_inner) - toggle_w - gap - scan_size,
        row_inner.y + (row_inner.height - scan_size) * 0.5,
        scan_size,
        scan_size,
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
    } else if expressive {
        painter.card_icon(
            canvas,
            "wifi-scan",
            "refresh",
            scan_rect,
            ButtonVariant::Ghost,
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
        rect(
            right(row_inner) - toggle_w,
            row_inner.y,
            toggle_w,
            row_inner.height,
        ),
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
                let id_rect = rect(inner.x, cy, inner.width, input_h);
                let id_ctrl = painter.interaction.state("network-identity-input");
                if expressive {
                    painter.pill_input_frame(
                        canvas,
                        id_rect,
                        SurfaceLevel::Card,
                        identity_focused || id_ctrl.focused,
                        id_ctrl.hovered,
                    );
                }
                user_input.draw(
                    canvas,
                    "network-identity-input",
                    id_rect,
                    TextInputStyle {
                        font_family: &painter.style.font_family,
                        frame_visible: !expressive,
                        surface_opacity: painter.style.card_opacity,
                        ..TextInputStyle::default()
                    },
                    id_ctrl,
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
            let pass_state = ControlState {
                focused: pass_ctrl.focused || (!identity_focused && prompt.input.is_none()),
                ..pass_ctrl
            };
            let pass_rect = rect(inner.x, cy, (inner.width - eye_w - gap).max(1.0), input_h);
            if expressive {
                painter.pill_input_frame(
                    canvas,
                    pass_rect,
                    SurfaceLevel::Card,
                    pass_state.focused,
                    pass_state.hovered,
                );
            }
            pass_input.draw(
                canvas,
                "network-password-input",
                pass_rect,
                TextInputStyle {
                    font_family: &painter.style.font_family,
                    frame_visible: !expressive,
                    surface_opacity: painter.style.card_opacity,
                    ..TextInputStyle::default()
                },
                pass_state,
                state.now_ms,
            );
            painter.card_icon(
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
            let mut cancel =
                StyledButton::new("network-password-cancel", "Cancel", ButtonVariant::Tonal);
            cancel.state = painter.interaction.state("network-password-cancel");
            cancel.surface = SurfaceLevel::Card;
            painter.draw_button(canvas, cancel, rect(inner.x, cy, btn_w, button));
            let mut submit =
                StyledButton::new("network-password-submit", "Connect", ButtonVariant::Primary);
            submit.state = painter.interaction.state("network-password-submit");
            submit.surface = SurfaceLevel::Card;
            painter.draw_button(
                canvas,
                submit,
                rect(inner.x + btn_w + gap, cy, btn_w, button),
            );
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
    let mut scroll = ScrollState::default();
    let extent = if list.height > 0.0 {
        total_extent.max(0.0)
    } else {
        0.0
    };
    scroll.set_extents(list.height, extent);
    scroll.set_offset(state.scroll_offset);
    painter.scroll(
        canvas,
        "network-scrollbar",
        list,
        scroll.content_extent(),
        scroll.offset(),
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
                            let forget_x = if canvas.rtl {
                                row.x + pad
                            } else {
                                (right(row) - pad - button).max(row.x + pad)
                            };
                            let forget_w = button.min((right(row) - pad - forget_x).max(0.0));
                            if forget_w > 4.0 {
                                let forget_rect = rect(
                                    forget_x,
                                    row.y + (row.height - button) * 0.5,
                                    forget_w,
                                    button,
                                );
                                painter.icon_on(
                                    canvas,
                                    &forget_id,
                                    "trash",
                                    forget_rect,
                                    ButtonVariant::Ghost,
                                    if ap.connected {
                                        SurfaceLevel::Secondary
                                    } else {
                                        SurfaceLevel::Card
                                    },
                                );
                            }
                        }
                    }
                }
            }
        },
    );
    ControlCenterScrollMetrics {
        viewport: list,
        extent: scroll.content_extent(),
        offset: scroll.offset(),
        scale: painter.style.scale(),
    }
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
        let mut scan_btn = StyledButton::new("bluetooth-scan", "", ButtonVariant::Ghost);
        scan_btn.leading = Some("refresh");
        scan_btn.glyph_size = Some(painter.px(Style::BASE_GLYPH_SIZE));
        scan_btn.padding_x = Some(painter.px(Style::SPACE_XS));
        scan_btn.radii = Some(Radii::uniform(canvas.theme.radius(Style::RADIUS_SM)));
        scan_btn.state = ControlState {
            disabled: !enabled,
            ..painter.interaction.state("bluetooth-scan")
        };
        scan_btn.surface = SurfaceLevel::Card;
        painter.draw_button(canvas, scan_btn, scan);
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
                let input_rect = rect(inner.x, cy, inner.width, input_h);
                let input_state = ControlState {
                    focused: true,
                    ..painter.interaction.state("bluetooth-pair-input")
                };
                if painter.tonal_expressive() {
                    painter.pill_input_frame(
                        canvas,
                        input_rect,
                        SurfaceLevel::Card,
                        true,
                        input_state.hovered,
                    );
                }
                input.draw(
                    canvas,
                    "bluetooth-pair-input",
                    input_rect,
                    TextInputStyle {
                        font_family: &painter.style.font_family,
                        frame_visible: !painter.tonal_expressive(),
                        surface_opacity: painter.style.card_opacity,
                        ..TextInputStyle::default()
                    },
                    input_state,
                    state.now_ms,
                );
                cy += input_h + gap;
            }
            let btn_w = ((inner.width - gap) * 0.5).max(1.0);
            let mut reject =
                StyledButton::new("bluetooth-pair-reject", "Reject", ButtonVariant::Tonal);
            reject.state = painter.interaction.state("bluetooth-pair-reject");
            reject.surface = SurfaceLevel::Card;
            painter.draw_button(canvas, reject, rect(inner.x, cy, btn_w, side));
            let mut accept =
                StyledButton::new("bluetooth-pair-accept", "Pair", ButtonVariant::Primary);
            accept.state = painter.interaction.state("bluetooth-pair-accept");
            accept.surface = SurfaceLevel::Card;
            painter.draw_button(canvas, accept, rect(inner.x + btn_w + gap, cy, btn_w, side));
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
                            let surface = if device.state == BluetoothDeviceState::Connected {
                                SurfaceLevel::Secondary
                            } else {
                                SurfaceLevel::Card
                            };
                            let (forget_x, trust_x) = if canvas.rtl {
                                (row.x + pad, row.x + pad + side + gap)
                            } else {
                                (right(row) - pad - side, right(row) - pad - 2.0 * side - gap)
                            };
                            let by = row.y + (row.height - side) * 0.5;
                            if trust_x >= row.x + pad - 0.1
                                && trust_x + side <= right(row) - pad + 0.1
                            {
                                painter.icon_on(
                                    canvas,
                                    &format!("bluetooth-trust:{}", device.id),
                                    "shield-check",
                                    rect(trust_x, by, side, side),
                                    ButtonVariant::Ghost,
                                    surface,
                                );
                            }
                            if forget_x >= row.x + pad - 0.1
                                && forget_x + side <= right(row) - pad + 0.1
                            {
                                painter.icon_on(
                                    canvas,
                                    &format!("bluetooth-forget:{}", device.id),
                                    "trash",
                                    rect(forget_x, by, side, side),
                                    ButtonVariant::Ghost,
                                    surface,
                                );
                            }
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
    list_row_styled(
        canvas, painter, row, id, glyph, label, detail, active, 0.0, false,
    );
}

#[allow(clippy::too_many_arguments)]
fn list_row_on_card(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    row: Rect,
    id: &str,
    glyph: &str,
    label: &str,
    detail: &str,
    active: bool,
) {
    list_row_styled(
        canvas, painter, row, id, glyph, label, detail, active, 0.0, true,
    );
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
    list_row_styled(
        canvas,
        painter,
        row,
        id,
        glyph,
        label,
        detail,
        active,
        trailing_reserve,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
fn list_row_styled(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    row: Rect,
    id: &str,
    glyph: &str,
    label: &str,
    detail: &str,
    active: bool,
    trailing_reserve: f32,
    on_card: bool,
) {
    let expressive = painter.tonal_expressive();
    let input = painter.interaction.state(id);
    let radius = painter.row_radius(canvas);
    let (title_role, glyph_role, detail_role) = if expressive {
        let opacity = painter.style.card_opacity.clamp(0.0, 1.0);
        let fill = if active || input.pressed {
            canvas.color(ColorRole::SecondaryContainer)
        } else if input.hovered {
            if on_card {
                canvas.color(ColorRole::SurfaceContainerHighest)
            } else {
                painter.tonal_fill(
                    canvas,
                    ColorRole::SurfaceContainer,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::SurfaceContainerHighest,
                )
            }
        } else if on_card {
            painter.tonal_fill(
                canvas,
                ColorRole::SurfaceContainer,
                ColorRole::SurfaceContainerHigh,
                ColorRole::SurfaceContainerHighest,
            )
        } else {
            canvas.color(ColorRole::SurfaceContainer)
        };
        canvas.rect(row, radius, fill.multiply_alpha(opacity));
        if input.focused {
            canvas.border(
                row,
                radius,
                canvas.color(ColorRole::Primary),
                Style::FOCUS_RING_WIDTH,
            );
        }
        if active || input.pressed {
            (
                ColorRole::OnSecondaryContainer,
                ColorRole::Primary,
                ColorRole::OnSecondaryContainer,
            )
        } else {
            (
                ColorRole::OnSurface,
                ColorRole::OnSurfaceVariant,
                ColorRole::OnSurfaceVariant,
            )
        }
    } else {
        row_background(canvas, painter, row);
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
        (
            ColorRole::OnSurface,
            ColorRole::OnSurface,
            ColorRole::OnSurfaceVariant,
        )
    };
    canvas.hit(id, row, input);
    let pad = painter.px(Style::SPACE_MD);
    let size = painter.px(Style::BASE_GLYPH_SIZE);
    let icon_x = if canvas.rtl {
        right(row) - pad - size
    } else {
        row.x + pad
    };
    let icon = rect(icon_x, row.y, size, row.height);
    canvas.glyph(icon, glyph, size, canvas.color(glyph_role));
    let mut caption = painter.label(canvas, detail, Style::FONT_SIZE_CAPTION, 400, detail_role);
    if expressive && active {
        caption.color = Some(canvas.color(detail_role).multiply_alpha(0.78));
    }
    let max_detail_w = (row.width - trailing_reserve - size - 3.0 * pad).max(0.0) * 0.45;
    let width = caption.measure(canvas, None).width.min(max_detail_w);
    let (cap_x, text_x, text_w) = if canvas.rtl {
        let cx = row.x + pad + trailing_reserve;
        let tx = cx + width + if width > 0.0 { pad } else { 0.0 };
        (cx, tx, (icon.x - pad - tx).max(0.0))
    } else {
        let cx = right(row) - pad - trailing_reserve - width;
        let tx = right(icon) + pad;
        (cx, tx, (cx - pad - tx).max(0.0))
    };
    if width > 1.0 {
        caption.draw(canvas, rect(cap_x, row.y, width, row.height));
    }
    let mut text = painter.label(
        canvas,
        label,
        Style::FONT_SIZE_BODY,
        if active {
            700
        } else if expressive {
            600
        } else {
            400
        },
        title_role,
    );
    text.ellipsis = true;
    text.draw(canvas, rect(text_x, row.y, text_w, row.height));
}

fn nonempty<'a>(text: &'a str, default: &'a str) -> &'a str {
    if text.is_empty() {
        default
    } else {
        text
    }
}

fn draw_progress(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    track: Rect,
    fraction: f32,
    fill_role: ColorRole,
) {
    let clamped = fraction.clamp(0.0, 1.0);
    if painter.tonal_expressive() {
        ProgressBar {
            progress: Progress::Determinate(clamped),
            radius: Some(track.height * 0.5),
            track: Some(canvas.color(ColorRole::SurfaceContainerHighest)),
            fill: Some(canvas.color(fill_role)),
            ..ProgressBar::default()
        }
        .draw(canvas, track);
    } else {
        ProgressBar {
            progress: Progress::Determinate(clamped),
            fill: Some(canvas.color(fill_role)),
            ..ProgressBar::default()
        }
        .draw(canvas, track);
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
                draw_progress(
                    canvas,
                    painter,
                    track,
                    f32::from(percent.min(100)) / 100.0,
                    if percent <= 15 && !state.model.battery_charging {
                        ColorRole::Error
                    } else {
                        ColorRole::Primary
                    },
                );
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
                painter.segments_on_card(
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
                    draw_progress(
                        canvas,
                        painter,
                        rect(rest.x, rest.y + side, rest.width, track_h),
                        f32::from(dev.percent.min(100)) / 100.0,
                        ColorRole::Primary,
                    );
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
) -> f32 {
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
    let expressive = painter.tonal_expressive();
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
        if expressive {
            let card_h = list
                .height
                .min(painter.px(180.0))
                .max(row_h.min(list.height));
            let card_y = list.y + ((list.height - card_h) * 0.35).max(0.0);
            let area = rect(list.x, card_y, list.width, card_h);
            painter.card(canvas, area);
            let inner = inset(area, pad, pad);
            let badge_s = painter
                .px(Style::CONTROL_HEIGHT_LG)
                .min(inner.height * 0.45);
            let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS * 1.5);
            let sub_h = painter.px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS);
            let stack_h = (badge_s + gap + title_h + painter.px(2.0) + sub_h).min(inner.height);
            let stack = centered(inner, inner.width, stack_h);
            let badge = rect(
                stack.x + (stack.width - badge_s) * 0.5,
                stack.y,
                badge_s,
                badge_s,
            );
            let badge_bg = painter.tonal_fill(
                canvas,
                ColorRole::SurfaceContainer,
                ColorRole::SurfaceContainerHigh,
                ColorRole::SurfaceContainerHighest,
            );
            canvas.rect(badge, badge_s * 0.5, badge_bg);
            canvas.glyph(
                badge,
                "bell",
                (badge_s * 0.48).round(),
                canvas.color(ColorRole::OnSurfaceVariant),
            );
            let ty = bottom(badge) + gap;
            centered_label(painter.label(
                canvas,
                title,
                Style::FONT_SIZE_BODY,
                700,
                ColorRole::OnSurface,
            ))
            .draw(canvas, rect(stack.x, ty, stack.width, title_h));
            centered_label(painter.label(
                canvas,
                message,
                Style::FONT_SIZE_CAPTION,
                400,
                ColorRole::OnSurfaceVariant,
            ))
            .draw(
                canvas,
                rect(
                    stack.x,
                    ty + title_h + painter.px(2.0),
                    stack.width,
                    (bottom(inner) - (ty + title_h + painter.px(2.0))).max(0.0),
                ),
            );
            return 0.0;
        }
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
            rect(inner.x, y, inner.width, (bottom(inner) - y).max(0.0)),
            ColorRole::OnSurfaceVariant,
        );
        return 0.0;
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
                        if expressive {
                            let bg = if gstate.hovered || gstate.pressed {
                                canvas.color(ColorRole::SurfaceContainerHighest)
                            } else {
                                painter.tonal_fill(
                                    canvas,
                                    ColorRole::Surface,
                                    ColorRole::SurfaceContainerHigh,
                                    ColorRole::SurfaceContainerHighest,
                                )
                            };
                            canvas.rect(
                                row,
                                pill_radius(row),
                                bg.multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0)),
                            );
                            if gstate.focused {
                                canvas.border(
                                    row,
                                    pill_radius(row),
                                    canvas.color(ColorRole::Primary),
                                    Style::FOCUS_RING_WIDTH,
                                );
                            }
                        } else {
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
                        }
                        canvas.hit(&gid, row, gstate);
                        let inner = inset(row, pad, 0.0);
                        let clear_id = format!("notification-group-clear:{app}");
                        let show_mute = !app.is_empty();
                        let app_muted = show_mute
                            && state
                                .muted_notification_apps
                                .iter()
                                .any(|m| m.eq_ignore_ascii_case(app));
                        let btn_y = inner.y + (inner.height - btn_sm) * 0.5;
                        let mut ctrl_edge = if canvas.rtl { inner.x } else { right(inner) };
                        let clear_x = if canvas.rtl {
                            ctrl_edge
                        } else {
                            ctrl_edge - btn_sm
                        };
                        if clear_x >= inner.x - 0.1 && clear_x + btn_sm <= right(inner) + 0.1 {
                            painter.icon_on(
                                canvas,
                                &clear_id,
                                "trash",
                                rect(clear_x, btn_y, btn_sm, btn_sm),
                                ButtonVariant::Ghost,
                                SurfaceLevel::CardHigh,
                            );
                            ctrl_edge += if canvas.rtl {
                                btn_sm + gap
                            } else {
                                -(btn_sm + gap)
                            };
                        }
                        if show_mute {
                            let mute_x = if canvas.rtl {
                                ctrl_edge
                            } else {
                                ctrl_edge - btn_sm
                            };
                            if mute_x >= inner.x - 0.1 && mute_x + btn_sm <= right(inner) + 0.1 {
                                let mute_id = format!("notification-group-mute:{app}");
                                painter.icon_on(
                                    canvas,
                                    &mute_id,
                                    if app_muted { "bell-off" } else { "bell" },
                                    rect(mute_x, btn_y, btn_sm, btn_sm),
                                    if app_muted {
                                        ButtonVariant::TabActive
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                    SurfaceLevel::CardHigh,
                                );
                                ctrl_edge += if canvas.rtl {
                                    btn_sm + gap
                                } else {
                                    -(btn_sm + gap)
                                };
                            }
                        }
                        let chevron_x = if canvas.rtl {
                            ctrl_edge
                        } else {
                            ctrl_edge - btn_sm
                        };
                        if chevron_x >= inner.x - 0.1 && chevron_x + btn_sm <= right(inner) + 0.1 {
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
                            ctrl_edge += if canvas.rtl {
                                btn_sm + gap
                            } else {
                                -(btn_sm + gap)
                            };
                        }
                        let (label_x, avail_w) = if canvas.rtl {
                            (ctrl_edge, (right(inner) - ctrl_edge).max(0.0))
                        } else {
                            (inner.x, (ctrl_edge - inner.x).max(0.0))
                        };
                        if expressive {
                            let count_txt = count.to_string();
                            let pill_h = painter.px(20.0).min(inner.height);
                            let pill_w = (painter
                                .label(
                                    canvas,
                                    &count_txt,
                                    Style::FONT_SIZE_MINI,
                                    700,
                                    ColorRole::OnSecondaryContainer,
                                )
                                .measure(canvas, None)
                                .width
                                + painter.px(12.0))
                            .max(pill_h);
                            let name_lbl = painter.label(
                                canvas,
                                app,
                                Style::FONT_SIZE_BODY,
                                700,
                                ColorRole::OnSurface,
                            );
                            let name_w = name_lbl
                                .measure(canvas, None)
                                .width
                                .min((avail_w - pill_w - gap).max(0.0));
                            if canvas.rtl {
                                let nx = label_x + avail_w - name_w;
                                if name_w > 1.0 {
                                    name_lbl.draw(canvas, rect(nx, inner.y, name_w, inner.height));
                                }
                                let bx = nx - if name_w > 1.0 { gap } else { 0.0 } - pill_w;
                                if bx >= label_x {
                                    let badge = rect(
                                        bx,
                                        inner.y + (inner.height - pill_h) * 0.5,
                                        pill_w,
                                        pill_h,
                                    );
                                    canvas.rect(
                                        badge,
                                        pill_h * 0.5,
                                        canvas.color(ColorRole::SecondaryContainer),
                                    );
                                    centered_label(painter.label(
                                        canvas,
                                        &count_txt,
                                        Style::FONT_SIZE_MINI,
                                        700,
                                        ColorRole::OnSecondaryContainer,
                                    ))
                                    .draw(canvas, badge);
                                }
                            } else {
                                if name_w > 1.0 {
                                    name_lbl
                                        .draw(canvas, rect(label_x, inner.y, name_w, inner.height));
                                }
                                let bx = label_x + name_w + if name_w > 1.0 { gap } else { 0.0 };
                                if bx + pill_w <= label_x + avail_w {
                                    let badge = rect(
                                        bx,
                                        inner.y + (inner.height - pill_h) * 0.5,
                                        pill_w,
                                        pill_h,
                                    );
                                    canvas.rect(
                                        badge,
                                        pill_h * 0.5,
                                        canvas.color(ColorRole::SecondaryContainer),
                                    );
                                    centered_label(painter.label(
                                        canvas,
                                        &count_txt,
                                        Style::FONT_SIZE_MINI,
                                        700,
                                        ColorRole::OnSecondaryContainer,
                                    ))
                                    .draw(canvas, badge);
                                }
                            }
                        } else if avail_w > 1.0 {
                            let text = format!("{app} ({count})");
                            painter
                                .label(
                                    canvas,
                                    &text,
                                    Style::FONT_SIZE_BODY,
                                    700,
                                    ColorRole::OnSurface,
                                )
                                .draw(canvas, rect(label_x, inner.y, avail_w, inner.height));
                        }
                    }
                    NotifRow::Card(entry, meta) => {
                        let id = format!("notification:{}", entry.id);
                        let card_state = painter.interaction.state(&id);
                        if expressive {
                            let bg = if card_state.hovered || card_state.pressed {
                                painter.tonal_fill(
                                    canvas,
                                    ColorRole::SurfaceContainer,
                                    ColorRole::SurfaceContainerHigh,
                                    ColorRole::SurfaceContainerHighest,
                                )
                            } else {
                                canvas.color(ColorRole::SurfaceContainer)
                            };
                            canvas.rect(
                                row,
                                painter.card_radius(canvas),
                                bg.multiply_alpha(painter.style.card_opacity.clamp(0.0, 1.0)),
                            );
                            if card_state.focused {
                                canvas.border(
                                    row,
                                    painter.card_radius(canvas),
                                    canvas.color(ColorRole::Primary),
                                    Style::FOCUS_RING_WIDTH,
                                );
                            }
                        } else {
                            painter.card(canvas, row);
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
                        }
                        canvas.hit(&id, row, card_state);
                        let inner = inset(row, pad, pad);
                        let side = painter
                            .px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS)
                            .min(inner.width * 0.3);
                        let icon_x = if canvas.rtl {
                            right(inner) - side
                        } else {
                            inner.x
                        };
                        let icon_rect = rect(icon_x, inner.y, side, side);
                        if let Some(tex) = meta.and_then(|m| m.icon) {
                            let mut img = Image::new(tex, ImageFitMode::Cover);
                            img.style.radius = if expressive {
                                side * 0.5
                            } else {
                                painter.row_radius(canvas)
                            };
                            img.draw(canvas, icon_rect);
                        } else if expressive {
                            canvas.rect(
                                icon_rect,
                                side * 0.5,
                                canvas.color(ColorRole::SecondaryContainer),
                            );
                            canvas.glyph(
                                icon_rect,
                                nonempty(entry.glyph, "bell"),
                                (side * 0.52).round(),
                                canvas.color(ColorRole::OnSecondaryContainer),
                            );
                        } else {
                            canvas.glyph(
                                icon_rect,
                                nonempty(entry.glyph, "bell"),
                                painter.px(TAB_GLYPH),
                                canvas.color(ColorRole::OnSurfaceVariant),
                            );
                        }
                        let (content_x, width) = if canvas.rtl {
                            (inner.x, (icon_rect.x - pad - inner.x).max(0.0))
                        } else {
                            let cx = inner.x + side + pad;
                            (cx, (right(inner) - cx).max(0.0))
                        };
                        let expanded = meta.is_some_and(|m| m.expanded);
                        let mut ctrl_edge = if canvas.rtl {
                            content_x
                        } else {
                            content_x + width
                        };
                        let del_x = if canvas.rtl {
                            ctrl_edge
                        } else {
                            ctrl_edge - btn_sm
                        };
                        if del_x >= content_x - 0.1 && del_x + btn_sm <= content_x + width + 0.1 {
                            painter.card_icon(
                                canvas,
                                &format!("notification-delete:{}", entry.id),
                                "x",
                                rect(del_x, inner.y, btn_sm, btn_sm),
                                ButtonVariant::Ghost,
                            );
                            ctrl_edge += if canvas.rtl {
                                btn_sm + gap
                            } else {
                                -(btn_sm + gap)
                            };
                        }
                        let exp_x = if canvas.rtl {
                            ctrl_edge
                        } else {
                            ctrl_edge - btn_sm
                        };
                        if exp_x >= content_x - 0.1 && exp_x + btn_sm <= content_x + width + 0.1 {
                            painter.card_icon(
                                canvas,
                                &format!("notification-expand:{}", entry.id),
                                if expanded {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                rect(exp_x, inner.y, btn_sm, btn_sm),
                                ButtonVariant::Ghost,
                            );
                            ctrl_edge += if canvas.rtl {
                                btn_sm + gap
                            } else {
                                -(btn_sm + gap)
                            };
                        }
                        let ts_text = meta.map_or("", |m| m.timestamp_text);
                        let header_avail = if canvas.rtl {
                            (content_x + width - ctrl_edge).max(0.0)
                        } else {
                            (ctrl_edge - content_x).max(0.0)
                        };
                        let raw_ts_w = if ts_text.is_empty() {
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
                        };
                        let show_ts =
                            raw_ts_w > 0.0 && header_avail >= raw_ts_w + gap + painter.px(24.0);
                        let ts_draw_w = if show_ts { raw_ts_w } else { 0.0 };
                        let title_w =
                            (header_avail - if show_ts { ts_draw_w + gap } else { 0.0 }).max(0.0);
                        let title_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS);
                        if canvas.rtl {
                            let tx = content_x + width - title_w;
                            if title_w > 1.0 {
                                painter
                                    .label(
                                        canvas,
                                        nonempty(entry.title, "Untitled"),
                                        Style::FONT_SIZE_BODY,
                                        700,
                                        ColorRole::OnSurface,
                                    )
                                    .draw(canvas, rect(tx, inner.y, title_w, title_h));
                            }
                            if show_ts {
                                painter
                                    .label(
                                        canvas,
                                        ts_text,
                                        Style::FONT_SIZE_MINI,
                                        400,
                                        ColorRole::OnSurfaceVariant,
                                    )
                                    .draw(canvas, rect(ctrl_edge, inner.y, ts_draw_w, title_h));
                            }
                        } else {
                            if title_w > 1.0 {
                                painter
                                    .label(
                                        canvas,
                                        nonempty(entry.title, "Untitled"),
                                        Style::FONT_SIZE_BODY,
                                        700,
                                        ColorRole::OnSurface,
                                    )
                                    .draw(canvas, rect(content_x, inner.y, title_w, title_h));
                            }
                            if show_ts {
                                let mut ts_lbl = painter.label(
                                    canvas,
                                    ts_text,
                                    Style::FONT_SIZE_MINI,
                                    400,
                                    ColorRole::OnSurfaceVariant,
                                );
                                ts_lbl.align = TextAlign::End;
                                ts_lbl.draw(
                                    canvas,
                                    rect(ctrl_edge - ts_draw_w, inner.y, ts_draw_w, title_h),
                                );
                            }
                        }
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
                                    content_x,
                                    inner.y + title_h,
                                    width,
                                    (inner.height - title_h - actions_reserved).max(0.0),
                                ),
                            );
                        if let Some(meta) = meta.filter(|m| !m.actions.is_empty()) {
                            let mut ax = if canvas.rtl {
                                content_x + width
                            } else {
                                content_x
                            };
                            let ay = bottom(inner) - reply_reserved - action_h;
                            let actions = &meta.actions[..meta.actions.len().min(3)];
                            let mut widths = [0.0; 3];
                            for (&(_, label), bw) in actions.iter().zip(&mut widths) {
                                *bw = (painter
                                    .label(
                                        canvas,
                                        label,
                                        Style::FONT_SIZE_CAPTION,
                                        600,
                                        ColorRole::OnSurface,
                                    )
                                    .measure(canvas, None)
                                    .width
                                    + if expressive { 2.5 * gap } else { 2.0 * gap })
                                .max(painter.px(24.0));
                            }
                            let gaps = (actions.len() - 1) as f32;
                            let action_gap = if widths.iter().sum::<f32>() + gaps * gap > width {
                                let compact = painter.px(Style::SPACE_XS);
                                widths.fill((width - gaps * compact) / actions.len() as f32);
                                compact
                            } else {
                                gap
                            };
                            for (&(key, label), bw) in actions.iter().zip(widths) {
                                if bw <= 4.0 {
                                    break;
                                }
                                let bx = if canvas.rtl { ax - bw } else { ax };
                                let aid = format!("notification-action:{}:{key}", entry.id);
                                let mut act_btn =
                                    StyledButton::new(&aid, label, ButtonVariant::Tonal);
                                act_btn.state = painter.interaction.state(&aid);
                                act_btn.font_size = Some(painter.px(Style::FONT_SIZE_CAPTION));
                                act_btn.padding_x = Some(action_gap);
                                act_btn.surface = SurfaceLevel::CardHigh;
                                painter.draw_button(canvas, act_btn, rect(bx, ay, bw, action_h));
                                ax += if canvas.rtl {
                                    -(bw + action_gap)
                                } else {
                                    bw + action_gap
                                };
                            }
                        }
                        if replying {
                            let ry = bottom(inner) - reply_h;
                            let btn_w = reply_h.min(width * 0.28);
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
                            let (reply_x, send_x, cancel_x) = if canvas.rtl {
                                (
                                    content_x + 2.0 * (btn_w + xs),
                                    content_x + btn_w + xs,
                                    content_x,
                                )
                            } else {
                                (
                                    content_x,
                                    content_x + input_w + xs,
                                    content_x + width - btn_w,
                                )
                            };
                            let reply_rect = rect(reply_x, ry, input_w, reply_h);
                            if expressive {
                                painter.pill_input_frame(
                                    canvas,
                                    reply_rect,
                                    SurfaceLevel::Card,
                                    true,
                                    rstate.hovered,
                                );
                            }
                            input.draw(
                                canvas,
                                "notification-reply-input",
                                reply_rect,
                                notification_reply_text_style(painter.style),
                                rstate,
                                state.now_ms,
                            );
                            if btn_w > 4.0 {
                                painter.card_icon(
                                    canvas,
                                    &format!("notification-reply-send:{}", entry.id),
                                    "arrow-up",
                                    rect(send_x, ry, btn_w, reply_h),
                                    ButtonVariant::Primary,
                                );
                                painter.card_icon(
                                    canvas,
                                    &format!("notification-reply-cancel:{}", entry.id),
                                    "x",
                                    rect(cancel_x, ry, btn_w, reply_h),
                                    ButtonVariant::Tonal,
                                );
                            }
                        }
                    }
                }
            }
        },
    );
    (total_extent - list.height).max(0.0)
}

fn notification_reply_text_style(style: &super::PanelRenderStyle) -> TextInputStyle<'_> {
    TextInputStyle {
        font_family: &style.font_family,
        frame_visible: !style.is_tonal_expressive(),
        surface_opacity: style.card_opacity,
        ..TextInputStyle::default()
    }
}

pub fn place_notification_reply_caret(
    input: &mut TextInput,
    bounds: Rect,
    pointer: Point,
    panel_style: &super::PanelRenderStyle,
    palette: &Palette,
    now_ms: u64,
) -> bool {
    let input_style = notification_reply_text_style(panel_style);
    kaze_render::with_exact_text(|text| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas =
            ControlCanvas::new(&mut ops, &mut hits, palette, panel_style.theme(), text);
        canvas.text_scale = panel_style.scale();
        canvas.font_family.clone_from(&panel_style.font_family);
        canvas.rtl = panel_style.runtime.rtl;
        input.draw(
            &mut canvas,
            "",
            bounds,
            input_style,
            ControlState {
                focused: true,
                ..Default::default()
            },
            now_ms,
        );
        input.pointer_select(&mut canvas, bounds, input_style, pointer, false, 1, now_ms)
    })
}

fn format_mm_ss(us: i64) -> String {
    let total_secs = (us.max(0) / 1_000_000) as u64;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

fn draw_sparkline(
    canvas: &mut ControlCanvas<'_>,
    painter: Painter<'_>,
    bounds: Rect,
    samples: &[f32],
    role: ColorRole,
) {
    if samples.is_empty() || bounds.width <= 2.0 || bounds.height <= 2.0 {
        return;
    }
    canvas.rect(
        bounds,
        if painter.tonal_expressive() {
            painter.row_radius(canvas)
        } else {
            canvas.theme.radius(Style::RADIUS_SM)
        },
        canvas.color(ColorRole::SurfaceContainerHigh),
    );
    let count = samples.len().min(32);
    let slice = &samples[samples.len() - count..];
    let gap = painter.px(2.0).round().max(1.0);
    let step = (bounds.width + gap) / count as f32;
    let bar_w = (step - gap).floor().max(1.5);
    let color = canvas.color(role);
    let bar_r = if painter.tonal_expressive() {
        bar_w * 0.5
    } else {
        bar_w * 0.35 * canvas.theme.corner_radius_scale.clamp(0.0, 1.0)
    };
    for (idx, &val) in slice.iter().enumerate() {
        let frac = (val / 100.0).clamp(0.04, 1.0);
        let h = (bounds.height * frac).round().max(2.0);
        let x0 = bounds.x + (idx as f32 * step).round();
        let x1 = if idx + 1 == count {
            right(bounds)
        } else {
            (bounds.x + ((idx + 1) as f32 * step).round() - gap).max(x0 + 1.5)
        };
        let y = bottom(bounds) - h;
        canvas.rect(rect(x0, y, (x1 - x0).max(1.5), h), bar_r, color);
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
) -> Option<ControlCenterScrollMetrics> {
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
            let line_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS).round();
            let chip_h = painter.px(22.0).round();
            let has_health = !state.service_health.is_empty();
            let overview_lines = usize::from(!overview_primary.is_empty())
                + usize::from(!overview_secondary.is_empty());
            let section_title_h = painter
                .px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM)
                .round();
            let heading_h = painter
                .px(Style::CONTROL_HEIGHT_SM - Style::SPACE_SM - Style::SPACE_XS * 0.5)
                + painter.px(Style::SPACE_SM);
            let half_gap = (gap * 0.5).round();
            let overview_h = (overview_lines > 0 || has_health).then_some(
                (2.0 * pad
                    + heading_h
                    + overview_lines as f32 * line_h
                    + if overview_lines > 1 { half_gap } else { 0.0 }
                    + if has_health {
                        chip_h + if overview_lines > 0 { gap } else { 0.0 }
                    } else {
                        0.0
                    })
                .round(),
            );
            let stat_label_h = painter
                .px(Style::FONT_SIZE_CAPTION + Style::SPACE_XS)
                .round();
            let spark_h = painter.px(28.0).round();
            let bars_h = painter.px(18.0).round();
            let has_stat_history = !state.cpu_history.is_empty() || !state.ram_history.is_empty();
            let has_cores = !state.cpu_cores.is_empty();
            let stat_card_h = (2.0 * pad
                + heading_h
                + track_h
                + half_gap
                + stat_label_h
                + if has_stat_history {
                    half_gap + spark_h
                } else {
                    0.0
                }
                + if has_cores { half_gap + bars_h } else { 0.0 })
            .round();
            let gpu_label_h = painter.px(Style::FONT_SIZE_BODY + Style::SPACE_XS).round();
            let gpu_h = (state.gpu_percent.is_some()
                || !state.gpu_history.is_empty()
                || !state.gpu_vram_detail.is_empty())
            .then_some(
                (2.0 * pad
                    + heading_h
                    + track_h
                    + half_gap
                    + gpu_label_h
                    + if state.gpu_history.is_empty() {
                        0.0
                    } else {
                        half_gap + spark_h
                    })
                .round(),
            );
            let net_load_h = (!state.net_rx_rate.is_empty()
                || !state.net_tx_rate.is_empty()
                || !state.load_avg.is_empty())
            .then_some((2.0 * pad + heading_h + line_h).round());
            let proc_row_h = painter.px(Style::CONTROL_HEIGHT_SM).round();
            let proc_gap = painter.px(Style::SPACE_XS).round();
            let proc_count = state.top_processes.len().min(5);
            let proc_h = (proc_count > 0).then_some(
                (2.0 * pad
                    + section_title_h
                    + gap
                    + proc_count as f32 * proc_row_h
                    + proc_count.saturating_sub(1) as f32 * proc_gap)
                    .round(),
            );
            let row_h = painter.px(Style::CONTROL_HEIGHT_SM).round();
            let disks_h = (!state.disks.is_empty()).then_some(
                (2.0 * pad
                    + heading_h
                    + state.disks.len() as f32 * (row_h + track_h)
                    + state.disks.len().saturating_sub(1) as f32 * gap)
                    .round(),
            );
            let tool_btn_h = painter.px(Style::CONTROL_HEIGHT_SM).round();
            let tools_h = (2.0 * pad + heading_h + tool_btn_h).round();
            let total_h = overview_h.map_or(0.0, |h| h + pad)
                + stat_card_h
                + pad
                + gpu_h.map_or(0.0, |h| h + pad)
                + net_load_h.map_or(0.0, |h| h + pad)
                + proc_h.map_or(0.0, |h| h + pad)
                + disks_h.map_or(0.0, |h| h + pad)
                + tools_h;
            let gutter = if total_h > body.height {
                OverlayScrollbar::gutter(painter.style.scale()).ceil()
            } else {
                0.0
            };
            let content_x = body.x + if canvas.rtl { gutter } else { 0.0 };
            let content_w = (body.width - gutter).max(1.0);
            painter.scroll(
                canvas,
                "system-scrollbar",
                body,
                total_h,
                state.scroll_offset,
                |canvas, offset| {
                    let mut y = (body.y - offset).round();
                    if let Some(h) = overview_h {
                        let area = rect(content_x, y, content_w, h);
                        let mut rest = section(canvas, painter, "System Status", area, h);
                        if !overview_primary.is_empty() {
                            line_label(
                                canvas,
                                painter,
                                &overview_primary,
                                rect(rest.x, rest.y, rest.width, line_h),
                                ColorRole::OnSurface,
                            );
                            rest.y += line_h
                                + if !overview_secondary.is_empty() {
                                    half_gap
                                } else {
                                    gap
                                };
                        }
                        if !overview_secondary.is_empty() {
                            line_label(
                                canvas,
                                painter,
                                &overview_secondary,
                                rect(rest.x, rest.y, rest.width, line_h),
                                ColorRole::OnSurfaceVariant,
                            );
                            rest.y += line_h + gap;
                        }
                        if has_health {
                            let count = state.service_health.len().min(4);
                            let chip_gap = painter.px(Style::SPACE_XS).round();
                            let chip_step = (rest.width + chip_gap) / count as f32;
                            let dot_sz = painter.px(6.0).round();
                            let chip_r = if painter.tonal_expressive() {
                                chip_h * 0.5
                            } else {
                                canvas.theme.radius(Style::RADIUS_MD)
                            };
                            let dot_r =
                                dot_sz * 0.5 * canvas.theme.corner_radius_scale.clamp(0.0, 1.0);
                            for (idx, &(svc_name, ok)) in
                                state.service_health.iter().take(count).enumerate()
                            {
                                let cx0 = rest.x + (idx as f32 * chip_step).round();
                                let cx1 = if idx + 1 == count {
                                    right(rest)
                                } else {
                                    (rest.x + ((idx + 1) as f32 * chip_step).round() - chip_gap)
                                        .max(cx0 + 1.0)
                                };
                                let chip = rect(cx0, rest.y.round(), (cx1 - cx0).max(1.0), chip_h);
                                canvas.rect(
                                    chip,
                                    chip_r,
                                    canvas.color(ColorRole::SurfaceContainerHigh),
                                );
                                let dot_x = (chip.x + painter.px(7.0)).round();
                                let dot_y = chip.y + ((chip.height - dot_sz) * 0.5).floor();
                                canvas.rect(
                                    rect(dot_x, dot_y, dot_sz, dot_sz),
                                    dot_r,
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
                                            dot_x + dot_sz + painter.px(5.0).round(),
                                            chip.y,
                                            (right(chip)
                                                - (dot_x + dot_sz + painter.px(9.0).round()))
                                            .max(1.0),
                                            chip.height,
                                        ),
                                    );
                            }
                        }
                        y += h + pad;
                    }
                    let left_w = ((content_w - pad) * 0.5).floor();
                    let right_w = (content_w - pad - left_w).max(1.0);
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
                        let card_x = if index == 0 {
                            content_x
                        } else {
                            content_x + left_w + pad
                        };
                        let card_w = if index == 0 { left_w } else { right_w };
                        let area = rect(card_x, y, card_w, stat_card_h);
                        let rest = section(canvas, painter, name, area, stat_card_h);
                        let frac = (value / 100.0).clamp(0.0, 1.0);
                        draw_progress(
                            canvas,
                            painter,
                            rect(rest.x, rest.y, rest.width, track_h),
                            frac,
                            if index == 0 {
                                ColorRole::Primary
                            } else {
                                ColorRole::Secondary
                            },
                        );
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
                                rect(
                                    rest.x,
                                    rest.y + track_h + half_gap,
                                    rest.width,
                                    stat_label_h,
                                ),
                            );
                        let mut sub_y = rest.y + track_h + half_gap + stat_label_h + half_gap;
                        if has_stat_history {
                            if !history.is_empty() {
                                draw_sparkline(
                                    canvas,
                                    painter,
                                    rect(rest.x, sub_y, rest.width, spark_h),
                                    history,
                                    if index == 0 {
                                        ColorRole::Primary
                                    } else {
                                        ColorRole::Secondary
                                    },
                                );
                            }
                            sub_y += spark_h + half_gap;
                        }
                        if index == 0 && has_cores {
                            let cores = state.cpu_cores.len().min(32);
                            let core_gap = painter.px(2.0).round().max(1.0);
                            let slot_step = (rest.width + core_gap) / cores as f32;
                            let bar_w = (slot_step - core_gap).floor().max(2.0);
                            let bg = painter.tonal_fill(
                                canvas,
                                ColorRole::SurfaceContainer,
                                ColorRole::SurfaceContainerHigh,
                                ColorRole::SurfaceContainerHighest,
                            );
                            let fg = canvas.color(ColorRole::Primary);
                            let warn = canvas.color(ColorRole::Error);
                            let core_r = if painter.tonal_expressive() {
                                bar_w * 0.5
                            } else {
                                1.5 * canvas.theme.corner_radius_scale.clamp(0.0, 1.0)
                            };
                            for (c_idx, &pct) in state.cpu_cores.iter().take(cores).enumerate() {
                                let bx0 = rest.x + (c_idx as f32 * slot_step).round();
                                let bx1 = if c_idx + 1 == cores {
                                    right(rest)
                                } else {
                                    (rest.x + ((c_idx + 1) as f32 * slot_step).round() - core_gap)
                                        .max(bx0 + 2.0)
                                };
                                let bw = (bx1 - bx0).max(2.0);
                                canvas.rect(rect(bx0, sub_y, bw, bars_h), core_r, bg);
                                let bh = (bars_h * (pct / 100.0).clamp(0.06, 1.0)).round().max(2.0);
                                canvas.rect(
                                    rect(bx0, sub_y + bars_h - bh, bw, bh),
                                    core_r,
                                    if pct >= 85.0 { warn } else { fg },
                                );
                            }
                        } else if index == 1 && has_cores {
                            let cores_txt = format!("{} cores online", state.cpu_cores.len());
                            painter
                                .label(
                                    canvas,
                                    &cores_txt,
                                    Style::FONT_SIZE_MINI,
                                    500,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .draw(canvas, rect(rest.x, sub_y, rest.width, bars_h));
                        }
                    }
                    y += stat_card_h + pad;
                    if let Some(h) = gpu_h {
                        let area = rect(content_x, y, content_w, h);
                        let rest = section(canvas, painter, "GPU", area, h);
                        let val = state.gpu_percent.unwrap_or(0.0);
                        draw_progress(
                            canvas,
                            painter,
                            rect(rest.x, rest.y, rest.width, track_h),
                            val / 100.0,
                            ColorRole::Tertiary,
                        );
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
                        line_label(
                            canvas,
                            painter,
                            &sub,
                            rect(rest.x, rest.y + track_h + half_gap, rest.width, gpu_label_h),
                            ColorRole::OnSurfaceVariant,
                        );
                        if !state.gpu_history.is_empty() {
                            draw_sparkline(
                                canvas,
                                painter,
                                rect(
                                    rest.x,
                                    rest.y + track_h + half_gap + gpu_label_h + half_gap,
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
                        let area = rect(content_x, y, content_w, h);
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
                        let area = rect(content_x, y, content_w, h);
                        painter.card(canvas, area);
                        let inner = inset(area, pad, pad);
                        let sort_w = painter.px(44.0).round();
                        let sort_gap = painter.px(Style::SPACE_XS).round();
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
                        let ram_x = (right(inner) - sort_w).round();
                        let cpu_x = ram_x - sort_gap - sort_w;
                        for (id, text, x, active) in [
                            ("sys-sort:cpu", "CPU", cpu_x, !state.process_sort_ram),
                            ("sys-sort:ram", "RAM", ram_x, state.process_sort_ram),
                        ] {
                            let mut sort_btn = StyledButton::new(
                                id,
                                text,
                                if active {
                                    ButtonVariant::TabActive
                                } else {
                                    ButtonVariant::Tonal
                                },
                            );
                            sort_btn.state = painter.interaction.state(id);
                            sort_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                            sort_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                            sort_btn.surface = SurfaceLevel::Card;
                            painter.draw_button(
                                canvas,
                                sort_btn,
                                rect(x, inner.y, sort_w, section_title_h),
                            );
                        }
                        let mut py = inner.y + section_title_h + gap;
                        let kill_sz = painter.px(26.0).round();
                        let stats_w = painter.px(116.0).round();
                        for proc_item in state.top_processes.iter().take(5) {
                            let row = rect(inner.x, py, inner.width, proc_row_h);
                            painter.nested_row(canvas, row);
                            let ri = inset(row, painter.px(8.0).round(), 0.0);
                            let kill_x = (right(ri) - kill_sz).round();
                            let stats_x = (kill_x - gap - stats_w).round();
                            let name_w = (stats_x - gap - ri.x).max(1.0);
                            painter
                                .label(
                                    canvas,
                                    proc_item.name,
                                    Style::FONT_SIZE_CAPTION,
                                    600,
                                    ColorRole::OnSurface,
                                )
                                .draw(canvas, rect(ri.x, ri.y, name_w, ri.height));
                            let ram_txt = if proc_item.ram_mb >= 1024 {
                                format!("{:.1}G", proc_item.ram_mb as f64 / 1024.0)
                            } else {
                                format!("{}M", proc_item.ram_mb)
                            };
                            let metric = format!("{:4.1}%  {:>5}", proc_item.cpu_percent, ram_txt);
                            let mut mlbl = painter.label(
                                canvas,
                                &metric,
                                Style::FONT_SIZE_MINI,
                                500,
                                ColorRole::OnSurfaceVariant,
                            );
                            mlbl.align = TextAlign::End;
                            mlbl.draw(canvas, rect(stats_x, ri.y, stats_w, ri.height));
                            let kill_id = format!("sys-kill:{}", proc_item.pid);
                            painter.icon_on(
                                canvas,
                                &kill_id,
                                "x",
                                rect(
                                    kill_x,
                                    ri.y + ((ri.height - kill_sz) * 0.5).floor(),
                                    kill_sz,
                                    kill_sz,
                                ),
                                ButtonVariant::Ghost,
                                SurfaceLevel::CardHigh,
                            );
                            py += proc_row_h + proc_gap;
                        }
                        y += h + pad;
                    }
                    if let Some(h) = disks_h {
                        let area = rect(content_x, y, content_w, h);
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
                            draw_progress(
                                canvas,
                                painter,
                                rect(rest.x, rest.y + row_h, rest.width, track_h),
                                disk.used_percent / 100.0,
                                ColorRole::Primary,
                            );
                            rest.y += row_h + track_h + gap;
                        }
                        y += h + pad;
                    }
                    let tools_area = rect(content_x, y, content_w, tools_h);
                    let tools_rest = section(canvas, painter, "Quick Tools", tools_area, tools_h);
                    let tool_gap = painter.px(Style::SPACE_XS).round();
                    let tools = [
                        ("sys-tool:btop", "btop", "terminal"),
                        ("sys-tool:mirror", "Mirrors", "server"),
                        ("sys-tool:vm", "VMs", "cpu"),
                        ("sys-tool:theme-hub", "Themes", "palette"),
                        ("sys-tool:keybinds", "Keys", "keyboard"),
                    ];
                    let tool_count = tools.len();
                    let tool_step = (tools_rest.width + tool_gap) / tool_count as f32;
                    for (idx, (id, label, glyph)) in tools.into_iter().enumerate() {
                        let tx0 = tools_rest.x + (idx as f32 * tool_step).round();
                        let tx1 = if idx + 1 == tool_count {
                            right(tools_rest)
                        } else {
                            (tools_rest.x + ((idx + 1) as f32 * tool_step).round() - tool_gap)
                                .max(tx0 + 1.0)
                        };
                        let mut tool_btn = StyledButton::new(id, label, ButtonVariant::Tonal);
                        tool_btn.state = painter.interaction.state(id);
                        tool_btn.leading = Some(glyph);
                        tool_btn.glyph_size = Some(painter.px(14.0));
                        tool_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                        tool_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                        tool_btn.surface = SurfaceLevel::Card;
                        painter.draw_button(
                            canvas,
                            tool_btn,
                            rect(tx0, tools_rest.y.round(), (tx1 - tx0).max(1.0), tool_btn_h),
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
                    let draw_header = |canvas: &mut ControlCanvas<'_>,
                                       inner: Rect,
                                       title: &str,
                                       active: bool,
                                       status: &str,
                                       active_role: ColorRole,
                                       active_fg: ColorRole| {
                        let badge_w = painter.px(88.0).min(inner.width * 0.5);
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
                        let badge = rect(right(inner) - badge_w, inner.y, badge_w, section_title_h);
                        let idle_badge = painter.tonal_fill(
                            canvas,
                            ColorRole::SurfaceContainer,
                            ColorRole::SurfaceContainerHigh,
                            ColorRole::SurfaceContainerHighest,
                        );
                        canvas.rect(
                            badge,
                            if painter.tonal_expressive() {
                                badge.height * 0.5
                            } else {
                                canvas.theme.radius(Style::RADIUS_MD)
                            },
                            if active {
                                canvas.color(active_role)
                            } else {
                                idle_badge
                            },
                        );
                        centered_label(painter.label(
                            canvas,
                            status,
                            Style::FONT_SIZE_MINI,
                            700,
                            if active {
                                active_fg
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
                        ColorRole::OnError,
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
                        let mut cap_btn = StyledButton::new(id, label, ButtonVariant::Tonal);
                        cap_btn.state = painter.interaction.state(id);
                        cap_btn.leading = Some(glyph);
                        cap_btn.glyph_size = Some(painter.px(14.0));
                        cap_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                        cap_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                        cap_btn.surface = SurfaceLevel::Card;
                        painter.draw_button(
                            canvas,
                            cap_btn,
                            rect(rec_in.x + idx as f32 * (w3 + btn_gap), ry1, w3, btn_h),
                        );
                    }
                    let ry2 = ry1 + btn_h + btn_gap;
                    let w2 = ((rec_in.width - btn_gap) * 0.5).max(1.0);
                    let mut audio_btn =
                        StyledButton::new("cap-record:audio", "With Audio", ButtonVariant::Tonal);
                    audio_btn.state = painter.interaction.state("cap-record:audio");
                    audio_btn.leading = Some("mic");
                    audio_btn.glyph_size = Some(painter.px(14.0));
                    audio_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                    audio_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                    audio_btn.surface = SurfaceLevel::Card;
                    painter.draw_button(canvas, audio_btn, rect(rec_in.x, ry2, w2, btn_h));
                    let mut stop_btn = StyledButton::new(
                        "cap-record:stop",
                        "Stop Recording",
                        if state.recording_active {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Tonal
                        },
                    );
                    stop_btn.state = painter.interaction.state("cap-record:stop");
                    stop_btn.leading = Some("player-stop");
                    stop_btn.glyph_size = Some(painter.px(14.0));
                    stop_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                    stop_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                    stop_btn.surface = SurfaceLevel::Card;
                    painter.draw_button(
                        canvas,
                        stop_btn,
                        rect(rec_in.x + w2 + btn_gap, ry2, w2, btn_h),
                    );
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
                        ColorRole::OnPrimary,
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
                        let mut disp_btn = StyledButton::new(id, label, ButtonVariant::Tonal);
                        disp_btn.state = painter.interaction.state(id);
                        disp_btn.leading = Some(glyph);
                        disp_btn.glyph_size = Some(painter.px(14.0));
                        disp_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                        disp_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                        disp_btn.surface = SurfaceLevel::Card;
                        painter.draw_button(
                            canvas,
                            disp_btn,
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
                        let mut disp_btn = StyledButton::new(id, label, variant);
                        disp_btn.state = painter.interaction.state(id);
                        disp_btn.leading = Some(glyph);
                        disp_btn.glyph_size = Some(painter.px(14.0));
                        disp_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                        disp_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                        disp_btn.surface = SurfaceLevel::Card;
                        painter.draw_button(
                            canvas,
                            disp_btn,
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
                        let mut shot_btn = StyledButton::new(id, label, ButtonVariant::Tonal);
                        shot_btn.state = painter.interaction.state(id);
                        shot_btn.leading = Some(glyph);
                        shot_btn.glyph_size = Some(painter.px(14.0));
                        shot_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                        shot_btn.padding_x = Some(painter.px(Style::SPACE_XS));
                        shot_btn.surface = SurfaceLevel::Card;
                        painter.draw_button(
                            canvas,
                            shot_btn,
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
                let value_w = painter
                    .px(Style::CONTROL_HEIGHT_SM + Style::SPACE_XS)
                    .max(slider_value_width(canvas, painter, "N/A"));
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
                    let mut pbtn = StyledButton::new(
                        &id,
                        player,
                        if active {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    );
                    pbtn.state = painter.interaction.state(&id);
                    pbtn.surface = SurfaceLevel::Card;
                    painter.draw_button(
                        canvas,
                        pbtn,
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
            let expressive = painter.tonal_expressive();
            if let Some(texture) = image_texture(canvas, state.media_art, art) {
                let mut image = Image::new(&texture, ImageFitMode::Cover);
                image.style.radius = painter.card_radius(canvas);
                image.draw(canvas, art);
            } else if expressive {
                let fallback_bg = painter.tonal_fill(
                    canvas,
                    ColorRole::SurfaceContainer,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::SurfaceContainerHighest,
                );
                canvas.rect(art, painter.card_radius(canvas), fallback_bg);
                canvas.glyph(
                    art,
                    "disc",
                    art.width * 0.48,
                    canvas.color(if state.model.media_playing {
                        ColorRole::Primary
                    } else {
                        ColorRole::OnSurfaceVariant
                    }),
                );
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
                        if expressive { bar_w * 0.5 } else { bar_w * 0.4 },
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
            painter.card_icon(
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
                painter.card_icon(
                    canvas,
                    id,
                    glyph,
                    rect(mid_x + index as f32 * (side + gap), ctrl_y, side, side),
                    if index == 1 {
                        ButtonVariant::Primary
                    } else if painter.tonal_expressive() {
                        ButtonVariant::Tonal
                    } else {
                        ButtonVariant::Ghost
                    },
                );
            }
            painter.card_icon(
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
                painter.card_icon(
                    canvas,
                    "cc-cal-prev",
                    "chevron-left",
                    rect(inner.x, inner.y, btn_sm, btn_sm),
                    ButtonVariant::Tonal,
                );
                let today_label_w = painter
                    .label(
                        canvas,
                        "Today",
                        Style::FONT_SIZE_MINI,
                        600,
                        ColorRole::OnSurface,
                    )
                    .measure(canvas, None)
                    .width;
                let today_w = painter
                    .px(56.0)
                    .max(today_label_w + 2.0 * painter.px(Style::SPACE_XS))
                    .min((inner.width - 2.0 * btn_sm - 3.0 * gap).max(0.0));
                painter.card_icon(
                    canvas,
                    "cc-cal-next",
                    "chevron-right",
                    rect(right(inner) - btn_sm, inner.y, btn_sm, btn_sm),
                    ButtonVariant::Tonal,
                );
                let mut today_btn =
                    StyledButton::new("cc-cal-today", "Today", ButtonVariant::Tonal);
                today_btn.state = painter.interaction.state("cc-cal-today");
                today_btn.font_size = Some(painter.px(Style::FONT_SIZE_MINI));
                today_btn.padding_x = Some(((today_w - today_label_w) * 0.5).clamp(0.0, gap));
                today_btn.surface = SurfaceLevel::Card;
                painter.draw_button(
                    canvas,
                    today_btn,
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
                let expressive = painter.tonal_expressive();
                for col in 0..7 {
                    let wd = (start_wd + col) % 7;
                    let is_weekend = wd == 5 || wd == 6;
                    centered_label(painter.label(
                        canvas,
                        weekdays[wd],
                        Style::FONT_SIZE_MINI,
                        500,
                        if expressive && is_weekend {
                            ColorRole::Tertiary
                        } else {
                            ColorRole::OnSurfaceVariant
                        },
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
                for slot in 0..offset + usize::from(last_day) {
                    let row = slot / 7;
                    let col = slot % 7;
                    if col == 0 && config.calendar_show_week_numbers {
                        let ref_day = (slot.saturating_sub(offset) + 1) as u8;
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
                    if slot < offset {
                        continue;
                    }
                    let day = (slot - offset + 1) as u8;
                    let wd = (start_wd + col) % 7;
                    let is_weekend = wd == 5 || wd == 6;
                    let cell = rect(
                        grid_x + col as f32 * col_w,
                        date_y + row as f32 * day_row_h,
                        col_w,
                        day_row_h,
                    );
                    let btn_d = painter.px(28.0).min(cell.width).min(cell.height).max(0.0);
                    let day_btn = centered(cell, btn_d, btn_d);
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
                        let hover_bg = if expressive {
                            painter.tonal_fill(
                                canvas,
                                ColorRole::SurfaceContainer,
                                ColorRole::SurfaceContainerHigh,
                                ColorRole::SurfaceContainerHighest,
                            )
                        } else {
                            canvas.color(ColorRole::Hover)
                        };
                        canvas.rect(
                            day_btn,
                            if expressive {
                                day_btn.height * 0.5
                            } else {
                                canvas.theme.radius(Style::RADIUS_MD)
                            },
                            hover_bg,
                        );
                        if expressive {
                            ColorRole::OnSurface
                        } else {
                            ColorRole::OnHover
                        }
                    } else if is_today {
                        if expressive {
                            canvas.rect(
                                day_btn,
                                day_btn.height * 0.5,
                                canvas.color(ColorRole::SecondaryContainer),
                            );
                            ColorRole::OnSecondaryContainer
                        } else {
                            ColorRole::Primary
                        }
                    } else if expressive && is_weekend {
                        ColorRole::Tertiary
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
                if config.calendar_show_events_card {
                    let ev_y = bottom(grid_card) + pad;
                    let avail_h = (bottom(body) - ev_y).max(2.0 * side + pad);
                    let mut rest = section(
                        canvas,
                        painter,
                        "Events",
                        rect(body.x, ev_y, body.width, avail_h),
                        avail_h,
                    );
                    if state.calendar_hidden_past_count > 0 {
                        let toggle_h = painter.px(Style::CONTROL_HEIGHT_SM);
                        let toggle_gap = painter.px(Style::SPACE_XS);
                        let toggle_row = rect(rest.x, rest.y, rest.width, toggle_h);
                        painter.nested_row(canvas, toggle_row);
                        let toggle_label = if state.calendar_show_hidden_past {
                            format!("Hide {} past events", state.calendar_hidden_past_count)
                        } else {
                            format!("Show {} past events", state.calendar_hidden_past_count)
                        };
                        line_label(
                            canvas,
                            painter,
                            &toggle_label,
                            inset(toggle_row, pad * 0.75, 0.0),
                            ColorRole::Primary,
                        );
                        canvas.hit(
                            "cc-cal-toggle-past",
                            toggle_row,
                            painter.interaction.state("cc-cal-toggle-past"),
                        );
                        let used = toggle_h + toggle_gap;
                        rest = rect(
                            rest.x,
                            rest.y + used,
                            rest.width,
                            (rest.height - used).max(0.0),
                        );
                    }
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
                                for (index, event_line) in state.calendar_events.iter().enumerate()
                                {
                                    let Some(row) = visible_row(rest, row_h, gap, index, offset)
                                    else {
                                        continue;
                                    };
                                    painter.nested_row(canvas, row);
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
            } else {
                let rest = section(canvas, painter, "Today", body, 2.0 * side + pad);
                line_label(
                    canvas,
                    painter,
                    nonempty(&config.date_text, &state.model.date_text),
                    rest,
                    ColorRole::OnSurface,
                );
                if config.calendar_show_events_card {
                    let y = body.y + 2.0 * side + 2.0 * pad;
                    let avail_h = (bottom(body) - y).max(2.0 * side + pad);
                    let mut rest = section(
                        canvas,
                        painter,
                        "Events",
                        rect(body.x, y, body.width, avail_h),
                        avail_h,
                    );
                    if state.calendar_hidden_past_count > 0 {
                        let toggle_h = painter.px(Style::CONTROL_HEIGHT_SM);
                        let toggle_gap = painter.px(Style::SPACE_XS);
                        let toggle_row = rect(rest.x, rest.y, rest.width, toggle_h);
                        painter.nested_row(canvas, toggle_row);
                        let toggle_label = if state.calendar_show_hidden_past {
                            format!("Hide {} past events", state.calendar_hidden_past_count)
                        } else {
                            format!("Show {} past events", state.calendar_hidden_past_count)
                        };
                        line_label(
                            canvas,
                            painter,
                            &toggle_label,
                            inset(toggle_row, pad * 0.75, 0.0),
                            ColorRole::Primary,
                        );
                        canvas.hit(
                            "cc-cal-toggle-past",
                            toggle_row,
                            painter.interaction.state("cc-cal-toggle-past"),
                        );
                        let used = toggle_h + toggle_gap;
                        rest = rect(
                            rest.x,
                            rest.y + used,
                            rest.width,
                            (rest.height - used).max(0.0),
                        );
                    }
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
                                for (index, event_line) in state.calendar_events.iter().enumerate()
                                {
                                    let Some(row) = visible_row(rest, row_h, gap, index, offset)
                                    else {
                                        continue;
                                    };
                                    painter.nested_row(canvas, row);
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
            painter.card_icon(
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
            let mut scroll_metrics = ControlCenterScrollMetrics {
                viewport: rect(body.x, bottom(cond_card), body.width, 0.0),
                extent: 0.0,
                offset: 0.0,
                scale: painter.style.scale(),
            };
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
                let extent = if list_rect.height > 0.0 {
                    rows_extent(row_h, gap, rows.len())
                } else {
                    0.0
                };
                let mut scroll = ScrollState::default();
                scroll.set_extents(list_rect.height, extent);
                scroll.set_offset(state.scroll_offset);
                scroll_metrics.viewport = list_rect;
                scroll_metrics.extent = extent;
                scroll_metrics.offset = scroll.offset();
                painter.scroll(
                    canvas,
                    "weather-scrollbar",
                    list_rect,
                    extent,
                    scroll_metrics.offset,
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
            return Some(scroll_metrics);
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
                let bar_r = if painter.tonal_expressive() {
                    bar_w * 0.5
                } else {
                    bar_w * 0.3
                };
                for (idx, (_, frac)) in state.screen_time_bars.iter().take(count).enumerate() {
                    let h = (chart.height * frac.clamp(0.03, 1.0)).max(2.0);
                    canvas.rect(
                        rect(chart.x + idx as f32 * col_w, bottom(chart) - h, bar_w, h),
                        bar_r,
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
                            painter.nested_row(canvas, row);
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
                            draw_progress(
                                canvas,
                                painter,
                                rect(inner.x, bottom(inner) - track_h, inner.width, track_h),
                                app.fraction,
                                ColorRole::Primary,
                            );
                        }
                    },
                );
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_numeric_controls_fit_and_mirror_in_both_directions() {
        let palette = Palette::dark_default();
        for expressive in [false, true] {
            for rtl in [false, true] {
                for active in [false, true] {
                    let mut style = PanelRenderStyle {
                        font_scale: 2.5,
                        font_family: "DejaVu Sans Mono".to_owned(),
                        ..Default::default()
                    };
                    style.runtime.rtl = rtl;
                    style
                        .runtime
                        .set_corner_radius_scale(if expressive { 1.45 } else { 1.0 });
                    style.runtime.button_borders = !expressive;
                    style.runtime.card_borders = !expressive;
                    style.runtime.popup_borders = !expressive;
                    let config = ControlCenterRenderConfig {
                        width: 600.0,
                        sidebar: SidebarMode::None,
                        style,
                        ..Default::default()
                    };
                    let state = ControlCenterRenderState {
                        timer_active: active,
                        timer_paused: active,
                        timer_total_secs: 86_400,
                        timer_remaining_secs: 86_400,
                        ..Default::default()
                    };
                    let (scene, hits) = render_control_center(&config, &state, &palette);
                    let hit = |id| {
                        hits.iter()
                            .find(|h| h.id == id)
                            .expect("timer control")
                            .rect
                    };
                    let ops = &scene.paint_scene.as_ref().expect("timer painter").ops;
                    let label_in = |target: Rect, caption| {
                        ops.iter().any(|op| {
                            matches!(op, kaze_render::PaintOp::Text { rect, payload, .. }
                                if (rect.y - target.y).abs() < 0.01
                                    && rect.x >= target.x - 0.01
                                    && rect.x + rect.width <= right(target) + 0.01
                                    && payload.text == caption
                            )
                        })
                    };
                    if active {
                        let stop = hit("timer-stop");
                        let toggle = hit("timer-toggle");
                        let add = hit("timer-add:5");
                        assert_eq!(stop.x < toggle.x, rtl);
                        assert_eq!(toggle.x < add.x, rtl);
                        assert!(label_in(add, "+5m"));
                        assert!(ops.iter().any(|op| matches!(op, kaze_render::PaintOp::Text { rect, payload, .. }
                            if (rect.y - stop.y).abs() < 0.01 && payload.text.starts_with("1440:00")
                        )));
                    } else {
                        let dnd = hit("timer-dnd-toggle");
                        let minutes = [
                            ("timer-preset:45", "45m"),
                            ("timer-preset:25", "25m"),
                            ("timer-preset:15", "15m"),
                            ("timer-preset:5", "5m"),
                        ];
                        let mut previous = dnd;
                        for (id, caption) in minutes {
                            let target = hit(id);
                            assert_eq!(previous.x < target.x, rtl);
                            assert!(label_in(target, caption));
                            previous = target;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sidebar_glide_keeps_ink_on_the_painted_selection() {
        let palette = Palette::dark_default();
        for sidebar in [SidebarMode::Compact, SidebarMode::Full] {
            let config = ControlCenterRenderConfig {
                width: 700.0,
                sidebar,
                shadow_enabled: false,
                ..Default::default()
            };
            let render = |active, sidebar_indicator| {
                let mut state = ControlCenterRenderState {
                    sidebar_indicator,
                    ..Default::default()
                };
                state.model.active_tab = active;
                let (scene, hits) = render_control_center(&config, &state, &palette);
                let row = |id| hits.iter().find(|hit| hit.id == id).expect("tab").rect;
                let rows = [row("tab:media"), row("tab:audio")];
                let mut paint = scene.paint_scene.expect("paint");
                paint.width = right(rows[0]).ceil() as u32;
                paint.height = bottom(rows[1]).ceil() as u32;
                (kaze_render::render_paint_scene(&paint).expect("rail"), rows)
            };
            let (media, rows) = render(ControlCenterTab::Media, None);
            let (audio, _) = render(ControlCenterTab::Audio, None);
            let (glide, targets) = render(ControlCenterTab::Audio, Some(2.5));
            assert_eq!(rows, targets);
            for row in rows {
                let mid = (row.y + row.height * 0.5) as u32;
                for x in (row.x + 12.0) as u32..(right(row) - 12.0) as u32 {
                    for y in mid - 9..mid - 3 {
                        assert_eq!(glide.pixel(x, y), audio.pixel(x, y));
                    }
                    for y in mid + 3..mid + 9 {
                        assert_eq!(glide.pixel(x, y), media.pixel(x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn percentage_labels_fit_without_moving_slider_targets() {
        let palette = Palette::dark_default();
        for (width, font_scale) in [(595.0, 1.0), (510.0, 1.25), (320.0, 1.5)] {
            let config = ControlCenterRenderConfig {
                width,
                style: PanelRenderStyle {
                    font_scale,
                    ..Default::default()
                },
                ..Default::default()
            };
            for (tab, id) in [
                (ControlCenterTab::Audio, "slider:volume"),
                (ControlCenterTab::Monitor, "slider:monitor:0"),
            ] {
                let mut target = None;
                for (level, label) in [(0.0, "0%"), (0.65, "65%"), (1.0, "100%")] {
                    let monitors = [
                        MonitorDisplay {
                            brightness: level,
                            controllable: true,
                            ..Default::default()
                        },
                        MonitorDisplay::default(),
                    ];
                    let mut state = ControlCenterRenderState {
                        monitors: &monitors,
                        output_device: Some("Speakers"),
                        input_device: Some("Mic"),
                        ..Default::default()
                    };
                    state.model.active_tab = tab;
                    state.model.volume = level;
                    state.model.mic_volume = 0.42;
                    let (scene, hits) = render_control_center(&config, &state, &palette);
                    let track = hits.iter().find(|hit| hit.id == id).expect("slider").rect;
                    assert_eq!(*target.get_or_insert(track), track);
                    assert!(track.width >= SliderMetrics::default().thumb_size);
                    let ops = &scene.paint_scene.as_ref().expect("control center").ops;
                    assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { rect, payload, .. }
                        if payload.text == label && (rect.x >= right(track) || rect.y + rect.height <= track.y))));
                    if tab == ControlCenterTab::Monitor {
                        assert!(!hits.iter().any(|hit| hit.id == "slider:monitor:1"));
                        assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "N/A")));
                    }
                }
            }
        }
    }

    #[test]
    fn calendar_week_numbers_only_label_populated_rows() {
        let config = ControlCenterRenderConfig {
            calendar_show_week_numbers: true,
            style: PanelRenderStyle {
                font_scale: 1.5,
                ..Default::default()
            },
            ..Default::default()
        };
        for (year, month, weeks) in [
            (2026, 11, &["44", "45", "46", "47", "48", "49"][..]),
            (2026, 12, &["49", "50", "51", "52", "53"][..]),
            (2027, 1, &["53", "1", "2", "3", "4"][..]),
            (2027, 2, &["5", "6", "7", "8"][..]),
        ] {
            let mut state = ControlCenterRenderState {
                calendar_year: year,
                calendar_month: month,
                ..Default::default()
            };
            state.model.active_tab = ControlCenterTab::Calendar;
            let (scene, hits) = render_control_center(&config, &state, &Palette::dark_default());
            let today = hits
                .iter()
                .find(|hit| hit.id == "cc-cal-today")
                .expect("today")
                .rect;
            let ops = &scene.paint_scene.as_ref().expect("calendar").ops;
            assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { rect, payload, .. }
                if payload.text == "Today" && rect.x >= today.x && rect.x + rect.width <= right(today))));
            let labels: Vec<_> = ops
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, payload, .. }
                        if rect.width == 24.0 && rect.height == 30.0 =>
                    {
                        Some(payload.text.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(labels, weeks);
        }
    }
}
