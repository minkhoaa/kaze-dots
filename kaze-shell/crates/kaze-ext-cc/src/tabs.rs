use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ComponentId, ControlState,
    DesignTokens, ForegroundRole, MotionTokens, TypeRole, TRACK,
};
use kaze_core::surface::DesignPaint;
use kaze_core::Spring;
use kaze_core::{
    t, AppState, ClockTime, Color, HitTarget, I18nKey, IconKind, MediaPlayback, NetworkKind,
    PaintCmd, Rect, TextAlign, TextInputState,
};
use kaze_ui::primitives::{self as paint, Button, Content, Control, Input};
use std::sync::OnceLock;

const SIDEBAR_FULL_W: f32 = 144.0;
const SIDEBAR_COMPACT_W: f32 = 48.0;
const SIDEBAR_ROW_H: f32 = 30.0;
const SIDEBAR_ROW_GAP: f32 = 8.0;
const SLIDER_LEFT: f32 = 30.0;
const SLIDER_RIGHT: f32 = 42.0;
const SLIDER_ROW_HEIGHT: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcTab {
    Home,
    Network,
    Bluetooth,
    Audio,
    Sysmon,
    Weather,
    ScreenTime,
    Calendar,
    Notifications,
}

impl CcTab {
    pub const ALL: &'static [(Self, I18nKey, IconKind)] = &[
        (Self::Home, I18nKey::CcHome, IconKind::Sliders),
        (Self::Network, I18nKey::CcNetwork, IconKind::Wifi),
        (
            Self::Bluetooth,
            I18nKey::QuickBluetooth,
            IconKind::Bluetooth,
        ),
        (Self::Audio, I18nKey::CcAudio, IconKind::Volume),
        (Self::Sysmon, I18nKey::CcSysmon, IconKind::Cpu),
        (Self::Weather, I18nKey::CcWeather, IconKind::Weather),
        (Self::ScreenTime, I18nKey::CcScreenTime, IconKind::Clock),
        (Self::Calendar, I18nKey::CcCalendar, IconKind::Calendar),
        (
            Self::Notifications,
            I18nKey::CcNotifications,
            IconKind::Bell,
        ),
    ];

    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "home" | "" => Some(Self::Home),
            "network" | "wifi" | "net" => Some(Self::Network),
            "bluetooth" | "bt" => Some(Self::Bluetooth),
            "audio" | "sound" | "mixer" => Some(Self::Audio),
            "sysmon" | "stats" | "system" => Some(Self::Sysmon),
            "weather" => Some(Self::Weather),
            "screen" | "screentime" | "screen_time" | "screen-time" => Some(Self::ScreenTime),
            "calendar" | "cal" => Some(Self::Calendar),
            "notifications" | "notify" | "notif" => Some(Self::Notifications),
            _ => None,
        }
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Network => "network",
            Self::Bluetooth => "bluetooth",
            Self::Audio => "audio",
            Self::Sysmon => "sysmon",
            Self::Weather => "weather",
            Self::ScreenTime => "screentime",
            Self::Calendar => "calendar",
            Self::Notifications => "notifications",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CcLayout {
    pub width: f32,
    pub sidebar: f32,
    pub inset: f32,
    max_height: u32,
    target_height: u32,
}

impl CcLayout {
    pub fn new(state: &AppState, output: Option<&str>) -> Self {
        let config = &state.config.control_center;
        let width = config.effective_width() as f32;
        let output = output
            .or(state.focused_monitor.as_deref())
            .and_then(|name| state.outputs.get(name))
            .or_else(|| state.outputs.values().next());
        let inset = state.design.geometry.panel_inset.0;
        let mut max_height = u32::MAX;
        let mut available = width;
        if let Some(output) = output {
            let (h_reserved, v_reserved) = match state.primary_bar_edge() {
                Some(bar) if bar.position.is_vertical() => (
                    bar.thickness
                        + bar.margin_edge
                        + kaze_core::design::POPOVER_GAP
                        + kaze_core::design::EDGE_MARGIN,
                    kaze_core::design::EDGE_MARGIN * 2,
                ),
                Some(bar) => (
                    kaze_core::design::EDGE_MARGIN * 2,
                    bar.thickness
                        + bar.margin_edge
                        + kaze_core::design::POPOVER_GAP
                        + kaze_core::design::EDGE_MARGIN,
                ),
                None => (
                    kaze_core::design::EDGE_MARGIN * 2,
                    kaze_core::design::EDGE_MARGIN * 2,
                ),
            };
            if output.width > 0 {
                available = (output.width - h_reserved).max(1) as f32;
            }
            if output.height > 0 {
                max_height = (output.height - v_reserved).max(1) as u32;
            }
        }
        let width = width.min(available);
        let requested = match config.sidebar_mode.trim().to_ascii_lowercase().as_str() {
            "none" => 0.0,
            "compact" => SIDEBAR_COMPACT_W,
            _ => SIDEBAR_FULL_W,
        };
        let limit = (width - 2.0 * inset - 220.0).max(0.0);
        let sidebar = if requested <= limit {
            requested
        } else if SIDEBAR_COMPACT_W <= limit {
            SIDEBAR_COMPACT_W
        } else {
            0.0
        };
        Self {
            width,
            sidebar,
            inset,
            max_height,
            target_height: config.height,
        }
    }

    pub fn panel_height(self, content_height: u32) -> u32 {
        content_height.max(self.target_height).min(self.max_height)
    }

    pub fn content_x(self) -> f32 {
        self.sidebar + self.inset
    }

    pub fn content_width(self) -> f32 {
        (self.width - self.content_x() - self.inset).max(1.0)
    }

    fn slider_control(self, y: f32) -> Control {
        let x = self.content_x() + SLIDER_LEFT;
        let w = (self.width - x - self.inset - SLIDER_RIGHT).max(1.0);
        Control::new(Rect::new(x, y, w, SLIDER_ROW_HEIGHT), BackgroundRole::Panel)
    }

    pub fn slider_bounds(self, tokens: &DesignTokens) -> (f32, f32) {
        let layout = paint::layout_control(tokens, self.slider_control(0.0), ComponentId::Slider);
        (layout.content.x, layout.content.w.max(1.0))
    }
}

#[cfg(test)]
pub fn slider_bounds(state: &AppState) -> (f32, f32) {
    CcLayout::new(state, None).slider_bounds(&state.design)
}

pub struct PaletteTheme<'a> {
    pub design: &'a DesignTokens,
    pub accent_fill: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub secondary: Color,
    pub error: Color,
    pub on_surface: Color,
    pub muted: Color,
    pub surface_container: Color,
    pub tile_r: f32,
    hovered: Option<&'a HitTarget>,
    hover_progress: f32,
}

