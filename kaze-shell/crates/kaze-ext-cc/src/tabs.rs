use kaze_core::{
    t, AppState, ClockTime, Color, HitTarget, I18nKey, IconKind, MediaPlayback, NetworkKind,
    PaintCmd, Rect, TextAlign, TextInputState,
};
use kaze_core::{
    ui::{self, Control, M3Theme, Segment, Tile, TonalLevel},
    CornerRadii, FontWeight, Spring,
};
use std::sync::OnceLock;

pub const SIDEBAR_FULL_W: f32 = 104.0;
pub const SIDEBAR_COMPACT_W: f32 = 46.0;
pub const SLIDER_TRACK_OFFSET: f32 = 36.0;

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

pub fn sidebar_width(state: &AppState) -> f32 {
    match state
        .config
        .control_center
        .sidebar_mode
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "none" => 0.0,
        "compact" => SIDEBAR_COMPACT_W,
        _ => SIDEBAR_FULL_W,
    }
}

pub fn surface_width(state: &AppState) -> f32 {
    state.config.control_center.width.clamp(368, 900) as f32
}

pub fn slider_bounds(state: &AppState) -> (f32, f32) {
    let sb = sidebar_width(state);
    let total_w = surface_width(state);
    let pad = 14.0f32;
    let content_x = sb + pad;
    let track_x = content_x + SLIDER_TRACK_OFFSET;
    let track_w = (total_w - track_x - pad - 42.0).max(80.0);
    (track_x, track_w)
}

pub struct PaletteTheme {
    pub primary: Color,
    pub on_primary: Color,
    pub secondary: Color,
    pub error: Color,
    pub on_error: Color,
    pub on_surface: Color,
    pub muted: Color,
    pub surface_container: Color,
    pub surface_variant: Color,
    pub outline_variant: Color,
    pub tile_r: f32,
}

