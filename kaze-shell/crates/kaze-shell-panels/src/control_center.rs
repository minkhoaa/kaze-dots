use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    widget::{Widget, WidgetKind},
    UiRoot,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickToggle {
    Wifi,
    Bluetooth,
    Dnd,
    NightLight,
    Caffeine,
    PowerProfile,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlCenterTab {
    #[default]
    Home,
    Audio,
    Network,
    Bluetooth,
    Power,
    Monitor,
    Media,
    Notifications,
    Calendar,
    System,
    Weather,
    ScreenTime,
    Capture,
}

impl ControlCenterTab {
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "home" => Some(Self::Home),
            "audio" => Some(Self::Audio),
            "network" | "net" => Some(Self::Network),
            "bluetooth" | "bt" => Some(Self::Bluetooth),
            "power" => Some(Self::Power),
            "monitor" | "display" | "disp" => Some(Self::Monitor),
            "media" => Some(Self::Media),
            "notifications" | "notification" | "notif" => Some(Self::Notifications),
            "calendar" | "cal" => Some(Self::Calendar),
            "system" | "sys" | "dashboard" | "dash" => Some(Self::System),
            "weather" | "wx" => Some(Self::Weather),
            "screentime" | "screen-time" | "screen_time" => Some(Self::ScreenTime),
            "capture" | "record" | "share" | "tools" => Some(Self::Capture),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Audio => "audio",
            Self::Network => "network",
            Self::Bluetooth => "bluetooth",
            Self::Power => "power",
            Self::Monitor => "monitor",
            Self::Media => "media",
            Self::Notifications => "notifications",
            Self::Calendar => "calendar",
            Self::System => "system",
            Self::Weather => "weather",
            Self::ScreenTime => "screen-time",
            Self::Capture => "capture",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Audio => "Audio",
            Self::Network => "Network",
            Self::Bluetooth => "Bluetooth",
            Self::Power => "Power",
            Self::Monitor => "Monitor",
            Self::Media => "Media",
            Self::Notifications => "Notifications",
            Self::Calendar => "Calendar",
            Self::System => "Dashboard",
            Self::Weather => "Weather",
            Self::ScreenTime => "Screen Time",
            Self::Capture => "Capture & Share",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlCenterAction {
    Toggle(QuickToggle, bool),
    Volume(f32),
    MicVolume(f32),
    Brightness(f32),
    SwitchTab(ControlCenterTab),
    ToggleMute,
    ToggleMicMute,
    SetPowerProfile(String),
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    ClearNotifications,
    ToggleNightLightForced,
    OpenSettings,
    OpenSession,
}

#[derive(Clone, Debug, Default)]
pub struct ControlCenter {
    pub wifi: bool,
    pub bluetooth: bool,
    pub dnd: bool,
    pub night_light: bool,
    pub caffeine: bool,
    pub power_profile: bool,
    pub volume: f32,
    pub brightness: f32,
    pub active_tab: ControlCenterTab,
    pub audio_muted: bool,
    pub mic_volume: f32,
    pub mic_muted: bool,
    pub network_status: String,
    pub bluetooth_connected_count: u32,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub power_profile_name: String,
    pub nightlight_forced: bool,
    pub media_playing: bool,
    pub media_title: String,
    pub media_artist: String,
    pub notification_count: u32,
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub weather_temp: String,
    pub weather_desc: String,
    pub date_text: String,
    pub dragging_slider: Option<&'static str>,
    pub focused_hit: Option<String>,
}
impl ControlCenter {
    pub fn select_tab(&mut self, tab: ControlCenterTab) {
        self.active_tab = tab;
        self.focused_hit = None;
        self.dragging_slider = None;
    }

    pub fn is_roving_target(id: &str) -> bool {
        !id.ends_with("-scrollbar") && !id.ends_with(":track") && id != "wallpaper"
    }

    pub fn roving_focus_step(
        hits: &[kaze_ui::HitRegion],
        current: Option<&str>,
        forward: bool,
    ) -> Option<String> {
        let mut targets: Vec<&str> = Vec::new();
        for hit in hits {
            if Self::is_roving_target(&hit.id) && !targets.contains(&hit.id.as_str()) {
                targets.push(hit.id.as_str());
            }
        }
        if targets.is_empty() {
            return None;
        }
        let next_idx = match current.and_then(|id| targets.iter().position(|c| *c == id)) {
            Some(idx) if forward => (idx + 1) % targets.len(),
            Some(idx) => idx.checked_sub(1).unwrap_or(targets.len() - 1),
            None if forward => 0,
            None => targets.len() - 1,
        };
        Some(targets[next_idx].to_owned())
    }

    pub fn set_volume_with_overdrive(
        &mut self,
        value: f32,
        overdrive: bool,
    ) -> ControlCenterAction {
        let max = if overdrive { 1.5 } else { 1.0 };
        self.volume = clamp_finite(value, 0.0, max);
        ControlCenterAction::Volume(self.volume)
    }

    pub fn toggle(&mut self, toggle: QuickToggle) -> ControlCenterAction {
        let value = match toggle {
            QuickToggle::Wifi => &mut self.wifi,
            QuickToggle::Bluetooth => &mut self.bluetooth,
            QuickToggle::Dnd => &mut self.dnd,
            QuickToggle::NightLight => &mut self.night_light,
            QuickToggle::Caffeine => &mut self.caffeine,
            QuickToggle::PowerProfile => &mut self.power_profile,
        };
        *value = !*value;
        ControlCenterAction::Toggle(toggle, *value)
    }

    pub fn set_volume(&mut self, value: f32) -> ControlCenterAction {
        self.volume = clamp_finite(value, 0.0, 1.0);
        ControlCenterAction::Volume(self.volume)
    }

    pub fn set_brightness(&mut self, value: f32) -> ControlCenterAction {
        self.brightness = clamp_finite(value, 0.0, 1.0);
        ControlCenterAction::Brightness(self.brightness)
    }

    pub fn media_play_pause(&self) -> ControlCenterAction {
        ControlCenterAction::MediaPlayPause
    }

    pub fn media_next(&self) -> ControlCenterAction {
        ControlCenterAction::MediaNext
    }

    pub fn media_prev(&self) -> ControlCenterAction {
        ControlCenterAction::MediaPrev
    }

    pub fn handle_event(&mut self, event: InputEvent, bounds: Rect) -> Option<ControlCenterAction> {
        self.handle_pointer(event, bounds)
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: Rect) -> Option<ControlCenterAction> {
        self.handle_pointer(
            InputEvent::Press {
                position: Point { x, y },
                button: 1,
            },
            bounds,
        )
    }

    pub fn handle_pointer(
        &mut self,
        event: InputEvent,
        bounds: Rect,
    ) -> Option<ControlCenterAction> {
        let (x, y, pressed, released) = match event {
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                (position.x, position.y, true, false)
            }
            InputEvent::Move(position) => (position.x, position.y, false, false),
            InputEvent::Release { position, button } if button == 1 || button == 0x110 => {
                (position.x, position.y, false, true)
            }
            InputEvent::Leave => {
                self.dragging_slider = None;
                return None;
            }
            _ => return None,
        };
        if released {
            let slider = self.dragging_slider.take();
            if !x.is_finite() || !bounds.x.is_finite() || !bounds.width.is_finite() {
                return None;
            }
            return slider.map(|name| self.slider_value(name, x, bounds));
        }
        if let Some(slider) = self.dragging_slider {
            if !x.is_finite() || !bounds.x.is_finite() || !bounds.width.is_finite() {
                return None;
            }
            return Some(self.slider_value(slider, x, bounds));
        }
        if !pressed {
            return None;
        }
        if !(bounds.x.is_finite()
            && bounds.y.is_finite()
            && bounds.width.is_finite()
            && bounds.height.is_finite()
            && x >= bounds.x
            && x < bounds.x + bounds.width
            && y >= bounds.y
            && y < bounds.y + bounds.height)
        {
            return None;
        }
        if y >= bounds.y + 7.0 && y < bounds.y + 35.0 {
            if x >= bounds.x + bounds.width - 70.0 && x < bounds.x + bounds.width - 42.0 {
                return Some(ControlCenterAction::OpenSettings);
            }
            if x >= bounds.x + bounds.width - 38.0 && x < bounds.x + bounds.width - 10.0 {
                return Some(ControlCenterAction::OpenSession);
            }
        }
        if y >= bounds.y + 46.0 && y < bounds.y + 78.0 {
            let labels = [
                ControlCenterTab::Home,
                ControlCenterTab::Audio,
                ControlCenterTab::Network,
                ControlCenterTab::Bluetooth,
                ControlCenterTab::Power,
                ControlCenterTab::Monitor,
                ControlCenterTab::Media,
                ControlCenterTab::Notifications,
                ControlCenterTab::Calendar,
                ControlCenterTab::System,
                ControlCenterTab::Weather,
                ControlCenterTab::ScreenTime,
            ];
            let idx =
                (((x - bounds.x) / (bounds.width / 12.0).max(1.0)) as usize).min(labels.len() - 1);
            if let Some(tab) = labels.get(idx).copied() {
                self.select_tab(tab);
                return Some(ControlCenterAction::SwitchTab(tab));
            }
            return None;
        }
        let local_y = y - bounds.y;
        if self.active_tab != ControlCenterTab::Home
            && (80.0..104.0).contains(&local_y)
            && x < bounds.x + 88.0
        {
            self.select_tab(ControlCenterTab::Home);
            return Some(ControlCenterAction::SwitchTab(ControlCenterTab::Home));
        }
        match self.active_tab {
            ControlCenterTab::Home => {
                if (196.0..250.0).contains(&local_y) && x >= bounds.x + bounds.width * 0.5 {
                    return Some(self.toggle(QuickToggle::PowerProfile));
                }
                if (78.0..252.0).contains(&local_y) {
                    let row = ((local_y - 78.0) / 58.0) as usize;
                    let col = if x >= bounds.x + bounds.width * 0.5 {
                        1
                    } else {
                        0
                    };
                    let index = row.saturating_mul(2).saturating_add(col);
                    return match index {
                        0 => Some(self.toggle(QuickToggle::Wifi)),
                        1 => Some(self.toggle(QuickToggle::Bluetooth)),
                        2 => Some(self.toggle(QuickToggle::Dnd)),
                        3 => Some(self.toggle(QuickToggle::Caffeine)),
                        4 => Some(self.toggle(QuickToggle::NightLight)),
                        5 => Some(self.toggle(QuickToggle::PowerProfile)),
                        _ => None,
                    };
                }
                if (260.0..306.0).contains(&local_y) {
                    self.dragging_slider = Some("volume");
                    return Some(self.slider_value("volume", x, bounds));
                }
                if (310.0..356.0).contains(&local_y) {
                    self.dragging_slider = Some("brightness");
                    return Some(self.slider_value("brightness", x, bounds));
                }
            }
            ControlCenterTab::Audio => {
                if (96.0..142.0).contains(&local_y) {
                    self.dragging_slider = Some("volume");
                    return Some(self.slider_value("volume", x, bounds));
                }
                if (148.0..194.0).contains(&local_y) {
                    self.dragging_slider = Some("mic");
                    return Some(self.slider_value("mic", x, bounds));
                }
                if (202.0..250.0).contains(&local_y) {
                    self.audio_muted = !self.audio_muted;
                    return Some(ControlCenterAction::ToggleMute);
                }
                if (258.0..306.0).contains(&local_y) {
                    self.mic_muted = !self.mic_muted;
                    return Some(ControlCenterAction::ToggleMicMute);
                }
            }
            ControlCenterTab::Network if (90.0..152.0).contains(&local_y) => {
                return Some(self.toggle(QuickToggle::Wifi));
            }
            ControlCenterTab::Bluetooth if (90.0..152.0).contains(&local_y) => {
                return Some(self.toggle(QuickToggle::Bluetooth));
            }
            ControlCenterTab::Power => {
                if (270.0..316.0).contains(&local_y) {
                    let profile = if x < bounds.x + bounds.width / 3.0 {
                        "power-saver"
                    } else if x < bounds.x + bounds.width * 2.0 / 3.0 {
                        "balanced"
                    } else {
                        "performance"
                    };
                    self.power_profile_name = profile.to_owned();
                    return Some(ControlCenterAction::SetPowerProfile(profile.to_owned()));
                }
            }
            ControlCenterTab::Monitor => {
                if (94.0..144.0).contains(&local_y) {
                    self.dragging_slider = Some("brightness");
                    return Some(self.slider_value("brightness", x, bounds));
                }
                if (154.0..210.0).contains(&local_y) {
                    self.nightlight_forced = !self.nightlight_forced;
                    return Some(ControlCenterAction::ToggleNightLightForced);
                }
            }
            ControlCenterTab::Media => {
                if (190.0..234.0).contains(&local_y) {
                    if x < bounds.x + bounds.width / 3.0 {
                        return Some(self.media_prev());
                    }
                    if x >= bounds.x + bounds.width * 2.0 / 3.0 {
                        return Some(self.media_next());
                    }
                    self.media_playing = !self.media_playing;
                    return Some(self.media_play_pause());
                }
            }
            ControlCenterTab::Notifications if (92.0..152.0).contains(&local_y) => {
                self.notification_count = 0;
                return Some(ControlCenterAction::ClearNotifications);
            }
            _ => {}
        }
        None
    }

    fn slider_value(&mut self, slider: &'static str, x: f32, bounds: Rect) -> ControlCenterAction {
        let value = clamp_finite(
            (x - bounds.x - 46.0) / (bounds.width - 92.0).max(1.0),
            0.0,
            1.0,
        );
        match slider {
            "volume" => self.set_volume(value),
            "mic" => {
                self.mic_volume = value;
                ControlCenterAction::MicVolume(value)
            }
            _ => self.set_brightness(value),
        }
    }

    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let p = Palette::from_theme_style(style);
        let mut d = kaze_ui::DrawList::default();
        d.push(DrawCommand::Shadow {
            rect: bounds,
            color: Palette::with_alpha(p.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        d.push_pill(
            bounds,
            20.0,
            Palette::with_alpha(p.surface, 0.94),
            Some(p.outline_variant),
        );
        text(
            &mut d,
            bounds.x + 12.0,
            centered(bounds.y + 7.0, 28.0, 16.0),
            "Control Center",
            p.on_surface,
            16.0,
        );
        for (idx, (id, name)) in [("settings", "settings"), ("power", "power")]
            .into_iter()
            .enumerate()
        {
            let rect = Rect {
                x: bounds.x + bounds.width - 70.0 + idx as f32 * 32.0,
                y: bounds.y + 7.0,
                width: 28.0,
                height: 28.0,
            };
            d.push_hit(id, rect);
            d.push(DrawCommand::Icon {
                rect,
                name: name.into(),
                color: p.on_surface,
            });
        }
        let short = [
            "Home", "Audio", "Net", "BT", "Power", "Disp", "Media", "Notif", "Cal", "Sys", "Wx",
            "Time",
        ];
        let tab_bar = Rect {
            x: bounds.x + 10.0,
            y: bounds.y + 46.0,
            width: (bounds.width - 20.0).max(12.0),
            height: 28.0,
        };
        d.push_pill(
            tab_bar,
            10.0,
            p.surface_container_low,
            Some(p.outline_variant),
        );
        let tab_w = tab_bar.width / 12.0;
        for (i, name) in short.into_iter().enumerate() {
            let rect = Rect {
                x: tab_bar.x + i as f32 * tab_w,
                y: tab_bar.y + 2.0,
                width: tab_w,
                height: tab_bar.height - 4.0,
            };
            d.push_hit(format!("tab:{i}"), rect);
            let active = tab_at(i) == self.active_tab;
            if active {
                d.push_pill(
                    Rect {
                        x: rect.x + 1.0,
                        y: rect.y,
                        width: (rect.width - 2.0).max(4.0),
                        height: rect.height,
                    },
                    8.0,
                    Palette::with_alpha(p.primary, 0.20),
                    Some(Palette::with_alpha(p.primary, 0.55)),
                );
            }
            let text_w = name.len() as f32 * 5.2;
            text(
                &mut d,
                rect.x + (rect.width - text_w).max(2.0) * 0.5,
                centered(rect.y, rect.height, 9.0),
                name,
                if active {
                    p.primary
                } else {
                    p.on_surface_variant
                },
                9.0,
            );
        }
        let home = self.active_tab == ControlCenterTab::Home;
        if !home {
            let rect = Rect {
                x: bounds.x + 8.0,
                y: bounds.y + 80.0,
                width: 76.0,
                height: 24.0,
            };
            d.push_hit("back-home", rect);
            d.push_pill(rect, 10.0, p.surface_container_high, None);
            text(
                &mut d,
                rect.x + 8.0,
                rect.y + 7.0,
                "Back to Home",
                p.on_surface,
                10.0,
            );
        }
        let content_top = if home { 80.0 } else { 112.0 };
        match self.active_tab {
            ControlCenterTab::Home => {
                for (i, (label, icon, value)) in [
                    (
                        "Wi-Fi",
                        if self.wifi { "wifi" } else { "wifi-off" },
                        self.wifi,
                    ),
                    (
                        "Bluetooth",
                        if self.bluetooth {
                            "bluetooth"
                        } else {
                            "bluetooth-off"
                        },
                        self.bluetooth,
                    ),
                    (
                        "Do Not Disturb",
                        if self.dnd { "bell-off" } else { "bell" },
                        self.dnd,
                    ),
                    ("Caffeine", "coffee", self.caffeine),
                    ("Night Light", "sunset", self.night_light),
                    ("Dark Mode", "moon", self.power_profile),
                ]
                .into_iter()
                .enumerate()
                {
                    let rect = Rect {
                        x: bounds.x + 10.0 + (i % 2) as f32 * bounds.width / 2.0,
                        y: bounds.y + 82.0 + (i / 2) as f32 * 58.0,
                        width: bounds.width / 2.0 - 16.0,
                        height: 52.0,
                    };
                    d.push_hit(format!("toggle:{i}"), rect);
                    d.push_pill(
                        rect,
                        12.0,
                        if value {
                            Palette::with_alpha(p.primary, 0.22)
                        } else {
                            p.surface_container
                        },
                        Some(if value { p.primary } else { p.outline_variant }),
                    );
                    d.push(DrawCommand::Icon {
                        rect: Rect {
                            x: rect.x + 12.0,
                            y: rect.y + (rect.height - 18.0) * 0.5,
                            width: 18.0,
                            height: 18.0,
                        },
                        name: icon.to_owned(),
                        color: if value {
                            p.primary
                        } else {
                            p.on_surface_variant
                        },
                    });
                    text(
                        &mut d,
                        rect.x + 38.0,
                        centered(rect.y, rect.height, 12.0),
                        label,
                        if value { p.primary } else { p.on_surface },
                        12.0,
                    );
                }
                draw_slider(&mut d, bounds, 260.0, "volume", self.volume, p);
                draw_slider(&mut d, bounds, 312.0, "brightness", self.brightness, p);
            }
            ControlCenterTab::Audio => {
                section(&mut d, bounds, content_top, "Output volume", p);
                draw_slider(&mut d, bounds, 96.0, "volume", self.volume, p);
                section(&mut d, bounds, 148.0, "Microphone volume", p);
                draw_slider(&mut d, bounds, 148.0, "mic", self.mic_volume, p);
                button(
                    &mut d,
                    bounds,
                    204.0,
                    if self.audio_muted {
                        "Unmute output"
                    } else {
                        "Mute output"
                    },
                    "audio-mute",
                    p,
                );
                button(
                    &mut d,
                    bounds,
                    260.0,
                    if self.mic_muted {
                        "Unmute microphone"
                    } else {
                        "Mute microphone"
                    },
                    "mic-mute",
                    p,
                );
            }
            ControlCenterTab::Network => {
                section(&mut d, bounds, content_top, "Network", p);
                button(
                    &mut d,
                    bounds,
                    100.0,
                    if self.wifi { "Wi-Fi on" } else { "Wi-Fi off" },
                    "network-toggle",
                    p,
                );
                section(
                    &mut d,
                    bounds,
                    166.0,
                    if self.network_status.is_empty() {
                        "No connection details"
                    } else {
                        &self.network_status
                    },
                    p,
                );
            }
            ControlCenterTab::Bluetooth => {
                section(&mut d, bounds, content_top, "Bluetooth devices", p);
                button(
                    &mut d,
                    bounds,
                    100.0,
                    if self.bluetooth {
                        "Bluetooth on"
                    } else {
                        "Bluetooth off"
                    },
                    "bluetooth-toggle",
                    p,
                );
                section(
                    &mut d,
                    bounds,
                    166.0,
                    &format!("{} connected", self.bluetooth_connected_count),
                    p,
                );
            }
            ControlCenterTab::Power => {
                section(&mut d, bounds, content_top, "Battery", p);
                section(
                    &mut d,
                    bounds,
                    142.0,
                    &format!(
                        "{}{}",
                        self.battery_percent
                            .map_or_else(|| "Unknown".to_owned(), |v| format!("{}%", v)),
                        if self.battery_charging {
                            " - charging"
                        } else {
                            ""
                        }
                    ),
                    p,
                );
                section(
                    &mut d,
                    bounds,
                    192.0,
                    if self.power_profile_name.is_empty() {
                        "Power profile"
                    } else {
                        &self.power_profile_name
                    },
                    p,
                );
                for (i, profile) in ["Saver", "Balanced", "Performance"].into_iter().enumerate() {
                    let rect = Rect {
                        x: bounds.x + 10.0 + i as f32 * (bounds.width - 20.0) / 3.0,
                        y: bounds.y + 270.0,
                        width: (bounds.width - 24.0) / 3.0,
                        height: 42.0,
                    };
                    d.push_hit(format!("profile:{i}"), rect);
                    d.push_pill(rect, 10.0, p.surface_container_high, None);
                    text(
                        &mut d,
                        rect.x + 5.0,
                        rect.y + 15.0,
                        profile,
                        p.on_surface,
                        11.0,
                    );
                }
            }
            ControlCenterTab::Monitor => {
                section(&mut d, bounds, content_top, "Display brightness", p);
                draw_slider(&mut d, bounds, 94.0, "brightness", self.brightness, p);
                button(
                    &mut d,
                    bounds,
                    158.0,
                    if self.nightlight_forced {
                        "Night Light forced on"
                    } else {
                        "Force Night Light"
                    },
                    "nightlight-forced",
                    p,
                );
            }
            ControlCenterTab::Media => {
                section(
                    &mut d,
                    bounds,
                    content_top,
                    if self.media_title.is_empty() {
                        "Nothing playing"
                    } else {
                        &self.media_title
                    },
                    p,
                );
                section(&mut d, bounds, 150.0, &self.media_artist, p);
                button(
                    &mut d,
                    bounds,
                    190.0,
                    "Previous     Play / Pause     Next",
                    "media-transport",
                    p,
                );
            }
            ControlCenterTab::Notifications => {
                section(
                    &mut d,
                    bounds,
                    content_top,
                    &format!("{} notifications", self.notification_count),
                    p,
                );
                button(
                    &mut d,
                    bounds,
                    100.0,
                    "Clear notifications",
                    "clear-notifications",
                    p,
                );
            }
            ControlCenterTab::Calendar => {
                section(
                    &mut d,
                    bounds,
                    content_top,
                    if self.date_text.is_empty() {
                        "Calendar"
                    } else {
                        &self.date_text
                    },
                    p,
                );
                section(&mut d, bounds, 164.0, "Today", p);
                section(&mut d, bounds, 214.0, "No upcoming events", p);
            }
            ControlCenterTab::System => {
                section(&mut d, bounds, content_top, "System resources", p);
                draw_stat(&mut d, bounds, 116.0, "CPU", self.cpu_percent, p);
                draw_stat(&mut d, bounds, 176.0, "Memory", self.ram_percent, p);
            }
            ControlCenterTab::Weather => {
                section(
                    &mut d,
                    bounds,
                    content_top,
                    if self.weather_temp.is_empty() {
                        "Weather unavailable"
                    } else {
                        &self.weather_temp
                    },
                    p,
                );
                section(
                    &mut d,
                    bounds,
                    164.0,
                    if self.weather_desc.is_empty() {
                        "No forecast data"
                    } else {
                        &self.weather_desc
                    },
                    p,
                );
            }
            ControlCenterTab::ScreenTime => {
                section(&mut d, bounds, content_top, "Screen Time", p);
                section(&mut d, bounds, 164.0, "Today: no usage data", p);
                section(&mut d, bounds, 214.0, "Most used applications", p);
            }
            ControlCenterTab::Capture => {
                section(&mut d, bounds, content_top, "Screen Recording", p);
                section(&mut d, bounds, 164.0, "Display & Share", p);
                section(&mut d, bounds, 214.0, "Screenshots & Color", p);
            }
        }
        let mut root = UiRoot::new();
        let mut label = Widget::new(WidgetKind::Label("Control Center".into()));
        label.rect = bounds;
        root.insert(label);
        (root, d)
    }
}

fn tab_at(index: usize) -> ControlCenterTab {
    [
        ControlCenterTab::Home,
        ControlCenterTab::Audio,
        ControlCenterTab::Network,
        ControlCenterTab::Bluetooth,
        ControlCenterTab::Power,
        ControlCenterTab::Monitor,
        ControlCenterTab::Media,
        ControlCenterTab::Notifications,
        ControlCenterTab::Calendar,
        ControlCenterTab::System,
        ControlCenterTab::Weather,
        ControlCenterTab::ScreenTime,
    ][index]
}

fn centered(y: f32, height: f32, size: f32) -> f32 {
    y + (height - size * 1.25).max(0.0) * 0.5
}

fn text(d: &mut kaze_ui::DrawList, x: f32, y: f32, value: &str, color: RgbaColor, size: f32) {
    d.push(DrawCommand::Text {
        origin: Point { x, y },
        text: value.to_owned(),
        color,
        size,
    });
}

fn section(d: &mut kaze_ui::DrawList, bounds: Rect, y: f32, label: &str, p: Palette) {
    text(
        d,
        bounds.x + 18.0,
        centered(bounds.y + y, 36.0, 13.0),
        label,
        p.on_surface,
        13.0,
    );
}

fn button(d: &mut kaze_ui::DrawList, bounds: Rect, y: f32, label: &str, id: &str, p: Palette) {
    let rect = Rect {
        x: bounds.x + 10.0,
        y: bounds.y + y,
        width: bounds.width - 20.0,
        height: 44.0,
    };
    d.push_hit(id, rect);
    d.push_pill(rect, 12.0, p.surface_container, Some(p.outline_variant));
    text(
        d,
        rect.x + 12.0,
        centered(rect.y, rect.height, 12.0),
        label,
        p.on_surface,
        12.0,
    );
}

fn clamp_finite(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

fn draw_slider(d: &mut kaze_ui::DrawList, bounds: Rect, y: f32, id: &str, value: f32, p: Palette) {
    let clamped = clamp_finite(value, 0.0, 1.0);
    let rect = Rect {
        x: bounds.x + 10.0,
        y: bounds.y + y,
        width: bounds.width - 20.0,
        height: 46.0,
    };
    d.push_hit(format!("slider:{id}"), rect);
    d.push_pill(rect, 12.0, p.surface_container, Some(p.outline_variant));
    let icon_name = match id {
        "volume" => "volume",
        "mic" => "microphone",
        _ => "sun",
    };
    d.push(DrawCommand::Icon {
        rect: Rect {
            x: rect.x + 12.0,
            y: rect.y + (rect.height - 16.0) * 0.5,
            width: 16.0,
            height: 16.0,
        },
        name: icon_name.to_owned(),
        color: p.on_surface_variant,
    });
    let track = Rect {
        x: rect.x + 38.0,
        y: rect.y + 21.0,
        width: (rect.width - 84.0).max(0.0),
        height: 4.0,
    };
    d.push_pill(track, 2.0, Palette::with_alpha(p.on_surface, 0.12), None);
    d.push_pill(
        Rect {
            width: track.width * clamped,
            ..track
        },
        2.0,
        p.primary,
        None,
    );
    d.push_pill(
        Rect {
            x: track.x + track.width * clamped - 6.0,
            y: track.y - 4.0,
            width: 12.0,
            height: 12.0,
        },
        6.0,
        p.on_surface,
        None,
    );
    text(
        d,
        rect.x + rect.width - 38.0,
        centered(rect.y, rect.height, 11.0),
        &format!("{:.0}%", clamped * 100.0),
        p.on_surface,
        11.0,
    );
}

fn draw_stat(d: &mut kaze_ui::DrawList, bounds: Rect, y: f32, label: &str, value: f32, p: Palette) {
    let clamped = clamp_finite(value, 0.0, 100.0);
    section(d, bounds, y, &format!("{label} {clamped:.0}%"), p);
    let rect = Rect {
        x: bounds.x + 18.0,
        y: bounds.y + y + 34.0,
        width: bounds.width - 36.0,
        height: 8.0,
    };
    d.push_pill(rect, 4.0, p.surface_container_high, None);
    d.push_pill(
        Rect {
            width: rect.width * clamp_finite(clamped / 100.0, 0.0, 1.0),
            ..rect
        },
        4.0,
        p.primary,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::{ControlCenter, ControlCenterAction, ControlCenterTab, QuickToggle};
    use kaze_ui::{
        geometry::{Point, Rect},
        input::InputEvent,
    };

    fn bounds() -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: 380.0,
            height: 520.0,
        }
    }

    #[test]
    fn parses_all_tabs_and_aliases() {
        for (key, tab) in [
            ("home", ControlCenterTab::Home),
            ("audio", ControlCenterTab::Audio),
            ("net", ControlCenterTab::Network),
            ("bt", ControlCenterTab::Bluetooth),
            ("power", ControlCenterTab::Power),
            ("disp", ControlCenterTab::Monitor),
            ("media", ControlCenterTab::Media),
            ("notif", ControlCenterTab::Notifications),
            ("cal", ControlCenterTab::Calendar),
            ("sys", ControlCenterTab::System),
            ("dashboard", ControlCenterTab::System),
            ("dash", ControlCenterTab::System),
            ("wx", ControlCenterTab::Weather),
            ("screen-time", ControlCenterTab::ScreenTime),
        ] {
            assert_eq!(ControlCenterTab::parse(key), Some(tab));
            assert!(!tab.id().is_empty());
            assert!(!tab.title().is_empty());
        }
        assert_eq!(ControlCenterTab::parse("unknown"), None);
    }

    #[test]
    fn tab_strip_switches_tabs() {
        let mut center = ControlCenter::default();
        assert_eq!(
            center.click(50.0, 55.0, bounds()),
            Some(ControlCenterAction::SwitchTab(ControlCenterTab::Audio))
        );
        assert_eq!(center.active_tab, ControlCenterTab::Audio);
    }

    #[test]
    fn audio_power_media_notification_and_monitor_controls_work() {
        let mut center = ControlCenter {
            active_tab: ControlCenterTab::Audio,
            ..ControlCenter::default()
        };
        assert!(matches!(
            center.click(190.0, 110.0, bounds()),
            Some(ControlCenterAction::Volume(_))
        ));
        center.handle_pointer(
            InputEvent::Release {
                position: Point { x: 190.0, y: 110.0 },
                button: 1,
            },
            bounds(),
        );
        assert_eq!(
            center.click(190.0, 220.0, bounds()),
            Some(ControlCenterAction::ToggleMute)
        );
        center.active_tab = ControlCenterTab::Power;
        assert!(matches!(
            center.click(190.0, 290.0, bounds()),
            Some(ControlCenterAction::SetPowerProfile(_))
        ));
        center.active_tab = ControlCenterTab::Media;
        assert_eq!(
            center.click(190.0, 210.0, bounds()),
            Some(ControlCenterAction::MediaPlayPause)
        );
        center.active_tab = ControlCenterTab::Notifications;
        center.notification_count = 4;
        assert_eq!(
            center.click(190.0, 110.0, bounds()),
            Some(ControlCenterAction::ClearNotifications)
        );
        assert_eq!(center.notification_count, 0);
        center.active_tab = ControlCenterTab::Monitor;
        assert!(matches!(
            center.click(190.0, 110.0, bounds()),
            Some(ControlCenterAction::Brightness(_))
        ));
        center.handle_pointer(
            InputEvent::Release {
                position: Point { x: 190.0, y: 110.0 },
                button: 1,
            },
            bounds(),
        );
        assert_eq!(
            center.click(190.0, 180.0, bounds()),
            Some(ControlCenterAction::ToggleNightLightForced)
        );
    }

    #[test]
    fn home_dark_mode_hit_and_back_compatibility() {
        let mut center = ControlCenter::default();
        assert_eq!(
            center.click(320.0, 220.0, bounds()),
            Some(ControlCenterAction::Toggle(QuickToggle::PowerProfile, true))
        );
        assert!(center.power_profile);
        center.active_tab = ControlCenterTab::Audio;
        assert_eq!(
            center.click(30.0, 90.0, bounds()),
            Some(ControlCenterAction::SwitchTab(ControlCenterTab::Home))
        );
    }

    #[test]
    fn roving_focus_and_overdrive_clamp_work() {
        let mut center = ControlCenter::default();
        assert_eq!(
            center.set_volume_with_overdrive(1.35, true),
            ControlCenterAction::Volume(1.35)
        );
        assert_eq!(
            center.set_volume_with_overdrive(1.35, false),
            ControlCenterAction::Volume(1.0)
        );
        let hits = vec![
            kaze_ui::HitRegion {
                id: "wallpaper".into(),
                rect: Rect::default(),
            },
            kaze_ui::HitRegion {
                id: "toggle:0".into(),
                rect: Rect::default(),
            },
            kaze_ui::HitRegion {
                id: "cc-scrollbar".into(),
                rect: Rect::default(),
            },
            kaze_ui::HitRegion {
                id: "toggle:1".into(),
                rect: Rect::default(),
            },
        ];
        let first = ControlCenter::roving_focus_step(&hits, None, true);
        assert_eq!(first.as_deref(), Some("toggle:0"));
        let second = ControlCenter::roving_focus_step(&hits, first.as_deref(), true);
        assert_eq!(second.as_deref(), Some("toggle:1"));
        let wrapped = ControlCenter::roving_focus_step(&hits, first.as_deref(), false);
        assert_eq!(wrapped.as_deref(), Some("toggle:1"));
    }

    #[test]
    fn leave_cancels_drag_nan_and_oob_are_sanitized() {
        let mut center = ControlCenter::default();
        let b = bounds();
        assert!(matches!(
            center.click(190.0, 280.0, b),
            Some(ControlCenterAction::Volume(_))
        ));
        assert_eq!(center.dragging_slider, Some("volume"));
        let before = center.volume;
        assert_eq!(
            center.handle_pointer(
                InputEvent::Move(Point {
                    x: f32::NAN,
                    y: 280.0,
                }),
                b,
            ),
            None
        );
        assert_eq!(center.volume, before);
        assert_eq!(
            center.handle_pointer(
                InputEvent::Move(Point { x: 100.0, y: 280.0 }),
                Rect { x: f32::NAN, ..b },
            ),
            None
        );
        assert_eq!(center.volume, before);

        assert_eq!(center.handle_pointer(InputEvent::Leave, b), None);
        assert_eq!(center.dragging_slider, None);
        assert_eq!(
            center.handle_pointer(InputEvent::Move(Point { x: 100.0, y: 280.0 }), b),
            None
        );

        assert_eq!(center.click(-20.0, 55.0, b), None);
        assert_eq!(center.click(b.width + 10.0, 55.0, b), None);
        assert_eq!(center.click(50.0, b.height + 10.0, b), None);
        assert_eq!(
            center.click(
                50.0,
                55.0,
                Rect {
                    width: f32::INFINITY,
                    ..b
                },
            ),
            None
        );

        center.focused_hit = Some("toggle:0".into());
        assert_eq!(
            center.click(b.width - 0.001, 55.0, b),
            Some(ControlCenterAction::SwitchTab(ControlCenterTab::ScreenTime))
        );
        assert_eq!(center.focused_hit, None);

        assert_eq!(
            center.set_volume(f32::NAN),
            ControlCenterAction::Volume(0.0)
        );
        assert_eq!(
            center.set_volume_with_overdrive(f32::NAN, true),
            ControlCenterAction::Volume(0.0)
        );
        assert_eq!(
            center.set_brightness(f32::NAN),
            ControlCenterAction::Brightness(0.0)
        );
        center.volume = f32::NAN;
        center.brightness = f32::NAN;
        center.cpu_percent = f32::NAN;
        center.ram_percent = f32::INFINITY;
        center.active_tab = ControlCenterTab::Home;
        let (_, home_draw) = center.render(&kaze_ui::style::ThemeStyle::dark_default(), b);
        assert!(!format!("{home_draw:?}").contains("NaN"));
        center.active_tab = ControlCenterTab::System;
        let (_, sys_draw) = center.render(&kaze_ui::style::ThemeStyle::dark_default(), b);
        assert!(!format!("{sys_draw:?}").contains("NaN"));
    }
}