impl<'a> PaletteTheme<'a> {
    pub fn from_state(
        state: &'a AppState,
        hovered: Option<&'a HitTarget>,
        hover_progress: f32,
    ) -> Self {
        let design = state.design.as_ref();
        let palette = |role, part| design.color(ColorRole::Accent(role, part));
        Self {
            design,
            accent_fill: palette(AccentRole::Accent, AccentPart::Fill),
            primary: palette(AccentRole::Accent, AccentPart::Ink),
            on_primary: palette(AccentRole::Accent, AccentPart::OnFill),
            secondary: palette(AccentRole::Info, AccentPart::Ink),
            error: palette(AccentRole::Danger, AccentPart::Ink),
            on_surface: design.color(ColorRole::Foreground(ForegroundRole::Primary)),
            muted: design.color(ColorRole::Foreground(ForegroundRole::Muted)),
            surface_container: design.color(ColorRole::Background(BackgroundRole::Card)),
            tile_r: design.geometry.card_radius.0,
            hovered,
            hover_progress,
        }
    }

    fn hover(&self, id: &str, rect: Rect, radius: f32, backing: Color) -> Option<PaintCmd> {
        self.hovered
            .filter(|target| {
                self.hover_progress > 0.0
                    && target.id == id
                    && target
                        .rect
                        .contains(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
            })
            .map(|_| paint::hover_feedback(rect, radius, backing, self.hover_progress))
    }

    pub fn hover_frame(&self, commands: &mut Vec<PaintCmd>, id: &str, index: usize) {
        if let Some(PaintCmd::Design(DesignPaint::Frame {
            rect, radii, fill, ..
        })) = commands.get(index)
        {
            let backing = self
                .design
                .color(ColorRole::Background(BackgroundRole::Panel))
                .blend_over(*fill, 1.0);
            if let Some(feedback) = self.hover(id, *rect, radii.tl, backing) {
                commands.insert(index + 1, feedback);
            }
        }
    }
}

pub fn render_sidebar(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    layout: CcLayout,
    panel_height: f32,
    active_tab: CcTab,
    pal: &PaletteTheme<'_>,
    indicator_y: f32,
) {
    let sb_w = layout.sidebar;
    if sb_w <= 0.0 {
        return;
    }
    let compact = sb_w < 70.0;
    let pad_x = (layout.inset * 0.625).round().clamp(8.0, 12.0);
    let pad_y = layout.inset;
    let divider_h = (panel_height - pad_y * 2.0).max(0.0);
    if divider_h > 0.0 {
        paint::draw_hairline(
            commands,
            Rect::new(sb_w, pad_y, 0.0, divider_h),
            true,
            pal.design.color(ColorRole::Border(BorderRole::Divider)),
        );
    }
    let rect = Rect::new(pad_x, indicator_y, sb_w - pad_x * 2.0, SIDEBAR_ROW_H);
    paint::draw_list_row(
        commands,
        pal.design,
        Control::new(rect, BackgroundRole::Panel).with_state(ControlState {
            selected: true,
            ..ControlState::default()
        }),
        Content::default(),
    );
    let mut y = pad_y;
    let btn_h = SIDEBAR_ROW_H;
    for &(tab, label, icon) in CcTab::ALL {
        let selected = tab == active_tab;
        let id = format!("cc:tab:{}", tab.id_str());
        let rect = Rect::new(pad_x, y, sb_w - pad_x * 2.0, btn_h);
        commands.extend(
            pal.hover(
                &id,
                rect,
                pal.design.geometry.control_radius.0,
                pal.design
                    .color(ColorRole::Background(BackgroundRole::Panel)),
            ),
        );
        let fg = if selected {
            pal.primary
        } else {
            pal.on_surface
        };
        let icon_x = if compact {
            rect.x + (rect.w - 16.0) * 0.5
        } else {
            rect.x + kaze_core::design::ACTIVE_PILL_CLEARANCE.0
        };
        paint::draw_icon(
            commands,
            Rect::new(icon_x, y + (btn_h - 16.0) * 0.5, 16.0, 16.0),
            icon,
            fg,
            selected,
            None,
        );
        if !compact {
            let text_x = icon_x + 22.0;
            paint::draw_text(
                commands,
                pal.design,
                Rect::new(text_x, y, (rect.x + rect.w - text_x - 8.0).max(1.0), btn_h),
                t(label),
                fg,
                TypeRole::LabelSm,
                TextAlign::Left,
                1,
            );
        }
        hit_targets.push(HitTarget { rect, id });
        y += btn_h + SIDEBAR_ROW_GAP;
    }
}

pub(crate) struct CcMotion {
    pub tab: Spring,
    pub volume: Spring,
    pub brightness: Spring,
    pub tiles: [Spring; 6],
}

impl Default for CcMotion {
    fn default() -> Self {
        Self {
            tab: MotionTokens::DEFAULT.snappy.spring(12.0, false),
            volume: MotionTokens::DEFAULT.micro.spring(0.0, true),
            brightness: MotionTokens::DEFAULT.micro.spring(0.0, true),
            tiles: [MotionTokens::DEFAULT.micro.spring(0.0, true); 6],
        }
    }
}

impl CcMotion {
    pub fn retarget(&mut self, state: &AppState, tab: CcTab, snap: bool) {
        let tab_y = state.design.geometry.panel_inset.0
            + CcTab::ALL.iter().position(|(t, ..)| *t == tab).unwrap_or(0) as f32
                * (SIDEBAR_ROW_H + SIDEBAR_ROW_GAP);
        let update = |spring: &mut Spring, target| {
            if snap {
                spring.snap(target)
            } else {
                spring.set_target(target)
            }
        };
        update(&mut self.tab, tab_y);
        update(
            &mut self.volume,
            f32::from(state.audio.volume_pct.min(100)) / 100.0,
        );
        update(
            &mut self.brightness,
            f32::from(state.backlight.percentage.min(100)) / 100.0,
        );
        let targets = [
            state.network.connected,
            state.bluetooth.available && state.bluetooth.powered,
            state.dnd,
            state.nightlight_enabled,
            state.caffeine_enabled,
            state.theme_mode == kaze_core::ThemeMode::Light,
        ];
        for (spring, target) in self.tiles.iter_mut().zip(targets) {
            update(spring, f32::from(u8::from(target)));
        }
    }

    pub fn animating(&self) -> bool {
        [&self.tab, &self.volume, &self.brightness]
            .into_iter()
            .chain(self.tiles.iter())
            .any(|s| !s.is_settled())
    }

    pub fn step(&mut self, dt: f32) {
        for spring in [&mut self.tab, &mut self.volume, &mut self.brightness]
            .into_iter()
            .chain(self.tiles.iter_mut())
        {
            spring.step(dt);
        }
    }
}

struct ToggleTile {
    id: &'static str,
    icon: IconKind,
    title: &'static str,
    subtitle: String,
}

fn local_hostname() -> &'static str {
    static HOST: OnceLock<String> = OnceLock::new();
    HOST.get_or_init(|| {
        std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "arch".to_string())
    })
}