impl PaletteTheme {
    pub fn from_state(state: &AppState) -> Self {
        let colors = state.palette.for_mode(state.theme_mode);
        Self {
            primary: colors.primary_color(),
            on_primary: colors.on_primary_color(),
            secondary: colors.secondary_color(),
            error: colors.error_color(),
            on_error: colors.color(&colors.on_error, Color::rgba(0xff, 0xff, 0xff, 0xff)),
            on_surface: colors.on_surface_color(),
            muted: colors.on_surface_variant_color(),
            surface_container: colors.surface_container_color(),
            surface_variant: colors.surface_container_highest_color(),
            outline_variant: colors.outline_variant_color(),
            tile_r: 16.0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_sidebar(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    active_tab: CcTab,
    pal: &PaletteTheme,
    total_h: f32,
    indicator_y: f32,
    panel_radius: f32,
) -> f32 {
    let sb_w = sidebar_width(state);
    if sb_w <= 0.0 {
        return 0.0;
    }
    let compact = sb_w < 70.0;
    commands.push(PaintCmd::RoundedRectEx {
        rect: Rect::new(0.0, 0.0, sb_w, total_h),
        radii: CornerRadii {
            tl: panel_radius,
            bl: panel_radius,
            ..CornerRadii::default()
        },
        fill: Some(pal.surface_container.with_opacity(0.65)),
        stroke: None,
        stroke_width: 0.0,
    });
    let colors = state.palette.for_mode(state.theme_mode);
    commands.push(PaintCmd::RoundedRect {
        rect: Rect::new(8.0, indicator_y, sb_w - 16.0, 30.0),
        radius: 15.0,
        fill: Some(colors.primary_container_color()),
        stroke: None,
        stroke_width: 0.0,
    });
    let mut y = 12.0;
    let btn_h = 30.0;
    for &(tab, label, icon) in CcTab::ALL {
        let is_sel = tab == active_tab;
        let rect = Rect::new(8.0, y, sb_w - 16.0, btn_h);
        let fg = if is_sel {
            colors.on_primary_container_color()
        } else {
            pal.on_surface
        };
        let icon_x = if compact {
            rect.x + (rect.w - 15.0) * 0.5
        } else {
            rect.x + 8.0
        };
        commands.push(PaintCmd::Icon {
            rect: Rect::new(icon_x, y + 7.5, 15.0, 15.0),
            kind: icon,
            color: fg,
            stroke_width: 1.5,
            level: None,
        });
        if !compact {
            commands.push(PaintCmd::UiText {
                rect: Rect::new(rect.x + 28.0, y, rect.w - 32.0, btn_h),
                text: t(label).into(),
                color: fg,
                size: 11.0,
                weight: if is_sel {
                    FontWeight::Bold
                } else {
                    FontWeight::Regular
                },
                align: TextAlign::Left,
                max_lines: 1,
                ellipsize: true,
                mono: false,
            });
        }
        hit_targets.push(HitTarget {
            rect,
            id: format!("cc:tab:{}", tab.id_str()),
        });
        y += btn_h + 4.0;
    }
    sb_w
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
            tab: Spring::expressive_fast(12.0),
            volume: Spring::effects_fast(0.0),
            brightness: Spring::effects_fast(0.0),
            tiles: [Spring::effects_fast(0.0); 6],
        }
    }
}

impl CcMotion {
    pub fn retarget(&mut self, state: &AppState, tab: CcTab, snap: bool) {
        let tab_y =
            12.0 + CcTab::ALL.iter().position(|(t, ..)| *t == tab).unwrap_or(0) as f32 * 34.0;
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
    pal: &PaletteTheme,
    pending_power: Option<&str>,
    motion: &CcMotion,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    let gap = 8.0f32;
    let theme = M3Theme::from_state(state);

    // Lightweight User + Uptime + Host hero card
    let hero_rect = Rect::new(x0, y, inner_w, 44.0);
    ui::tonal_card(commands, hero_rect, 16.0, TonalLevel::Container, 0.0, theme);
    let h_av_rect = Rect::new(x0 + 10.0, y + 8.0, 28.0, 28.0);
    if let Some((aw, ah, pixels)) = &state.user_account.avatar {
        commands.push(PaintCmd::ClipPush {
            rect: h_av_rect,
            radii: CornerRadii::uniform(14.0),
        });
        commands.push(PaintCmd::Image {
            rect: h_av_rect,
            width: *aw,
            height: *ah,
            rgba_premul: pixels.clone(),
        });
        commands.push(PaintCmd::ClipPop);
    } else {
        commands.push(PaintCmd::Circle {
            cx: h_av_rect.x + 14.0,
            cy: h_av_rect.y + 14.0,
            radius: 14.0,
            fill: pal.primary,
        });
        commands.push(PaintCmd::UiText {
            rect: h_av_rect,
            text: state.user_account.initials.clone(),
            color: pal.on_primary,
            size: 11.5,
            weight: FontWeight::Bold,
            align: TextAlign::Center,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
    }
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
    commands.push(PaintCmd::UiText {
        rect: Rect::new(x0 + 46.0, y + 6.0, (inner_w - 122.0).max(25.0), 17.0),
        text: display_name.to_string(),
        color: pal.on_surface,
        size: 12.0,
        weight: FontWeight::Bold,
        align: TextAlign::Left,
        max_lines: 1,
        ellipsize: true,
        mono: false,
    });
    commands.push(PaintCmd::UiText {
        rect: Rect::new(x0 + 46.0, y + 23.0, (inner_w - 122.0).max(25.0), 15.0),
        text: format!(
            "{user_handle}@{} | {up_str} | {}",
            local_hostname(),
            state.layout_preset.as_str()
        ),
        color: pal.muted,
        size: 10.0,
        weight: FontWeight::Regular,
        align: TextAlign::Left,
        max_lines: 1,
        ellipsize: true,
        mono: false,
    });
    let actions = [
        ("cc:op:settings", IconKind::Settings),
        ("cc:op:session", IconKind::PowerOff),
    ];
    for (i, (id, kind)) in actions.into_iter().enumerate() {
        let rect = Rect::new(x0 + inner_w - 70.0 + i as f32 * 32.0, y + 7.0, 30.0, 30.0);
        ui::icon_button(
            commands,
            hit_targets,
            Control { rect, id },
            kind,
            false,
            0.0,
            theme,
        );
    }
    y += 52.0;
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
        ui::expressive_tile(
            commands,
            hit_targets,
            Tile {
                control: Control { rect, id: tile.id },
                title: tile.title,
                subtitle: &tile.subtitle,
                icon: tile.icon,
            },
            0.0,
            motion.tiles[idx].value,
            theme,
        );
    }
    y += tile_h * 3.0 + gap * 2.0 + 10.0;

    let (track_x, track_w) = slider_bounds(state);
    y = push_slider_row(
        commands,
        hit_targets,
        x0,
        track_x,
        track_w,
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
            pal.error
        } else {
            pal.primary
        },
        pal,
    );
    if state.backlight.present {
        y = push_slider_row(
            commands,
            hit_targets,
            x0,
            track_x,
            track_w,
            y,
            IconKind::Brightness,
            pal.on_surface,
            None,
            "cc:slider:bright",
            state.backlight.percentage,
            Some(motion.brightness.value),
            pal.secondary,
            pal,
        );
    }

    let ops = [
        ("cc:op:layout", IconKind::Layout, t(I18nKey::OpLayout)),
        ("cc:op:display", IconKind::Display, t(I18nKey::OpDisplay)),
        ("cc:op:record", IconKind::Record, t(I18nKey::OpRecord)),
        ("cc:op:settings", IconKind::Settings, t(I18nKey::OpSettings)),
    ];
    let op_gap = 6.0;
    let op_w = (inner_w - op_gap * 3.0) / 4.0;
    let op_h = 32.0;
    y += 4.0;
    for (idx, (id, icon, text)) in ops.iter().enumerate() {
        let rect = Rect::new(x0 + idx as f32 * (op_w + op_gap), y, op_w, op_h);
        ui::segmented_button(
            commands,
            hit_targets,
            Segment {
                control: Control { rect, id },
                first: idx == 0,
                last: idx == ops.len() - 1,
                active: 0.0,
                label: text,
                icon: (op_w > 69.0).then_some(*icon),
            },
            0.0,
            theme,
        );
    }
    y += op_h + 10.0;

    if state.media.active {
        let mrect = Rect::new(x0, y, inner_w, 44.0);
        commands.push(PaintCmd::RoundedRect {
            rect: mrect,
            radius: pal.tile_r,
            fill: Some(pal.surface_container),
            stroke: Some(pal.outline_variant),
            stroke_width: 1.0,
        });
        let title = if state.media.title.trim().is_empty() {
            "Media Playing"
        } else {
            state.media.title.as_str()
        };
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 10.0, y + 5.0, inner_w - 104.0, 18.0),
            text: title.to_string(),
            color: pal.on_surface,
            size: 11.0,
            weight: FontWeight::Bold,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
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
        let mut bx = x0 + inner_w - 92.0;
        for (id, icon) in btns {
            let brect = Rect::new(bx, y + 8.0, 26.0, 28.0);
            commands.push(PaintCmd::RoundedRect {
                rect: brect,
                radius: pal.tile_r.min(6.0),
                fill: Some(pal.surface_variant),
                stroke: None,
                stroke_width: 0.0,
            });
            commands.push(PaintCmd::Icon {
                rect: Rect::new(bx + 7.0, y + 16.0, 12.0, 12.0),
                kind: icon,
                color: pal.on_surface,
                stroke_width: 1.5,
                level: None,
            });
            hit_targets.push(HitTarget {
                rect: brect,
                id: id.to_string(),
            });
            bx += 30.0;
        }
        y += 52.0;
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
        let (fill, fg) = if confirming {
            (pal.error, pal.on_error)
        } else {
            (pal.surface_container, pal.on_surface)
        };
        commands.push(PaintCmd::RoundedRect {
            rect,
            radius: pal.tile_r,
            fill: Some(fill),
            stroke: if confirming {
                None
            } else {
                Some(pal.outline_variant)
            },
            stroke_width: if confirming { 0.0 } else { 1.0 },
        });
        if confirming {
            commands.push(PaintCmd::UiText {
                rect,
                text: t(I18nKey::ConfirmPrompt).to_string(),
                color: fg,
                size: 10.0,
                weight: FontWeight::Bold,
                align: TextAlign::Center,
                max_lines: 1,
                ellipsize: true,
                mono: false,
            });
        } else {
            commands.push(PaintCmd::Icon {
                rect: Rect::new(px + 6.0, y + 8.0, 14.0, 14.0),
                kind: *icon,
                color: fg,
                stroke_width: 1.5,
                level: None,
            });
            commands.push(PaintCmd::UiText {
                rect: Rect::new(px + 22.0, y, pw - 24.0, ph),
                text: (*label).to_string(),
                color: fg,
                size: 10.0,
                weight: FontWeight::Regular,
                align: TextAlign::Center,
                max_lines: 1,
                ellipsize: true,
                mono: false,
            });
        }
        hit_targets.push(HitTarget {
            rect,
            id: (*id).to_string(),
        });
    }
    y + ph
}

#[allow(clippy::too_many_arguments)]
pub fn render_network_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme,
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
    let radio_card = Rect::new(x0, y, inner_w, 32.0);
    commands.push(PaintCmd::RoundedRect {
        rect: radio_card,
        radius: pal.tile_r.min(7.0),
        fill: Some(pal.surface_container),
        stroke: Some(pal.outline_variant),
        stroke_width: 1.0,
    });
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0 + 10.0, y + 6.0, inner_w - 64.0, 20.0),
        text: "Wi-Fi Adapter".into(),
        color: pal.on_surface,
        size: 11.0,
        bold: true,
        align: TextAlign::Left,
    });
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w - 10.0,
        y + 16.0,
        state.network.wifi_enabled,
        "cc:toggle:wifi",
        M3Theme::from_state(state),
    );
    y += 38.0;
    if state.network.connected && state.network.kind == NetworkKind::Wifi {
        y = push_pill_btn(
            commands,
            hit_targets,
            Rect::new(x0, y, inner_w, 26.0),
            "Disconnect Wi-Fi",
            "cc:net:disconnect",
            false,
            pal,
        ) + 6.0;
    }

    if let Some(ssid) = wifi_prompt_ssid {
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 16.0),
            text: format!("Password for {ssid} (Enter to connect):"),
            color: pal.primary,
            size: 10.5,
            bold: true,
            align: TextAlign::Left,
        });
        y += 18.0;
        let box_rect = Rect::new(x0, y, inner_w, 28.0);
        commands.push(PaintCmd::RoundedRect {
            rect: box_rect,
            radius: pal.tile_r.min(6.0),
            fill: Some(pal.surface_container),
            stroke: Some(pal.primary),
            stroke_width: 1.5,
        });
        let masked = "*".repeat(wifi_input.text.chars().count());
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0 + 8.0, y, inner_w - 16.0, 28.0),
            text: masked,
            color: pal.on_surface,
            size: 12.0,
            bold: false,
            align: TextAlign::Left,
        });
        y += 34.0;
    }

    for ap in state.network.access_points.iter().take(6) {
        let row_rect = Rect::new(x0, y, inner_w, 30.0);
        commands.push(PaintCmd::RoundedRect {
            rect: row_rect,
            radius: pal.tile_r.min(7.0),
            fill: Some(if ap.active {
                pal.surface_variant
            } else {
                pal.surface_container
            }),
            stroke: Some(if ap.active {
                pal.primary
            } else {
                pal.outline_variant
            }),
            stroke_width: 1.0,
        });
        let label_x = if ap.secured {
            commands.push(PaintCmd::Icon {
                rect: Rect::new(x0 + 8.0, y + 8.0, 14.0, 14.0),
                kind: IconKind::Lock,
                color: pal.muted,
                stroke_width: 1.5,
                level: None,
            });
            26.0
        } else {
            8.0
        };
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + label_x, y + 6.0, inner_w - 64.0 - label_x, 18.0),
            text: format!("{} ({}%)", ap.ssid, ap.strength),
            color: pal.on_surface,
            size: 11.0,
            weight: if ap.active {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        if ap.saved {
            let frect = Rect::new(x0 + inner_w - 60.0, y + 4.0, 52.0, 22.0);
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
        hit_targets.push(HitTarget {
            rect: row_rect,
            id: format!("cc:net:ap:{}", ap.ssid),
        });
        y += 34.0;
    }

    if !state.network.vpns.is_empty() {
        y += 6.0;
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 16.0),
            text: "VPN PROFILES".into(),
            color: pal.muted,
            size: 10.0,
            bold: true,
            align: TextAlign::Left,
        });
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
    pal: &PaletteTheme,
    x0: f32,
    inner_w: f32,
    mut y: f32,
) -> f32 {
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0, y, inner_w - 50.0, 22.0),
        text: format!(
            "Bluetooth - {}",
            if state.bluetooth.discovering {
                "Scanning..."
            } else if state.bluetooth.powered {
                "On"
            } else {
                "Off"
            }
        ),
        color: pal.on_surface,
        size: 12.0,
        bold: true,
        align: TextAlign::Left,
    });
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w,
        y + 11.0,
        state.bluetooth.powered,
        "cc:toggle:bt",
        M3Theme::from_state(state),
    );
    y += 30.0;
    if state.bluetooth.devices.is_empty() {
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 24.0),
            text: "No Bluetooth devices discovered".into(),
            color: pal.muted,
            size: 11.0,
            bold: false,
            align: TextAlign::Center,
        });
        return y + 24.0;
    }
    for (idx, dev) in state.bluetooth.devices.iter().take(6).enumerate() {
        let r = Rect::new(x0, y, inner_w, 34.0);
        commands.push(PaintCmd::RoundedRect {
            rect: r,
            radius: pal.tile_r.min(7.0),
            fill: Some(if dev.connected {
                pal.surface_variant
            } else {
                pal.surface_container
            }),
            stroke: Some(if dev.connected {
                pal.primary
            } else {
                pal.outline_variant
            }),
            stroke_width: 1.0,
        });
        let bat = dev
            .battery_pct
            .map_or_else(String::new, |p| format!(" / {p}%"));
        let title = if dev.name.is_empty() {
            dev.address.clone()
        } else {
            dev.name.clone()
        };
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 8.0, y + 8.0, inner_w - 138.0, 18.0),
            text: format!("{title}{bat}"),
            color: pal.on_surface,
            size: 11.0,
            weight: if dev.connected {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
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
    pal: &PaletteTheme,
    x0: f32,
    inner_w: f32,
    volume: f32,
    mut y: f32,
) -> f32 {
    let (track_x, track_w) = slider_bounds(state);
    y = push_slider_row(
        commands,
        hit_targets,
        x0,
        track_x,
        track_w,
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
            pal.error
        } else {
            pal.primary
        },
        pal,
    );

    // Output Device Card
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0, y, inner_w, 16.0),
        text: "OUTPUT DEVICES".into(),
        color: pal.muted,
        size: 10.0,
        bold: true,
        align: TextAlign::Left,
    });
    y += 18.0;
    if state.audio.sinks.is_empty() {
        let label = if state.audio.sink_name.trim().is_empty() {
            "Default Output"
        } else {
            state.audio.sink_name.as_str()
        };
        let card = Rect::new(x0, y, inner_w, 28.0);
        commands.push(PaintCmd::RoundedRect {
            rect: card,
            radius: pal.tile_r.min(6.0),
            fill: Some(pal.surface_container),
            stroke: Some(pal.outline_variant),
            stroke_width: 1.0,
        });
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 8.0, y + 5.0, inner_w - 16.0, 18.0),
            text: label.to_string(),
            color: pal.on_surface,
            size: 10.5,
            weight: FontWeight::Regular,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        y += 34.0;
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
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0, y, inner_w - 70.0, 16.0),
        text: "INPUT DEVICES".into(),
        color: pal.muted,
        size: 10.0,
        bold: true,
        align: TextAlign::Left,
    });
    push_toggle_switch(
        commands,
        hit_targets,
        x0 + inner_w,
        y + 8.0,
        !state.audio.mic_muted,
        "cc:audio:mic_mute",
        M3Theme::from_state(state),
    );
    y += 20.0;
    if state.audio.sources.is_empty() {
        let label = if state.audio.source_name.trim().is_empty() {
            "Default Input"
        } else {
            state.audio.source_name.as_str()
        };
        let card = Rect::new(x0, y, inner_w, 28.0);
        commands.push(PaintCmd::RoundedRect {
            rect: card,
            radius: pal.tile_r.min(6.0),
            fill: Some(pal.surface_container),
            stroke: Some(pal.outline_variant),
            stroke_width: 1.0,
        });
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 8.0, y + 5.0, inner_w - 16.0, 18.0),
            text: label.to_string(),
            color: pal.on_surface,
            size: 10.5,
            weight: FontWeight::Regular,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        y += 34.0;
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
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0, y, inner_w, 16.0),
        text: "APP STREAMS (PipeWire Mixer)".into(),
        color: pal.muted,
        size: 10.0,
        bold: true,
        align: TextAlign::Left,
    });
    y += 20.0;
    if state.audio.streams.is_empty() {
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 24.0),
            text: "No active playback streams".into(),
            color: pal.muted,
            size: 11.0,
            bold: false,
            align: TextAlign::Center,
        });
        return y + 24.0;
    }
    for stream in state.audio.streams.iter().take(6) {
        let name = if stream.app_name.is_empty() {
            stream.media_name.as_str()
        } else {
            stream.app_name.as_str()
        };
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0, y, inner_w, 16.0),
            text: name.to_string(),
            color: pal.on_surface,
            size: 10.5,
            weight: FontWeight::Bold,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        y += 16.0;
        y = push_slider_row(
            commands,
            hit_targets,
            x0,
            track_x,
            track_w,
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
                pal.error
            } else {
                pal.secondary
            },
            pal,
        );
    }
    y
}