fn live_uptime_secs(sysmon_secs: u64) -> u64 {
    if sysmon_secs > 0 {
        return sysmon_secs;
    }
    static UPTIME: OnceLock<(u64, std::time::Instant)> = OnceLock::new();
    let (baseline, sampled_at) = UPTIME.get_or_init(|| {
        let seconds = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .map_or(0, |s| s.max(0.0) as u64);
        (seconds, std::time::Instant::now())
    });
    baseline.saturating_add(sampled_at.elapsed().as_secs())
}

fn format_uptime(secs: u64) -> String {
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;
    if days > 0 {
        format!("up {days}d {}h", hours % 24)
    } else if hours > 0 {
        format!("up {hours}h {}m", mins % 60)
    } else {
        format!("up {}m", mins.max(1))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    pending_power: Option<&str>,
    motion: &CcMotion,
    layout: CcLayout,
    mut y: f32,
) -> f32 {
    let x0 = layout.content_x();
    let inner_w = layout.content_width();
    let gap = pal.design.geometry.item_gap.0.max(8.0);

    let hero_pad = 12.0;
    let hero_h = 56.0;
    let hero_btn = 32.0;
    let hero_btn_gap = 6.0;
    let hero_av = 32.0;
    let hero_rect = Rect::new(x0, y, inner_w, hero_h);
    paint::draw_card(commands, pal.design, hero_rect, pal.tile_r);
    let h_av_rect = Rect::new(
        x0 + hero_pad,
        y + (hero_h - hero_av) * 0.5,
        hero_av,
        hero_av,
    );
    super::draw_account_avatar(commands, state, h_av_rect);
    let display_name = if !state.user_account.real_name.trim().is_empty() {
        state.user_account.real_name.as_str()
    } else if !state.user_account.username.trim().is_empty() {
        state.user_account.username.as_str()
    } else {
        "kaze"
    };
    let user_handle = if state.user_account.username.trim().is_empty() {
        "kaze"
    } else {
        state.user_account.username.as_str()
    };
    let up_str = format_uptime(live_uptime_secs(state.sysmon.uptime_secs));
    let text_x = h_av_rect.x + hero_av + hero_pad;
    let buttons_x = x0 + inner_w - hero_pad - hero_btn * 2.0 - hero_btn_gap;
    let text_w = (buttons_x - text_x - hero_pad).max(25.0);
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(text_x, y + 10.0, text_w, 20.0),
        display_name.to_string(),
        pal.on_surface,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(text_x, y + 30.0, text_w, 16.0),
        format!(
            "{user_handle}@{} | {up_str} | {}",
            local_hostname(),
            state.layout_preset.as_str()
        ),
        pal.muted,
        TypeRole::Micro,
        TextAlign::Left,
        1,
    );
    let actions = [
        ("cc:op:settings", IconKind::Settings),
        ("cc:op:session", IconKind::PowerOff),
    ];
    for (i, (id, kind)) in actions.into_iter().enumerate() {
        let rect = Rect::new(
            buttons_x + i as f32 * (hero_btn + hero_btn_gap),
            y + (hero_h - hero_btn) * 0.5,
            hero_btn,
            hero_btn,
        );
        add_button(commands, hit_targets, pal, rect, id, "", Some(kind), false);
    }
    y += hero_h + gap;
    let wifi_sub = if !state.network.available {
        t(I18nKey::StateUnavailable).to_string()
    } else if state.network.connected {
        match state.network.kind {
            NetworkKind::Wifi if !state.network.ssid.is_empty() => state.network.ssid.clone(),
            NetworkKind::Wifi => format!("{}%", state.network.strength),
            NetworkKind::Ethernet => "Ethernet".to_string(),
            NetworkKind::Disconnected => t(I18nKey::StateOff).to_string(),
        }
    } else {
        t(I18nKey::StateOff).to_string()
    };
    let bt_sub = if !state.bluetooth.available {
        t(I18nKey::StateUnavailable).to_string()
    } else if !state.bluetooth.powered {
        t(I18nKey::StateOff).to_string()
    } else if !state.bluetooth.connected_device.is_empty() {
        state.bluetooth.connected_device.clone()
    } else {
        t(I18nKey::StateOn).to_string()
    };

    let tiles = [
        ToggleTile {
            id: "cc:toggle:wifi",
            icon: if state.network.connected {
                if state.network.kind == NetworkKind::Ethernet {
                    IconKind::Ethernet
                } else {
                    IconKind::Wifi
                }
            } else {
                IconKind::WifiOff
            },
            title: t(I18nKey::QuickWifi),
            subtitle: wifi_sub,
        },
        ToggleTile {
            id: "cc:toggle:bt",
            icon: IconKind::Bluetooth,
            title: t(I18nKey::QuickBluetooth),
            subtitle: bt_sub,
        },
        ToggleTile {
            id: "cc:toggle:dnd",
            icon: if state.dnd {
                IconKind::BellOff
            } else {
                IconKind::Bell
            },
            title: t(I18nKey::QuickDnd),
            subtitle: t(if state.dnd {
                I18nKey::StateOn
            } else {
                I18nKey::StateOff
            })
            .into(),
        },
        ToggleTile {
            id: "cc:toggle:nightlight",
            icon: IconKind::NightLight,
            title: t(I18nKey::QuickNightLight),
            subtitle: if state.nightlight_enabled {
                format!("{}K", state.nightlight_temp_k)
            } else {
                t(I18nKey::StateOff).into()
            },
        },
        ToggleTile {
            id: "cc:toggle:caffeine",
            icon: IconKind::Caffeine,
            title: t(I18nKey::QuickCaffeine),
            subtitle: t(if state.caffeine_enabled {
                I18nKey::StateOn
            } else {
                I18nKey::StateOff
            })
            .into(),
        },
        ToggleTile {
            id: "cc:toggle:theme",
            icon: IconKind::ThemeMode,
            title: t(I18nKey::QuickTheme),
            subtitle: t(if state.theme_mode == kaze_core::ThemeMode::Light {
                I18nKey::StateLight
            } else {
                I18nKey::StateDark
            })
            .into(),
        },
    ];

    let tile_w = (inner_w - gap) * 0.5;
    let tile_h = 48.0;
    for (idx, tile) in tiles.iter().enumerate() {
        let tx = x0 + (idx % 2) as f32 * (tile_w + gap);
        let ty = y + (idx / 2) as f32 * (tile_h + gap);
        let rect = Rect::new(tx, ty, tile_w, tile_h);
        let selected = motion.tiles[idx].value >= 0.5;
        let tint = ControlState {
            selected,
            ..ControlState::default()
        };
        let frame = commands.len();
        paint::draw_tonal_card(
            commands,
            pal.design,
            Control::new(rect, BackgroundRole::Panel).with_state(tint),
            pal.tile_r,
        );
        pal.hover_frame(commands, tile.id, frame);
        let side = 20.0;
        paint::draw_icon(
            commands,
            Rect::new(rect.x + 12.0, rect.y + (rect.h - side) * 0.5, side, side),
            tile.icon,
            if selected {
                pal.primary
            } else {
                pal.on_surface
            },
            selected,
            None,
        );
        let label_x = rect.x + 40.0;
        let label_w = (rect.w - 52.0).max(0.0);
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(label_x, rect.y + 5.0, label_w, 19.0),
            tile.title,
            pal.on_surface,
            TypeRole::LabelMd,
            TextAlign::Left,
            1,
        );
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(label_x, rect.y + 25.0, label_w, 16.0),
            &tile.subtitle,
            pal.muted,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        hit_targets.push(HitTarget {
            rect,
            id: tile.id.into(),
        });
    }
    y += tile_h * 3.0 + gap * 2.0 + 10.0;

    y = push_slider_row(
        commands,
        hit_targets,
        layout,
        y,
        if state.audio.muted || state.audio.volume_pct == 0 {
            IconKind::VolumeMuted
        } else {
            IconKind::Volume
        },
        if state.audio.muted {
            pal.error
        } else {
            pal.on_surface
        },
        Some("cc:mute"),
        "cc:slider:vol",
        state.audio.volume_pct,
        Some(motion.volume.value),
        if state.audio.muted {
            AccentRole::Danger
        } else {
            AccentRole::Accent
        },
        pal,
    );
    if state.backlight.present {
        y = push_slider_row(
            commands,
            hit_targets,
            layout,
            y,
            IconKind::Brightness,
            pal.on_surface,
            None,
            "cc:slider:bright",
            state.backlight.percentage,
            Some(motion.brightness.value),
            AccentRole::Info,
            pal,
        );
    }

    let ops = [
        ("cc:op:layout", IconKind::Layout, t(I18nKey::OpLayout)),
        ("cc:op:display", IconKind::Display, t(I18nKey::OpDisplay)),
        ("cc:op:record", IconKind::Record, t(I18nKey::OpRecord)),
        ("cc:op:settings", IconKind::Settings, t(I18nKey::OpSettings)),
    ];
    let op_gap = gap;
    let op_w = (inner_w - op_gap * 3.0) / 4.0;
    let op_h = 32.0;
    y += 4.0;
    for (idx, (id, icon, text)) in ops.iter().enumerate() {
        let rect = Rect::new(x0 + idx as f32 * (op_w + op_gap), y, op_w, op_h);
        add_button(
            commands,
            hit_targets,
            pal,
            rect,
            id,
            text,
            (op_w > 69.0).then_some(*icon),
            false,
        );
    }
    y += op_h + 10.0;

    if state.media.active {
        let mrect = Rect::new(x0, y, inner_w, 48.0);
        paint::draw_card(commands, pal.design, mrect, pal.tile_r);
        let title = if state.media.title.trim().is_empty() {
            "Media Playing"
        } else {
            state.media.title.as_str()
        };
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, y + 14.0, inner_w - 114.0, 20.0),
            title.to_string(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        let btns = [
            ("cc:media:prev", IconKind::Prev),
            (
                "cc:media:play-pause",
                if state.media.status == MediaPlayback::Playing {
                    IconKind::Pause
                } else {
                    IconKind::Play
                },
            ),
            ("cc:media:next", IconKind::Next),
        ];
        let mut bx = x0 + inner_w - 98.0;
        for (id, icon) in btns {
            let brect = Rect::new(bx, y + 10.0, 28.0, 28.0);
            add_button(commands, hit_targets, pal, brect, id, "", Some(icon), false);
            bx += 30.0;
        }
        y += 56.0;
    }

    y = render_notif_list(commands, hit_targets, state, pal, x0, inner_w, y, 2) + 8.0;

    // Power Bar
    let power_btns = [
        (
            "cc:power:lock",
            "lock",
            IconKind::Lock,
            t(I18nKey::PowerLock),
        ),
        (
            "cc:power:suspend",
            "suspend",
            IconKind::Suspend,
            t(I18nKey::PowerSuspend),
        ),
        (
            "cc:power:reboot",
            "reboot",
            IconKind::Reboot,
            t(I18nKey::PowerReboot),
        ),
        (
            "cc:power:poweroff",
            "poweroff",
            IconKind::PowerOff,
            t(I18nKey::PowerShutdown),
        ),
    ];
    let pw = (inner_w - gap * 3.0) / 4.0;
    let ph = 30.0f32;
    for (idx, (id, key, icon, label)) in power_btns.iter().enumerate() {
        let px = x0 + idx as f32 * (pw + gap);
        let rect = Rect::new(px, y, pw, ph);
        let confirming = pending_power == Some(*key);
        let (variant, text, icon) = if confirming {
            (Button::DangerArmed, t(I18nKey::ConfirmPrompt), None)
        } else {
            (Button::Secondary, *label, Some(*icon))
        };
        let frame = commands.len();
        let button = paint::draw_button(
            commands,
            pal.design,
            Control::new(rect, BackgroundRole::Panel),
            variant,
            Content { text, icon },
        );
        pal.hover_frame(commands, id, frame);
        hit_targets.extend(button.hit_target(*id));
    }
    y + ph
}

#[allow(clippy::too_many_arguments)]
pub fn render_network_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    wifi_prompt_ssid: Option<&str>,
    wifi_input: &TextInputState,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    y = push_action_header(
        commands,
        hit_targets,
        x0,
        inner_w,
        y,
        &format!(
            "Wi-Fi {}",
            if state.network.wifi_enabled {
                "On"
            } else {
                "Off"
            }
        ),
        "Scan",
        "cc:net:scan",
        pal,
    );
    let radio_card = Rect::new(x0, y, inner_w, 34.0);
    paint::draw_card(commands, pal.design, radio_card, pal.tile_r);
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0 + 12.0, y + 7.0, inner_w - 66.0, 20.0),
        "Wi-Fi Adapter",
        pal.on_surface,
        TypeRole::Caption,
        TextAlign::Left,
        1,
    );
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w - 12.0,
        y + 17.0,
        state.network.wifi_enabled,
        "cc:toggle:wifi",
        pal,
    );
    y += 42.0;
    if state.network.connected && state.network.kind == NetworkKind::Wifi {
        y = push_pill_btn(
            commands,
            hit_targets,
            Rect::new(x0, y, inner_w, 28.0),
            "Disconnect Wi-Fi",
            "cc:net:disconnect",
            false,
            pal,
        ) + 8.0;
    }

    if let Some(ssid) = wifi_prompt_ssid {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 18.0),
            format!("Password for {ssid} (Enter to connect):"),
            pal.primary,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        y += 20.0;
        let box_rect = Rect::new(x0, y, inner_w, 36.0);
        let masked = "*".repeat(wifi_input.text.chars().count());
        paint::draw_input(
            commands,
            pal.design,
            Control::new(box_rect, BackgroundRole::Panel).with_state(ControlState {
                keyboard_focus: true,
                ..ControlState::default()
            }),
            Input {
                text: &masked,
                preedit: "",
                cursor_byte: masked.len(),
                selection: None,
                placeholder: "Password",
                password: true,
                error: false,
            },
        );
        y += 44.0;
    }

    for ap in state.network.access_points.iter().take(6) {
        let id = format!("cc:net:ap:{}", ap.ssid);
        let row_rect = Rect::new(x0, y, inner_w, 30.0);
        let frame = commands.len();
        paint::draw_list_row(
            commands,
            pal.design,
            Control::new(row_rect, BackgroundRole::Panel).with_state(ControlState {
                selected: ap.active,
                ..ControlState::default()
            }),
            Content::default(),
        );
        pal.hover_frame(commands, &id, frame);
        let lead_x = kaze_core::design::ACTIVE_PILL_CLEARANCE.0;
        let label_x = if ap.secured {
            paint::draw_icon(
                commands,
                Rect::new(x0 + lead_x, y + 8.0, 14.0, 14.0),
                IconKind::Lock,
                pal.muted,
                false,
                None,
            );
            lead_x + 20.0
        } else {
            lead_x
        };
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + label_x, y + 6.0, inner_w - 78.0 - label_x, 18.0),
            format!("{} ({}%)", ap.ssid, ap.strength),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        if ap.saved {
            let frect = Rect::new(x0 + inner_w - 72.0, y + 4.0, 64.0, 22.0);
            push_pill_btn(
                commands,
                hit_targets,
                frect,
                "Forget",
                &format!("cc:net:forget:{}", ap.ssid),
                false,
                pal,
            );
        }
        hit_targets.push(HitTarget { rect: row_rect, id });
        y += 38.0;
    }

    if !state.network.vpns.is_empty() {
        y += 6.0;
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 16.0),
            "VPN PROFILES",
            pal.muted,
            TypeRole::Micro,
            TextAlign::Left,
            1,
        );
        y += 18.0;
        for vpn in state.network.vpns.iter().take(4) {
            y = push_pill_btn(
                commands,
                hit_targets,
                Rect::new(x0, y, inner_w, 28.0),
                &format!(
                    "{} ({}) - {}",
                    vpn.name,
                    vpn.kind,
                    if vpn.active { "Connected" } else { "Off" }
                ),
                &format!("cc:net:vpn:{}", vpn.uuid),
                vpn.active,
                pal,
            ) + 4.0;
        }
    }
    y
}