pub fn render_sysmon_tab(
    commands: &mut Vec<PaintCmd>,
    state: &AppState,
    pal: &PaletteTheme,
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
    let theme = M3Theme::from_state(state);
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
        ui::tonal_card(commands, rect, 16.0, TonalLevel::Container, 0.0, theme);
        let (cx, cy) = (x + 26.0, top + 33.0);
        for (sweep_deg, color) in [
            (360.0, pal.surface_variant),
            (percent.clamp(0.0, 100.0) * 3.6, ink),
        ] {
            if sweep_deg > 0.0 {
                commands.push(PaintCmd::Arc {
                    cx,
                    cy,
                    radius: 13.0,
                    start_deg: -90.0,
                    sweep_deg,
                    color,
                    width: 4.5,
                });
            }
        }
        commands.push(ui::label(
            Rect::new(x + 48.0, top + 12.0, card_w - 56.0, 22.0),
            label,
            pal.on_surface,
            13.0,
            FontWeight::Medium,
            TextAlign::Left,
        ));
        commands.push(PaintCmd::TabularText {
            rect: Rect::new(x + 48.0, top + 34.0, card_w - 56.0, 18.0),
            text: value,
            color: pal.muted,
            size: 9.5,
            bold: false,
            align: TextAlign::Left,
        });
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
    let info_card = Rect::new(x0, y, inner_w, 80.0);
    ui::tonal_card(commands, info_card, 16.0, TonalLevel::Container, 0.0, theme);
    let mut iy = y + 8.0;
    for line in info_lines {
        commands.push(PaintCmd::TabularText {
            rect: Rect::new(x0 + 10.0, iy, inner_w - 20.0, 16.0),
            text: line,
            color: pal.muted,
            size: 10.0,
            bold: false,
            align: TextAlign::Left,
        });
        iy += 16.0;
    }
    y + 80.0
}

pub fn render_weather_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme,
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
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 28.0),
            text: if w.offline_blocked {
                "Offline mode is on; weather updates are disabled".into()
            } else {
                w.error
                    .clone()
                    .unwrap_or_else(|| "Weather data unavailable".into())
            },
            color: pal.muted,
            size: 11.0,
            bold: false,
            align: TextAlign::Center,
        });
        return y + 28.0;
    }
    commands.push(PaintCmd::TabularText {
        rect: Rect::new(x0, y, inner_w, 26.0),
        text: format!(
            "{:.1} C  |  {}  {}",
            w.temp_c,
            w.condition,
            if w.stale { "(cached)" } else { "" }
        ),
        color: pal.on_surface,
        size: 15.0,
        bold: true,
        align: TextAlign::Left,
    });
    y += 28.0;
    commands.push(PaintCmd::TabularText {
        rect: Rect::new(x0, y, inner_w, 16.0),
        text: format!(
            "Feels {:.1} C | Humidity {}% | Wind {:.1} km/h",
            w.feels_like_c, w.humidity_pct, w.wind_kph
        ),
        color: pal.muted,
        size: 10.5,
        bold: false,
        align: TextAlign::Left,
    });
    y += 22.0;
    for day in w.daily.iter().take(5) {
        commands.push(PaintCmd::TabularText {
            rect: Rect::new(x0, y, inner_w, 16.0),
            text: format!(
                "{}   {:.0} / {:.0} C   {}",
                day.date_label, day.min_c, day.max_c, day.condition
            ),
            color: pal.on_surface,
            size: 10.5,
            bold: false,
            align: TextAlign::Left,
        });
        y += 18.0;
    }
    y
}