pub fn render_bluetooth_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w - 50.0, 22.0),
        format!(
            "Bluetooth - {}",
            if state.bluetooth.discovering {
                "Scanning..."
            } else if state.bluetooth.powered {
                "On"
            } else {
                "Off"
            }
        ),
        pal.on_surface,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w,
        y + 11.0,
        state.bluetooth.powered,
        "cc:toggle:bt",
        pal,
    );
    y += 30.0;
    if state.bluetooth.devices.is_empty() {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 24.0),
            "No Bluetooth devices discovered",
            pal.muted,
            TypeRole::Caption,
            TextAlign::Center,
            1,
        );
        return y + 24.0;
    }
    for (idx, dev) in state.bluetooth.devices.iter().take(6).enumerate() {
        let r = Rect::new(x0, y, inner_w, 34.0);
        paint::draw_list_row(
            commands,
            pal.design,
            Control::new(r, BackgroundRole::Panel).with_state(ControlState {
                selected: dev.connected,
                ..ControlState::default()
            }),
            Content::default(),
        );
        let bat = dev
            .battery_pct
            .map_or_else(String::new, |p| format!(" / {p}%"));
        let title = if dev.name.is_empty() {
            dev.address.clone()
        } else {
            dev.name.clone()
        };
        let lead_x = kaze_core::design::ACTIVE_PILL_CLEARANCE.0;
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + lead_x, y + 7.0, inner_w - 132.0 - lead_x, 20.0),
            format!("{title}{bat}"),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        let act_label = if dev.connected {
            "Disc"
        } else if dev.paired {
            "Conn"
        } else {
            "Pair"
        };
        let act_id = if dev.connected || dev.paired {
            format!("cc:bt:conn:{idx}")
        } else {
            format!("cc:bt:pair:{idx}")
        };
        push_pill_btn(
            commands,
            hit_targets,
            Rect::new(x0 + inner_w - 124.0, y + 5.0, 56.0, 24.0),
            act_label,
            &act_id,
            dev.connected,
            pal,
        );
        push_pill_btn(
            commands,
            hit_targets,
            Rect::new(x0 + inner_w - 62.0, y + 5.0, 54.0, 24.0),
            "Forget",
            &format!("cc:bt:remove:{idx}"),
            false,
            pal,
        );
        y += 38.0;
    }
    y - 4.0
}

#[allow(clippy::too_many_arguments)]
pub fn render_audio_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    layout: CcLayout,
    volume: f32,
    mut y: f32,
) -> f32 {
    let x0 = layout.content_x();
    let inner_w = layout.content_width();
    y = push_slider_row(
        commands,
        hit_targets,
        layout,
        y,
        if state.audio.muted {
            IconKind::VolumeMuted
        } else {
            IconKind::Volume
        },
        if state.audio.muted {
            pal.error
        } else {
            pal.on_surface
        },
        Some("cc:mute"),
        "cc:slider:vol",
        state.audio.volume_pct,
        Some(volume),
        if state.audio.muted {
            AccentRole::Danger
        } else {
            AccentRole::Accent
        },
        pal,
    );

    // Output Device Card
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w, 16.0),
        "OUTPUT DEVICES",
        pal.muted,
        TypeRole::Micro,
        TextAlign::Left,
        1,
    );
    y += 18.0;
    if state.audio.sinks.is_empty() {
        let label = if state.audio.sink_name.trim().is_empty() {
            "Default Output"
        } else {
            state.audio.sink_name.as_str()
        };
        let card = Rect::new(x0, y, inner_w, 34.0);
        paint::draw_card(commands, pal.design, card, pal.tile_r);
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, y + 7.0, inner_w - 24.0, 20.0),
            label.to_string(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        y += 42.0;
    } else {
        for (idx, sink) in state.audio.sinks.iter().take(4).enumerate() {
            let label = if sink.description.trim().is_empty() {
                sink.name.as_str()
            } else {
                sink.description.as_str()
            };
            y = push_pill_btn(
                commands,
                hit_targets,
                Rect::new(x0, y, inner_w, 26.0),
                label,
                &format!("cc:audio:sink:{idx}"),
                sink.is_default,
                pal,
            ) + 4.0;
        }
        y += 2.0;
    }

    // Input Device Card
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w - 70.0, 16.0),
        "INPUT DEVICES",
        pal.muted,
        TypeRole::Micro,
        TextAlign::Left,
        1,
    );
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w,
        y + 8.0,
        !state.audio.mic_muted,
        "cc:audio:mic_mute",
        pal,
    );
    y += 20.0;
    if state.audio.sources.is_empty() {
        let label = if state.audio.source_name.trim().is_empty() {
            "Default Input"
        } else {
            state.audio.source_name.as_str()
        };
        let card = Rect::new(x0, y, inner_w, 34.0);
        paint::draw_card(commands, pal.design, card, pal.tile_r);
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, y + 7.0, inner_w - 24.0, 20.0),
            label.to_string(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        y += 42.0;
    } else {
        for (idx, src) in state.audio.sources.iter().take(4).enumerate() {
            let label = if src.description.trim().is_empty() {
                src.name.as_str()
            } else {
                src.description.as_str()
            };
            y = push_pill_btn(
                commands,
                hit_targets,
                Rect::new(x0, y, inner_w, 26.0),
                label,
                &format!("cc:audio:source:{idx}"),
                src.is_default,
                pal,
            ) + 4.0;
        }
        y += 2.0;
    }
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w, 16.0),
        "APP STREAMS (PipeWire Mixer)",
        pal.muted,
        TypeRole::Micro,
        TextAlign::Left,
        1,
    );
    y += 20.0;
    if state.audio.streams.is_empty() {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 24.0),
            "No active playback streams",
            pal.muted,
            TypeRole::Caption,
            TextAlign::Center,
            1,
        );
        return y + 24.0;
    }
    for stream in state.audio.streams.iter().take(6) {
        let name = if stream.app_name.is_empty() {
            stream.media_name.as_str()
        } else {
            stream.app_name.as_str()
        };
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 16.0),
            name.to_string(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        y += 16.0;
        y = push_slider_row(
            commands,
            hit_targets,
            layout,
            y,
            if stream.muted {
                IconKind::VolumeMuted
            } else {
                IconKind::Volume
            },
            if stream.muted {
                pal.error
            } else {
                pal.on_surface
            },
            Some(&format!("cc:audio:stream_mute:{}", stream.index)),
            &format!("cc:slider:stream:{}", stream.index),
            stream.volume_pct,
            None,
            if stream.muted {
                AccentRole::Danger
            } else {
                AccentRole::Info
            },
            pal,
        );
    }
    y
}