pub fn render_screentime_tab(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme,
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
        commands.push(PaintCmd::TabularText {
            rect: Rect::new(x0, y, inner_w, 15.0),
            text: format!("{} - {}m {:02}s", app.app_id, m, app.seconds % 60),
            color: pal.on_surface,
            size: 10.5,
            bold: false,
            align: TextAlign::Left,
        });
        y += 16.0;
        let fw = ((inner_w * app.seconds as f32) / max_s as f32).max(4.0);
        commands.push(PaintCmd::RoundedRect {
            rect: Rect::new(x0, y, fw, 6.0),
            radius: 3.0,
            fill: Some(pal.primary),
            stroke: None,
            stroke_width: 0.0,
        });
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
    pal: &PaletteTheme,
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

    let grid_card_h = 36.0 + 18.0 + num_rows as f32 * 22.0 + 10.0;
    let grid_card = Rect::new(x0, y, inner_w, grid_card_h);
    commands.push(PaintCmd::RoundedRect {
        rect: grid_card,
        radius: pal.tile_r.min(8.0),
        fill: Some(pal.surface_container),
        stroke: Some(pal.outline_variant),
        stroke_width: 1.0,
    });

    // Month header: `<`  [Month YYYY]  `>`
    let prev_rect = Rect::new(x0 + 8.0, y + 8.0, 24.0, 22.0);
    let next_rect = Rect::new(x0 + inner_w - 32.0, y + 8.0, 24.0, 22.0);
    let title_rect = Rect::new(x0 + 36.0, y + 8.0, inner_w - 72.0, 22.0);
    for (r, txt, id) in [
        (prev_rect, "<", "cc:cal:prev"),
        (next_rect, ">", "cc:cal:next"),
    ] {
        commands.push(PaintCmd::RoundedRect {
            rect: r,
            radius: pal.tile_r.min(5.0),
            fill: Some(pal.surface_variant),
            stroke: Some(pal.outline_variant),
            stroke_width: 0.8,
        });
        commands.push(PaintCmd::Text {
            rect: r,
            text: txt.into(),
            color: pal.on_surface,
            size: 11.5,
            bold: true,
            align: TextAlign::Center,
        });
        hit_targets.push(HitTarget {
            rect: r,
            id: id.into(),
        });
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
    commands.push(PaintCmd::UiText {
        rect: title_rect,
        text: month_title,
        color: pal.primary,
        size: 12.0,
        weight: FontWeight::Bold,
        align: TextAlign::Center,
        max_lines: 1,
        ellipsize: true,
        mono: false,
    });
    hit_targets.push(HitTarget {
        rect: title_rect,
        id: "cc:cal:today".into(),
    });

    let col_w = (inner_w - 16.0) / 7.0;
    let grid_x0 = x0 + 8.0;
    let dow_y = y + 36.0;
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
        commands.push(PaintCmd::Text {
            rect: Rect::new(grid_x0 + ci as f32 * col_w, dow_y, col_w, 16.0),
            text: t(key).into(),
            color: if ci >= 5 {
                pal.primary.with_opacity(0.8)
            } else {
                pal.muted
            },
            size: 9.5,
            bold: true,
            align: TextAlign::Center,
        });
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
            commands.push(PaintCmd::RoundedRect {
                rect: Rect::new(cx + (col_w - pill_w) * 0.5, cy + 1.0, pill_w, 18.0),
                radius: 9.0,
                fill: Some(pal.primary),
                stroke: None,
                stroke_width: 0.0,
            });
        }
        commands.push(PaintCmd::TabularText {
            rect: cell_rect,
            text: format!("{day}"),
            color: if is_today {
                pal.on_primary
            } else if col >= 5 {
                pal.muted
            } else {
                pal.on_surface
            },
            size: 10.5,
            bold: is_today,
            align: TextAlign::Center,
        });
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
        commands.push(PaintCmd::Text {
            rect: Rect::new(x0, y, inner_w, 26.0),
            text: "No upcoming calendar events".into(),
            color: pal.muted,
            size: 11.0,
            bold: false,
            align: TextAlign::Center,
        });
        return y + 26.0;
    }
    for ev in state.calendar.events.iter().take(6) {
        let card = Rect::new(x0, y, inner_w, 30.0);
        ui::tonal_card(
            commands,
            card,
            12.0,
            TonalLevel::Container,
            0.0,
            M3Theme::from_state(state),
        );
        commands.push(PaintCmd::RoundedRect {
            rect: Rect::new(x0 + 7.0, y + 7.0, 3.0, 16.0),
            radius: 1.5,
            fill: Some(pal.primary),
            stroke: None,
            stroke_width: 0.0,
        });
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 16.0, y + 6.0, inner_w - 24.0, 18.0),
            text: ev.title.clone(),
            color: pal.on_surface,
            size: 11.0,
            weight: FontWeight::Bold,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        y += 34.0;
    }
    y - 4.0
}