pub fn render_sysmon_tab(
    commands: &mut Vec<PaintCmd>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    let sm = &state.sysmon;
    let ram_pct = (sm.ram_used_mib * 100)
        .checked_div(sm.ram_total_mib)
        .unwrap_or(0)
        .min(100) as f32;
    let swap_pct = (sm.swap_used_mib * 100)
        .checked_div(sm.swap_total_mib)
        .unwrap_or(0)
        .min(100) as f32;
    let rx_kb = sm.net_rx_bps / 1024;
    let tx_kb = sm.net_tx_bps / 1024;
    let net_pct = ((rx_kb + tx_kb).min(1024) as f32 / 10.24).clamp(0.0, 100.0);
    let rows = [
        (
            "CPU",
            format!("{:.1}%", sm.cpu_pct),
            sm.cpu_pct,
            pal.primary,
        ),
        (
            "RAM",
            format!("{}/{} MiB", sm.ram_used_mib, sm.ram_total_mib),
            ram_pct,
            pal.secondary,
        ),
        (
            "Swap",
            format!("{}/{} MiB", sm.swap_used_mib, sm.swap_total_mib),
            swap_pct,
            pal.secondary,
        ),
        ("Net", format!("{rx_kb}/{tx_kb} KB/s"), net_pct, pal.primary),
    ];
    let card_w = (inner_w - 8.0) * 0.5;
    for (i, (label, value, percent, ink)) in rows.into_iter().enumerate() {
        let x = x0 + (i % 2) as f32 * (card_w + 8.0);
        let top = y + (i / 2) as f32 * 74.0;
        let rect = Rect::new(x, top, card_w, 66.0);
        paint::draw_card(commands, pal.design, rect, pal.tile_r);
        paint::draw_gauge(
            commands,
            pal.design,
            Rect::new(x + 12.0, top + 17.0, 32.0, 32.0),
            percent / 100.0,
            ink,
        );
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x + 48.0, top + 12.0, card_w - 60.0, 22.0),
            label,
            pal.on_surface,
            TypeRole::LabelMd,
            TextAlign::Left,
            1,
        );
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x + 48.0, top + 34.0, card_w - 60.0, 18.0),
            value,
            pal.muted,
            TypeRole::MonoTabular,
            TextAlign::Left,
            1,
        );
    }
    y += 148.0;
    let info_lines = [
        format!(
            "Temp: {}   RX {rx_kb} KB/s  TX {tx_kb} KB/s",
            sm.temp_c
                .map_or_else(|| "--".into(), |t| format!("{t:.0} C"))
        ),
        format!("OS: {} ({})", sm.distro, sm.kernel),
        format!("CPU: {}", sm.cpu_model),
        format!("Uptime: {}m", sm.uptime_secs / 60),
    ];
    let info_card = Rect::new(x0, y, inner_w, 84.0);
    paint::draw_card(commands, pal.design, info_card, pal.tile_r);
    let mut iy = y + 10.0;
    for line in info_lines {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, iy, inner_w - 24.0, 16.0),
            line,
            pal.muted,
            TypeRole::MonoTabular,
            TextAlign::Left,
            1,
        );
        iy += 16.0;
    }
    y + 84.0
}

pub fn render_weather_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    let w = &state.weather;
    y = push_action_header(
        commands,
        hit_targets,
        x0,
        inner_w,
        y,
        if w.location_name.is_empty() {
            &state.config.weather.city
        } else {
            &w.location_name
        },
        "Refresh",
        "cc:weather:refresh",
        pal,
    );
    if !w.available {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 28.0),
            if w.offline_blocked {
                "Offline mode is on; weather updates are disabled".into()
            } else {
                w.error
                    .clone()
                    .unwrap_or_else(|| "Weather data unavailable".into())
            },
            pal.muted,
            TypeRole::Caption,
            TextAlign::Center,
            1,
        );
        return y + 28.0;
    }
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w, 26.0),
        format!(
            "{:.1} C  |  {}  {}",
            w.temp_c,
            w.condition,
            if w.stale { "(cached)" } else { "" }
        ),
        pal.on_surface,
        TypeRole::MonoTabular,
        TextAlign::Left,
        1,
    );
    y += 28.0;
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w, 16.0),
        format!(
            "Feels {:.1} C | Humidity {}% | Wind {:.1} km/h",
            w.feels_like_c, w.humidity_pct, w.wind_kph
        ),
        pal.muted,
        TypeRole::MonoTabular,
        TextAlign::Left,
        1,
    );
    y += 22.0;
    for day in w.daily.iter().take(5) {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 16.0),
            format!(
                "{}   {:.0} / {:.0} C   {}",
                day.date_label, day.min_c, day.max_c, day.condition
            ),
            pal.on_surface,
            TypeRole::MonoTabular,
            TextAlign::Left,
            1,
        );
        y += 18.0;
    }
    y
}

pub fn render_screentime_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    let st = &state.screentime;
    let mins = st.today_total_secs / 60;
    y = push_action_header(
        commands,
        hit_targets,
        x0,
        inner_w,
        y,
        &format!("Today: {}h {:02}m", mins / 60, mins % 60),
        "Reset",
        "cc:screentime:reset",
        pal,
    );
    let max_s = st
        .top_apps_today
        .iter()
        .map(|a| a.seconds)
        .max()
        .unwrap_or(1)
        .max(1);
    for app in st.top_apps_today.iter().take(6) {
        let m = app.seconds / 60;
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 18.0),
            format!("{} - {}m {:02}s", app.app_id, m, app.seconds % 60),
            pal.on_surface,
            TypeRole::MonoTabular,
            TextAlign::Left,
            1,
        );
        y += 20.0;
        paint::draw_progress(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, TRACK.0),
            app.seconds as f32 / max_s as f32,
            AccentRole::Accent,
        );
        y += 10.0;
    }
    y
}