#[allow(clippy::too_many_arguments)]
pub fn render_notif_list(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    state: &AppState,
    pal: &PaletteTheme,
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
    commands.push(PaintCmd::UiText {
        rect: Rect::new(x0, y, (dnd_x_right - x0 - 76.0).max(80.0), 18.0),
        text: format!(
            "{} ({hist_count})",
            t(I18nKey::NotificationsHeader).to_uppercase()
        ),
        color: pal.muted,
        size: 10.0,
        weight: FontWeight::Bold,
        align: TextAlign::Left,
        max_lines: 1,
        ellipsize: true,
        mono: false,
    });
    commands.push(PaintCmd::Text {
        rect: Rect::new(dnd_x_right - 72.0, y, 30.0, 18.0),
        text: "DND".into(),
        color: if state.dnd { pal.primary } else { pal.muted },
        size: 9.5,
        bold: true,
        align: TextAlign::Right,
    });
    push_toggle_switch(
        commands,
        hit_targets,
        dnd_x_right,
        y + 9.0,
        state.dnd,
        "cc:toggle:dnd",
        M3Theme::from_state(state),
    );
    if has_clear {
        let clear_rect = Rect::new(x0 + inner_w - 70.0, y - 2.0, 70.0, 20.0);
        commands.push(PaintCmd::RoundedRect {
            rect: clear_rect,
            radius: pal.tile_r.min(5.0),
            fill: Some(pal.surface_container),
            stroke: Some(pal.outline_variant),
            stroke_width: 1.0,
        });
        commands.push(PaintCmd::UiText {
            rect: clear_rect,
            text: t(I18nKey::NotificationsClearAll).to_string(),
            color: pal.primary,
            size: 10.0,
            weight: FontWeight::Bold,
            align: TextAlign::Center,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        hit_targets.push(HitTarget {
            rect: clear_rect,
            id: "cc:notif:clear".to_string(),
        });
    }
    y += 22.0;

    if state.notification_history.is_empty() {
        let empty_rect = Rect::new(x0, y, inner_w, 28.0);
        commands.push(PaintCmd::RoundedRect {
            rect: empty_rect,
            radius: pal.tile_r,
            fill: Some(pal.surface_container),
            stroke: None,
            stroke_width: 0.0,
        });
        commands.push(PaintCmd::UiText {
            rect: empty_rect,
            text: t(I18nKey::NotificationsEmpty).to_string(),
            color: pal.muted,
            size: 10.5,
            weight: FontWeight::Regular,
            align: TextAlign::Center,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        return y + 28.0;
    }

    for item in state.notification_history.iter().take(limit) {
        let nrect = Rect::new(x0, y, inner_w, 34.0);
        commands.push(PaintCmd::RoundedRect {
            rect: nrect,
            radius: pal.tile_r,
            fill: Some(pal.surface_container),
            stroke: Some(pal.outline_variant),
            stroke_width: 1.0,
        });
        let title = if item.summary.trim().is_empty() {
            item.app_name.as_str()
        } else {
            item.summary.as_str()
        };
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 8.0, y + 4.0, inner_w - 34.0, 15.0),
            text: title.to_string(),
            color: pal.on_surface,
            size: 10.5,
            weight: FontWeight::Bold,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        commands.push(PaintCmd::UiText {
            rect: Rect::new(x0 + 8.0, y + 18.0, inner_w - 34.0, 13.0),
            text: item.body.trim().to_string(),
            color: pal.muted,
            size: 9.5,
            weight: FontWeight::Regular,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        });
        let x_rect = Rect::new(x0 + inner_w - 26.0, y + 6.0, 20.0, 22.0);
        commands.push(PaintCmd::Icon {
            rect: Rect::new(x_rect.x + 5.0, x_rect.y + 6.0, 10.0, 10.0),
            kind: IconKind::Close,
            color: pal.muted,
            stroke_width: 1.4,
            level: None,
        });
        hit_targets.push(HitTarget {
            rect: x_rect,
            id: format!("cc:notif:dismiss:{}", item.id),
        });
        y += 38.0;
    }
    y - 4.0
}

#[allow(clippy::too_many_arguments)]
fn push_slider_row(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    x0: f32,
    track_x: f32,
    track_w: f32,
    y: f32,
    icon: IconKind,
    icon_color: Color,
    icon_target: Option<&str>,
    slider_target: &str,
    pct: u8,
    value: Option<f32>,
    fill_color: Color,
    pal: &PaletteTheme,
) -> f32 {
    let row_h = 30.0f32;
    let icon_btn = Rect::new(x0, y + 2.0, 26.0, 26.0);
    commands.push(PaintCmd::RoundedRect {
        rect: icon_btn,
        radius: pal.tile_r.min(6.0),
        fill: Some(pal.surface_container),
        stroke: None,
        stroke_width: 0.0,
    });
    commands.push(PaintCmd::Icon {
        rect: Rect::new(icon_btn.x + 6.0, icon_btn.y + 6.0, 14.0, 14.0),
        kind: icon,
        color: icon_color,
        stroke_width: 1.5,
        level: Some(pct),
    });
    if let Some(tid) = icon_target {
        hit_targets.push(HitTarget {
            rect: icon_btn,
            id: tid.to_string(),
        });
    }

    let clamped = pct.min(100);
    ui::slider_track(
        commands,
        Rect::new(track_x, y + 2.0, track_w, row_h - 4.0),
        value.unwrap_or(f32::from(clamped) / 100.0),
        fill_color,
        pal.surface_variant,
    );
    hit_targets.push(HitTarget {
        rect: Rect::new(track_x - 4.0, y, track_w + 8.0, row_h),
        id: slider_target.to_string(),
    });
    commands.push(PaintCmd::TabularText {
        rect: Rect::new(track_x + track_w + 4.0, y, 36.0, row_h),
        text: format!("{clamped}%"),
        color: pal.on_surface,
        size: 10.5,
        bold: true,
        align: TextAlign::Right,
    });
    y + row_h + 4.0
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
    pal: &PaletteTheme,
) -> f32 {
    commands.push(PaintCmd::Text {
        rect: Rect::new(x0, y, inner_w - 72.0, 22.0),
        text: title.to_string(),
        color: pal.on_surface,
        size: 12.0,
        bold: true,
        align: TextAlign::Left,
    });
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
    pal: &PaletteTheme,
) -> f32 {
    commands.push(PaintCmd::RoundedRect {
        rect,
        radius: pal.tile_r.min(6.0),
        fill: Some(if active {
            pal.primary
        } else {
            pal.surface_container
        }),
        stroke: Some(if active {
            pal.primary
        } else {
            pal.outline_variant
        }),
        stroke_width: 1.0,
    });
    commands.push(PaintCmd::Text {
        rect,
        text: label.to_string(),
        color: if active {
            pal.on_primary
        } else {
            pal.on_surface
        },
        size: 10.5,
        bold: active,
        align: TextAlign::Center,
    });
    hit_targets.push(HitTarget {
        rect,
        id: id.to_string(),
    });
    rect.y + rect.h
}

fn push_toggle_switch(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    x_right: f32,
    center_y: f32,
    active: bool,
    id: &str,
    theme: M3Theme<'_>,
) {
    let rect = Rect::new(x_right - 38.0, center_y - 11.0, 38.0, 22.0);
    ui::expressive_switch(
        commands,
        hit_targets,
        Control { rect, id },
        f32::from(u8::from(active)),
        0.0,
        theme,
    );
}