fn is_leap_year(y: i32) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Howard Hinnant `days_from_civil`; returns `0 = Monday ..= 6 = Sunday`.
fn weekday_mon0(mut y: i32, m: u32, d: u32) -> usize {
    if m <= 2 {
        y -= 1;
    }
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m_adj = if m > 2 { m - 3 } else { m + 9 } as i32;
    let doy = (153 * m_adj + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    // 1970-01-01 (days = 0) was Thursday (index 3 when Mon = 0).
    (days + 3).rem_euclid(7) as usize
}

pub fn render_calendar_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    month_offset: i32,
    bounds: Rect,
) -> f32 {
    let (x0, inner_w, mut y) = (bounds.x, bounds.w, bounds.y);
    let (cur_y, cur_m, cur_d) = ClockTime::local_ymd();
    let total_m = cur_y * 12 + (cur_m as i32 - 1) + month_offset;
    let year = total_m.div_euclid(12);
    let month = total_m.rem_euclid(12) as u32 + 1;
    let month_days = days_in_month(year, month);
    let first_wd = weekday_mon0(year, month, 1);
    let num_rows = (first_wd + month_days as usize).div_ceil(7).max(5);

    let grid_card_h = 40.0 + 18.0 + num_rows as f32 * 22.0 + 12.0;
    let grid_card = Rect::new(x0, y, inner_w, grid_card_h);
    paint::draw_card(commands, pal.design, grid_card, pal.tile_r);

    let prev_rect = Rect::new(x0 + 10.0, y + 10.0, 28.0, 24.0);
    let next_rect = Rect::new(x0 + inner_w - 38.0, y + 10.0, 28.0, 24.0);
    let title_rect = Rect::new(x0 + 42.0, y + 10.0, inner_w - 84.0, 24.0);
    for (r, txt, id) in [
        (prev_rect, "<", "cc:cal:prev"),
        (next_rect, ">", "cc:cal:next"),
    ] {
        add_button(commands, hit_targets, pal, r, id, txt, None, false);
    }
    let months = [
        I18nKey::CalendarJanuary,
        I18nKey::CalendarFebruary,
        I18nKey::CalendarMarch,
        I18nKey::CalendarApril,
        I18nKey::CalendarMay,
        I18nKey::CalendarJune,
        I18nKey::CalendarJuly,
        I18nKey::CalendarAugust,
        I18nKey::CalendarSeptember,
        I18nKey::CalendarOctober,
        I18nKey::CalendarNovember,
        I18nKey::CalendarDecember,
    ];
    let month_title = format!("{} {year}", t(months[(month - 1) as usize]));
    commands.extend(pal.hover(
        "cc:cal:today",
        title_rect,
        pal.design.geometry.control_radius.0,
        pal.surface_container,
    ));
    paint::draw_text(
        commands,
        pal.design,
        title_rect,
        month_title,
        pal.primary,
        TypeRole::LabelMd,
        TextAlign::Center,
        1,
    );
    hit_targets.push(HitTarget {
        rect: title_rect,
        id: "cc:cal:today".into(),
    });

    let col_w = (inner_w - 20.0) / 7.0;
    let grid_x0 = x0 + 10.0;
    let dow_y = y + 40.0;
    let weekdays = [
        I18nKey::CalendarMonday,
        I18nKey::CalendarTuesday,
        I18nKey::CalendarWednesday,
        I18nKey::CalendarThursday,
        I18nKey::CalendarFriday,
        I18nKey::CalendarSaturday,
        I18nKey::CalendarSunday,
    ];
    for (ci, key) in weekdays.into_iter().enumerate() {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(grid_x0 + ci as f32 * col_w, dow_y, col_w, 16.0),
            t(key),
            if ci >= 5 { pal.primary } else { pal.muted },
            TypeRole::Micro,
            TextAlign::Center,
            1,
        );
    }

    let cells_y0 = dow_y + 18.0;
    for day in 1..=month_days {
        let cell_idx = first_wd + (day as usize - 1);
        let col = cell_idx % 7;
        let row = cell_idx / 7;
        let cx = grid_x0 + col as f32 * col_w;
        let cy = cells_y0 + row as f32 * 22.0;
        let is_today = year == cur_y && month == cur_m && day == cur_d;
        let cell_rect = Rect::new(cx, cy, col_w, 20.0);
        if is_today {
            let pill_w = col_w.min(26.0);
            paint::fill_rect(
                commands,
                Rect::new(cx + (col_w - pill_w) * 0.5, cy + 1.0, pill_w, 18.0),
                (9.0_f32).min(pal.tile_r),
                pal.accent_fill,
            );
        }
        paint::draw_text(
            commands,
            pal.design,
            cell_rect,
            format!("{day}"),
            if is_today {
                pal.on_primary
            } else if col >= 5 {
                pal.muted
            } else {
                pal.on_surface
            },
            TypeRole::MonoTabular,
            TextAlign::Center,
            1,
        );
    }
    y += grid_card_h + 10.0;

    y = push_action_header(
        commands,
        hit_targets,
        x0,
        inner_w,
        y,
        &format!("Agenda ({} events)", state.calendar.events.len()),
        "Sync",
        "cc:cal:sync",
        pal,
    );
    if state.calendar.events.is_empty() {
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0, y, inner_w, 26.0),
            "No upcoming calendar events",
            pal.muted,
            TypeRole::Caption,
            TextAlign::Center,
            1,
        );
        return y + 26.0;
    }
    for ev in state.calendar.events.iter().take(6) {
        let card = Rect::new(x0, y, inner_w, 34.0);
        paint::draw_card(commands, pal.design, card, pal.tile_r);
        paint::fill_rect(
            commands,
            Rect::new(x0 + 8.0, y + 8.0, 3.0, 18.0),
            (1.5_f32).min(pal.tile_r),
            pal.accent_fill,
        );
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 18.0, y + 7.0, inner_w - 28.0, 20.0),
            ev.title.clone(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        y += 40.0;
    }
    y - 4.0
}

#[allow(clippy::too_many_arguments)]
pub fn render_notif_list(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme<'_>,
    x0: f32,
    inner_w: f32,
    mut y: f32,
    limit: usize,
) -> f32 {
    let hist_count = state.notification_history.len();
    let has_clear = hist_count > 0 || state.unread_notifications > 0;
    let dnd_x_right = if has_clear {
        x0 + inner_w - 78.0
    } else {
        x0 + inner_w
    };
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, (dnd_x_right - x0 - 76.0).max(80.0), 18.0),
        format!(
            "{} ({hist_count})",
            t(I18nKey::NotificationsHeader).to_uppercase()
        ),
        pal.muted,
        TypeRole::Micro,
        TextAlign::Left,
        1,
    );
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(dnd_x_right - 72.0, y, 30.0, 18.0),
        "DND",
        if state.dnd { pal.primary } else { pal.muted },
        TypeRole::Micro,
        TextAlign::Right,
        1,
    );
    push_toggle_switch(
        commands,
        hit_targets,
        dnd_x_right,
        y + 9.0,
        state.dnd,
        "cc:toggle:dnd",
        pal,
    );
    if has_clear {
        let clear_rect = Rect::new(x0 + inner_w - 76.0, y - 3.0, 76.0, 24.0);
        push_pill_btn(
            commands,
            hit_targets,
            clear_rect,
            t(I18nKey::NotificationsClearAll),
            "cc:notif:clear",
            false,
            pal,
        );
    }
    y += 26.0;

    if state.notification_history.is_empty() {
        let empty_rect = Rect::new(x0, y, inner_w, 34.0);
        paint::draw_card(commands, pal.design, empty_rect, pal.tile_r);
        paint::draw_text(
            commands,
            pal.design,
            empty_rect,
            t(I18nKey::NotificationsEmpty).to_string(),
            pal.muted,
            TypeRole::Caption,
            TextAlign::Center,
            1,
        );
        return y + 34.0;
    }

    for item in state.notification_history.iter().take(limit) {
        let nrect = Rect::new(x0, y, inner_w, 44.0);
        paint::draw_card(commands, pal.design, nrect, pal.tile_r);
        let title = if item.summary.trim().is_empty() {
            item.app_name.as_str()
        } else {
            item.summary.as_str()
        };
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, y + 5.0, inner_w - 46.0, 18.0),
            title.to_string(),
            pal.on_surface,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
        paint::draw_text(
            commands,
            pal.design,
            Rect::new(x0 + 12.0, y + 23.0, inner_w - 46.0, 16.0),
            item.body.trim().to_string(),
            pal.muted,
            TypeRole::Micro,
            TextAlign::Left,
            1,
        );
        let x_rect = Rect::new(x0 + inner_w - 32.0, y + 11.0, 22.0, 22.0);
        let id = format!("cc:notif:dismiss:{}", item.id);
        commands.extend(
            pal.hover(
                &id,
                x_rect,
                pal.design
                    .components
                    .metrics(ComponentId::CompactIconButton)
                    .radius
                    .0,
                pal.surface_container,
            ),
        );
        paint::draw_icon(
            commands,
            Rect::new(x_rect.x + 6.0, x_rect.y + 6.0, 10.0, 10.0),
            IconKind::Close,
            pal.muted,
            false,
            None,
        );
        hit_targets.push(HitTarget { rect: x_rect, id });
        y += 50.0;
    }
    y - 4.0
}

#[allow(clippy::too_many_arguments)]
fn push_slider_row(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    layout: CcLayout,
    y: f32,
    icon: IconKind,
    icon_color: Color,
    icon_target: Option<&str>,
    slider_target: &str,
    pct: u8,
    value: Option<f32>,
    accent: AccentRole,
    pal: &PaletteTheme<'_>,
) -> f32 {
    let x0 = layout.content_x();
    let icon_btn = Rect::new(x0, y + 2.0, 26.0, 26.0);
    let icon_frame = commands.len();
    paint::draw_card(
        commands,
        pal.design,
        icon_btn,
        pal.design
            .components
            .metrics(ComponentId::CompactIconButton)
            .radius
            .0,
    );
    if let Some(id) = icon_target {
        pal.hover_frame(commands, id, icon_frame);
    }
    paint::draw_icon(
        commands,
        Rect::new(icon_btn.x + 6.0, icon_btn.y + 6.0, 14.0, 14.0),
        icon,
        icon_color,
        false,
        Some(pct),
    );
    if let Some(tid) = icon_target {
        hit_targets.push(HitTarget {
            rect: icon_btn,
            id: tid.to_string(),
        });
    }

    let clamped = pct.min(100);
    let ratio = value.unwrap_or(f32::from(clamped) / 100.0);
    let control = layout.slider_control(y);
    let track_frame = commands.len();
    let slider = paint::draw_slider_with_accent(commands, pal.design, control, ratio, accent);
    pal.hover_frame(commands, slider_target, track_frame);
    hit_targets.extend(slider.hit_target(slider_target));
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(
            control.rect.x + control.rect.w,
            y,
            SLIDER_RIGHT,
            SLIDER_ROW_HEIGHT,
        ),
        format!("{clamped}%"),
        pal.on_surface,
        TypeRole::MonoTabular,
        TextAlign::Right,
        1,
    );
    y + SLIDER_ROW_HEIGHT + 4.0
}

#[allow(clippy::too_many_arguments)]
fn push_action_header(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    x0: f32,
    inner_w: f32,
    y: f32,
    title: &str,
    btn_label: &str,
    btn_id: &str,
    pal: &PaletteTheme<'_>,
) -> f32 {
    paint::draw_text(
        commands,
        pal.design,
        Rect::new(x0, y, inner_w - 72.0, 22.0),
        title.to_string(),
        pal.on_surface,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
    push_pill_btn(
        commands,
        hit_targets,
        Rect::new(x0 + inner_w - 66.0, y, 66.0, 22.0),
        btn_label,
        btn_id,
        false,
        pal,
    );
    y + 28.0
}

fn push_pill_btn(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    rect: Rect,
    label: &str,
    id: &str,
    active: bool,
    pal: &PaletteTheme<'_>,
) -> f32 {
    add_button(commands, hit_targets, pal, rect, id, label, None, active);
    rect.y + rect.h
}

fn push_toggle_switch(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    x_right: f32,
    center_y: f32,
    active: bool,
    id: &str,
    pal: &PaletteTheme<'_>,
) {
    let rect = Rect::new(x_right - 38.0, center_y - 11.0, 38.0, 22.0);
    let frame = commands.len();
    let layout = paint::draw_toggle(
        commands,
        pal.design,
        Control::new(rect, BackgroundRole::Panel),
        active,
    );
    pal.hover_frame(commands, id, frame);
    hit_targets.extend(layout.hit_target(id));
}

#[allow(clippy::too_many_arguments)]
fn add_button(
    commands: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    pal: &PaletteTheme<'_>,
    rect: Rect,
    id: &str,
    label: &str,
    icon: Option<IconKind>,
    active: bool,
) {
    let variant = if label.is_empty() {
        Button::CompactIcon
    } else if active {
        Button::Primary
    } else {
        Button::Secondary
    };
    let frame = commands.len();
    let layout = paint::draw_button(
        commands,
        pal.design,
        Control::new(rect, BackgroundRole::Panel).with_state(ControlState {
            selected: active,
            ..ControlState::default()
        }),
        variant,
        Content { text: label, icon },
    );
    pal.hover_frame(commands, id, frame);
    hits.extend(layout.hit_target(id));
}
