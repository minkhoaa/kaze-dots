use crate::widget::{
    resolve_common_options, BarSnapshot, BarWidget, CommonWidgetOptions, WidgetSubItem,
    WidgetSubItemKind, WidgetView,
};
use crate::widget_action::{find_action_table, WidgetActionBindings, WidgetActionInputs};
use crate::widget_gesture::{
    builtin_gesture_defaults, widget_type_gesture_defaults, widget_type_reserved_gestures,
};
use kaze_config::color_spec::{ColorRole, ColorSpec};
use kaze_config::config_types::{BarConfig, WidgetConfig};

struct SystemWidget {
    name: String,
    kind: String,
    vertical: bool,
    options: CommonWidgetOptions,
    bindings: WidgetActionBindings,
    setting: SystemSettings,
}

struct SystemSettings {
    format: String,
    vertical_format: String,
    tooltip_format: String,
    show_seconds: bool,
    show_date: bool,
    stat: String,
    warning: f64,
    critical: f64,
    device: String,
    show_percentage: bool,
    show_ssid: bool,
    hide_when_off: bool,
    always_show: bool,
}

fn format_strftime_inner(format: &str, unix_seconds: i64) -> String {
    let days = unix_seconds.div_euclid(86_400);
    let secs_of_day = unix_seconds.rem_euclid(86_400);
    let hour24 = (secs_of_day / 3_600) as u32;
    let minute = ((secs_of_day % 3_600) / 60) as u32;
    let second = (secs_of_day % 60) as u32;
    let (year, month, day) = civil_from_days(days);
    let weekday = ((days + 4).rem_euclid(7)) as usize;
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };
    let ampm = if hour24 < 12 { "AM" } else { "PM" };
    let weekdays_short = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let weekdays_long = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let months_short = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let months_long = [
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
    let mut out = String::with_capacity(format.len() + 8);
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'n') {
            chars.next();
            out.push('\n');
            continue;
        }
        if ch == '%' {
            let no_pad = if chars.peek() == Some(&'-') {
                chars.next();
                true
            } else {
                false
            };
            if let Some(spec) = chars.next() {
                match spec {
                    'H' => {
                        if no_pad {
                            out.push_str(&format!("{hour24}"));
                        } else {
                            out.push_str(&format!("{hour24:02}"));
                        }
                    }
                    'I' => {
                        if no_pad {
                            out.push_str(&format!("{hour12}"));
                        } else {
                            out.push_str(&format!("{hour12:02}"));
                        }
                    }
                    'k' => out.push_str(&format!("{hour24:2}")),
                    'l' => out.push_str(&format!("{hour12:2}")),
                    'M' => {
                        if no_pad {
                            out.push_str(&format!("{minute}"));
                        } else {
                            out.push_str(&format!("{minute:02}"));
                        }
                    }
                    'S' => {
                        if no_pad {
                            out.push_str(&format!("{second}"));
                        } else {
                            out.push_str(&format!("{second:02}"));
                        }
                    }
                    'R' => out.push_str(&format!("{hour24:02}:{minute:02}")),
                    'T' => out.push_str(&format!("{hour24:02}:{minute:02}:{second:02}")),
                    'F' => out.push_str(&format!("{year:04}-{month:02}-{day:02}")),
                    'p' => out.push_str(ampm),
                    'P' => out.push_str(if hour24 < 12 { "am" } else { "pm" }),
                    'Y' => out.push_str(&format!("{year:04}")),
                    'y' => out.push_str(&format!("{:02}", year.rem_euclid(100))),
                    'm' => {
                        if no_pad {
                            out.push_str(&format!("{month}"));
                        } else {
                            out.push_str(&format!("{month:02}"));
                        }
                    }
                    'd' => {
                        if no_pad {
                            out.push_str(&format!("{day}"));
                        } else {
                            out.push_str(&format!("{day:02}"));
                        }
                    }
                    'e' => out.push_str(&format!("{day:2}")),
                    'a' => out.push_str(weekdays_short[weekday]),
                    'A' => out.push_str(weekdays_long[weekday]),
                    'b' => out.push_str(months_short[(month as usize).saturating_sub(1).min(11)]),
                    'B' => out.push_str(months_long[(month as usize).saturating_sub(1).min(11)]),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    '%' => out.push('%'),
                    other => {
                        out.push('%');
                        if no_pad {
                            out.push('-');
                        }
                        out.push(other);
                    }
                }
            } else {
                out.push('%');
                if no_pad {
                    out.push('-');
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn format_unix_strftime(format: &str, unix_seconds: i64) -> String {
    if !format.contains('{') {
        return format_strftime_inner(format, unix_seconds);
    }
    let mut out = String::with_capacity(format.len() + 8);
    let mut rest = format;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("{{") {
            out.push('{');
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("}}") {
            out.push('}');
            rest = tail;
        } else if let Some(field) = rest.strip_prefix('{') {
            if let Some((inner, after)) = field.split_once('}') {
                if let Some((_, spec)) = inner.split_once(':') {
                    out.push_str(&format_strftime_inner(spec, unix_seconds));
                    rest = after;
                    continue;
                }
            }
            out.push('{');
            rest = field;
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }
    out
}

fn strftime_needs_seconds(format: &str) -> bool {
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'n') {
            chars.next();
            continue;
        }
        if ch == '%' {
            if chars.peek() == Some(&'-') {
                chars.next();
            }
            if let Some(spec) = chars.next() {
                if matches!(spec, 'S' | 'T') {
                    return true;
                }
            }
        }
    }
    false
}

fn clock_format_needs_seconds(format: &str) -> bool {
    if !format.contains('{') {
        return strftime_needs_seconds(format);
    }
    let mut rest = format;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("{{") {
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("}}") {
            rest = tail;
        } else if let Some(field) = rest.strip_prefix('{') {
            if let Some((inner, after)) = field.split_once('}') {
                if let Some((_, spec)) = inner.split_once(':') {
                    if strftime_needs_seconds(spec) {
                        return true;
                    }
                    rest = after;
                    continue;
                }
            }
            rest = field;
        } else if let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }
    false
}

fn format_net_rate_pair(rx_kbps: f32, tx_kbps: f32) -> String {
    let rx = rx_kbps.max(0.0);
    let tx = tx_kbps.max(0.0);
    if rx < 1024.0 && tx < 1024.0 {
        return format!("{rx:.0}/{tx:.0} KB/s");
    }
    let fmt_one = |kbps: f32| {
        if kbps >= 1024.0 {
            format!("{:.1} MB/s", kbps / 1024.0)
        } else {
            format!("{kbps:.0} KB/s")
        }
    };
    format!("{} / {}", fmt_one(rx), fmt_one(tx))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

pub fn split_vertical_clock_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if matches!(ch, ' ' | '\t' | ':' | '\n') {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

impl BarWidget for SystemWidget {
    fn config_name(&self) -> &str {
        &self.name
    }

    fn widget_type(&self) -> &str {
        &self.kind
    }

    fn options(&self) -> &CommonWidgetOptions {
        &self.options
    }

    fn bindings(&self) -> &WidgetActionBindings {
        &self.bindings
    }

    fn view(&self, s: &BarSnapshot) -> WidgetView {
        let mut v = WidgetView {
            visible: true,
            ..WidgetView::default()
        };
        match self.kind.as_str() {
            "clock" => {
                if let Some(osd) = s.absorbed_osd.as_ref() {
                    v.icon = Some(osd.icon.clone());
                    v.label = Some(osd.label.clone());
                    v.active = true;
                    v.accent_override = Some(ColorSpec::Role(if osd.muted {
                        ColorRole::OnSurfaceVariant
                    } else {
                        ColorRole::Primary
                    }));
                    v.sub_items.push(WidgetSubItem {
                        id: "absorbed-osd-bar".to_owned(),
                        icon: None,
                        label: String::new(),
                        tooltip: String::new(),
                        kind: WidgetSubItemKind::ProgressBar {
                            fraction: if osd.value.is_finite() {
                                osd.value.clamp(0.0, 1.0)
                            } else {
                                0.0
                            },
                            muted: osd.muted,
                        },
                    });
                    v.tooltip = osd.label.clone();
                    v.wants_second_ticks = false;
                } else {
                    let formatted = if s.unix_seconds > 0 && !self.setting.format.is_empty() {
                        format_unix_strftime(&self.setting.format, s.unix_seconds)
                    } else {
                        s.clock.clone()
                    };
                    let mut base = if self.setting.show_date && !s.date.is_empty() {
                        format!("{formatted} {}", s.date)
                    } else {
                        formatted
                    };
                    let mut activity_tip: Option<String> = None;
                    if s.timer_active {
                        let mins = s.timer_remaining_secs / 60;
                        let secs = s.timer_remaining_secs % 60;
                        let tag = if s.timer_paused {
                            format!("PAUSE {mins:02}:{secs:02}")
                        } else if !s.timer_label.is_empty() {
                            format!("{} {mins:02}:{secs:02}", s.timer_label)
                        } else {
                            format!("{mins:02}:{secs:02}")
                        };
                        if !self.vertical {
                            base = format!("{base}  {tag}");
                        }
                        activity_tip = Some(tag);
                        v.active = true;
                        v.accent_override = Some(ColorSpec::Role(if s.timer_paused {
                            ColorRole::Tertiary
                        } else {
                            ColorRole::Primary
                        }));
                    } else if let Some(act) = s.island_activities.iter().find(|a| {
                        !matches!(a.id.as_str(), "record" | "display" | "vm" | "timer")
                            && !a.label.is_empty()
                    }) {
                        let trimmed: String = act.label.chars().take(24).collect();
                        if !self.vertical {
                            base = format!("{base}  {trimmed}");
                        }
                        activity_tip = Some(trimmed);
                        v.active = true;
                        v.accent_override = Some(ColorSpec::Role(ColorRole::Primary));
                    }
                    v.label = Some(base);
                    let base_tip = if !self.setting.tooltip_format.is_empty() && s.unix_seconds > 0
                    {
                        format_unix_strftime(&self.setting.tooltip_format, s.unix_seconds)
                    } else {
                        s.date.clone()
                    };
                    v.tooltip = match (base_tip.is_empty(), activity_tip) {
                        (false, Some(tag)) => format!("{base_tip}  {tag}"),
                        (true, Some(tag)) => tag,
                        (_, None) => base_tip,
                    };
                    v.wants_second_ticks = self.setting.show_seconds
                        || (s.timer_active && !s.timer_paused)
                        || clock_format_needs_seconds(&self.setting.format)
                        || clock_format_needs_seconds(&self.setting.vertical_format);
                }
            }
            "sysmon" => {
                let (value, icon, measured, tip_prefix) = match self.setting.stat.as_str() {
                    "ram" | "mem" => (
                        format!("{:.0}%", s.ram_percent),
                        "memory",
                        Some(s.ram_percent),
                        "RAM",
                    ),
                    "temp" => (
                        s.temp_celsius
                            .map(|x| format!("{x:.0} C"))
                            .unwrap_or_default(),
                        "thermometer",
                        s.temp_celsius,
                        "Temp",
                    ),
                    "disk" => (
                        format!("{:.0}%", s.disk_percent),
                        "hard-drive",
                        Some(s.disk_percent),
                        "Disk",
                    ),
                    "gpu" => (
                        s.gpu_percent
                            .map(|x| format!("{x:.0}%"))
                            .unwrap_or_default(),
                        "cpu",
                        s.gpu_percent,
                        "GPU",
                    ),
                    "net" => (
                        format_net_rate_pair(s.net_rx_kbps, s.net_tx_kbps),
                        "wifi-high",
                        None,
                        "Net",
                    ),
                    _ => (
                        format!("{:.0}%", s.cpu_percent),
                        "cpu",
                        Some(s.cpu_percent),
                        "CPU",
                    ),
                };
                if let Some(amount) = measured {
                    if amount >= self.setting.critical as f32 {
                        v.urgent = true;
                        v.accent_override = Some(ColorSpec::Role(ColorRole::Error));
                    } else if amount >= self.setting.warning as f32 {
                        v.accent_override = Some(ColorSpec::Role(ColorRole::Tertiary));
                    }
                }
                v.tooltip = if value.is_empty() {
                    tip_prefix.to_owned()
                } else {
                    format!("{tip_prefix} {value}")
                };
                v.icon = Some(icon.into());
                v.label = Some(self.options.custom_label.clone().unwrap_or(value));
            }
            "volume" => {
                let input = self.setting.device == "input";
                let (pct, muted) = if input {
                    (s.mic_percent, s.mic_muted)
                } else {
                    (s.volume_percent, s.volume_muted)
                };
                v.icon = Some(
                    if muted || pct == 0 {
                        if input {
                            "mic-off"
                        } else {
                            "volume-mute"
                        }
                    } else if input {
                        "mic"
                    } else if pct >= 67 {
                        "volume-high"
                    } else if pct >= 34 {
                        "volume-medium"
                    } else {
                        "volume-low"
                    }
                    .into(),
                );
                if !muted && !input && pct > 100 {
                    v.accent_override = Some(ColorSpec::Role(ColorRole::Error));
                }
                v.label = self.setting.show_percentage.then(|| format!("{pct}%"));
                v.tooltip = if muted {
                    format!(
                        "{} {}% (Muted)",
                        if input { "Input" } else { "Output" },
                        pct
                    )
                } else {
                    format!("{} {}%", if input { "Input" } else { "Output" }, pct)
                };
            }
            "brightness" => {
                if let Some(pct) = s.brightness_percent {
                    v.icon = Some(
                        if pct < 35 {
                            "brightness-low"
                        } else if pct < 70 {
                            "brightness-medium"
                        } else {
                            "brightness-high"
                        }
                        .into(),
                    );
                    v.label = self.setting.show_percentage.then(|| format!("{pct}%"));
                    v.tooltip = format!("{pct}%");
                } else {
                    v.visible = false;
                }
            }
            "battery" => {
                if let Some(pct) = s.battery_percent {
                    let charging = s.battery_charging || s.battery_plugged;
                    v.icon = Some(
                        if charging {
                            "battery-charging"
                        } else if pct <= 15 {
                            "battery-critical"
                        } else if pct < 35 {
                            "battery-low"
                        } else if pct < 60 {
                            "battery-medium"
                        } else if pct < 85 {
                            "battery-high"
                        } else {
                            "battery-full"
                        }
                        .into(),
                    );
                    v.label = Some(format!("{pct}%"));
                    v.urgent = !charging && pct <= 15;
                    if v.urgent {
                        v.accent_override = Some(ColorSpec::Role(ColorRole::Error));
                    }
                    v.tooltip = if s.battery_time_remaining.is_empty() {
                        if charging {
                            format!("{pct}% (Charging)")
                        } else {
                            format!("{pct}%")
                        }
                    } else {
                        format!("{pct}% - {}", s.battery_time_remaining)
                    };
                } else {
                    v.visible = false;
                }
            }
            "power_profile" => {
                if s.power_profile.is_empty() {
                    v.visible = false;
                } else {
                    let (icon, label) = match s.power_profile.as_str() {
                        "power-saver" => ("power-saver", "Power Saver"),
                        "performance" => ("power-performance", "Performance"),
                        _ => ("power-balanced", "Balanced"),
                    };
                    v.icon = Some(icon.into());
                    v.label = Some(label.into());
                    v.tooltip = label.into();
                }
            }
            "network" => {
                let is_wired = matches!(s.network_kind.as_str(), "ethernet" | "wired");
                v.icon = Some(
                    if !s.network_connected {
                        "wifi-off"
                    } else if is_wired {
                        "ethernet"
                    } else if s.network_signal >= 67 {
                        "wifi-high"
                    } else if s.network_signal >= 34 {
                        "wifi-medium"
                    } else {
                        "wifi-low"
                    }
                    .into(),
                );
                if s.network_connected && self.setting.show_ssid {
                    v.label = Some(if is_wired {
                        "Ethernet".into()
                    } else {
                        s.network_ssid.clone()
                    });
                } else if !s.network_connected {
                    v.label = Some("Disconnected".into());
                }
                if s.network_vpn {
                    v.badge = Some("VPN".into());
                }
                v.tooltip = if s.network_vpn {
                    format!("{} VPN", s.network_status)
                } else {
                    s.network_status.clone()
                };
            }
            "bluetooth" => {
                let adapter_present =
                    s.bluetooth_adapter_present || s.bluetooth_powered || s.bluetooth_connected;
                v.visible = adapter_present && (!self.setting.hide_when_off || s.bluetooth_powered);
                v.icon = Some(
                    if !s.bluetooth_powered {
                        "bluetooth-off"
                    } else if s.bluetooth_connected {
                        "bluetooth-connected"
                    } else {
                        "bluetooth"
                    }
                    .into(),
                );
                if s.bluetooth_connected {
                    v.label = Some(if s.bluetooth_device_name.is_empty() {
                        format!("{}", s.bluetooth_connected_count)
                    } else {
                        s.bluetooth_device_name.clone()
                    });
                }
                v.tooltip = if !s.bluetooth_powered {
                    "Bluetooth Off".to_owned()
                } else if s.bluetooth_connected && !s.bluetooth_device_name.is_empty() {
                    format!(
                        "{} ({} connected)",
                        s.bluetooth_device_name, s.bluetooth_connected_count
                    )
                } else {
                    format!("{} connected", s.bluetooth_connected_count)
                };
            }
            "privacy" => {
                v.visible = s.privacy_mic || s.privacy_camera || s.privacy_screen;
                v.urgent = v.visible;
                if v.urgent {
                    v.accent_override = Some(ColorSpec::Role(ColorRole::Error));
                }
                v.icon = Some("shield-alert".into());
                v.label = Some(
                    [
                        ("Microphone", s.privacy_mic),
                        ("Camera", s.privacy_camera),
                        ("Screen", s.privacy_screen),
                    ]
                    .into_iter()
                    .filter_map(|(label, active)| active.then_some(label))
                    .collect::<Vec<_>>()
                    .join(", "),
                );
                v.tooltip = v.label.clone().unwrap_or_default();
            }
            "weather" => {
                if let Some(temp) = &s.weather_temp {
                    v.icon = Some(if s.weather_icon.is_empty() {
                        "weather-clear".into()
                    } else {
                        s.weather_icon.clone()
                    });
                    v.label = Some(temp.clone());
                    v.tooltip = s.weather_desc.clone();
                } else {
                    v.visible = false;
                }
            }
            "keyboard_layout" => {
                v.visible = !s.keyboard_layout.is_empty();
                v.icon = Some("keyboard".into());
                v.label = Some(
                    s.keyboard_layout
                        .chars()
                        .take(3)
                        .collect::<String>()
                        .to_uppercase(),
                );
                v.tooltip = s.keyboard_layout.clone();
            }
            "lock_keys" => {
                let active = [
                    ("CAPS", s.caps_lock),
                    ("NUM", s.num_lock),
                    ("SCRL", s.scroll_lock),
                ]
                .into_iter()
                .filter_map(|(label, on)| on.then_some(label))
                .collect::<Vec<_>>();
                v.visible = self.setting.always_show || !active.is_empty();
                v.icon = Some("lock".into());
                v.label = Some(active.join(" "));
                v.tooltip = v.label.clone().unwrap_or_default();
            }
            "debug_indicator" => {
                v.icon = Some("bug".into());
                v.label = Some("DEBUG".into());
            }
            "test" => {
                v.icon = Some("flask".into());
                v.label = Some("TEST".into());
            }
            _ => return WidgetView::default(),
        }
        if !self.options.show_icon {
            v.icon = None;
        }
        if !self.options.show_label {
            v.label = None;
        }
        v
    }
}

pub fn create_system_widget(
    name: &str,
    widget_type: &str,
    bar: &BarConfig,
    config: Option<&WidgetConfig>,
) -> Option<Box<dyn BarWidget>> {
    if !matches!(
        widget_type,
        "clock"
            | "sysmon"
            | "volume"
            | "brightness"
            | "battery"
            | "power_profile"
            | "network"
            | "bluetooth"
            | "privacy"
            | "weather"
            | "keyboard_layout"
            | "lock_keys"
            | "debug_indicator"
            | "test"
    ) {
        return None;
    }
    let string = |key, fallback| {
        config
            .map(|c| c.get_string(key, fallback))
            .unwrap_or(fallback)
    };
    let boolean = |key, fallback| {
        config
            .map(|c| c.get_bool(key, fallback))
            .unwrap_or(fallback)
    };
    let number = |key, fallback| {
        config
            .map(|c| c.get_double(key, fallback))
            .unwrap_or(fallback)
    };
    let options = resolve_common_options(bar, config);
    let bindings = WidgetActionBindings::resolve(WidgetActionInputs {
        widget_type,
        widget_config: config,
        builtin_defaults: builtin_gesture_defaults(),
        widget_defaults: widget_type_gesture_defaults(widget_type, config),
        bar_actions: Some(&bar.actions),
        widget_actions: find_action_table(config),
        reserved: widget_type_reserved_gestures(widget_type),
    });
    Some(Box::new(SystemWidget {
        name: name.into(),
        kind: widget_type.into(),
        vertical: matches!(bar.position.as_str(), "left" | "right"),
        options,
        bindings,
        setting: SystemSettings {
            format: string("format", "%H:%M").into(),
            vertical_format: string("vertical_format", "").into(),
            tooltip_format: string("tooltip_format", "").into(),
            show_seconds: boolean("show_seconds", false),
            show_date: boolean("show_date", false),
            stat: string("stat", "cpu").into(),
            warning: number("warning_threshold", 80.0),
            critical: number("critical_threshold", 90.0),
            device: string("device", "output").into(),
            show_percentage: boolean("show_percentage", true),
            show_ssid: boolean("show_ssid", true),
            hide_when_off: boolean("hide_when_off", false),
            always_show: boolean("always_show", false),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_config::widget_setting_value::WidgetSettingValue;

    fn widget(kind: &str, config: Option<&WidgetConfig>) -> Box<dyn BarWidget> {
        create_system_widget(kind, kind, &BarConfig::default(), config)
            .unwrap_or_else(|| panic!("missing widget: {kind}"))
    }

    fn config(values: &[(&str, WidgetSettingValue)]) -> WidgetConfig {
        let mut config = WidgetConfig::default();
        for (key, value) in values {
            config.settings.insert((*key).into(), value.clone());
        }
        config
    }

    #[test]
    fn system_widgets_cover_populated_snapshots_and_visibility() {
        let mut snapshot = BarSnapshot {
            clock: "12:34:56".into(),
            date: "Monday, January 1, 2024".into(),
            cpu_percent: 95.0,
            ram_percent: 45.0,
            temp_celsius: Some(62.0),
            disk_percent: 50.0,
            gpu_percent: Some(71.0),
            net_rx_kbps: 10.0,
            net_tx_kbps: 20.0,
            volume_percent: 50,
            mic_percent: 25,
            brightness_percent: Some(70),
            battery_percent: Some(8),
            battery_time_remaining: "1h 20m".into(),
            power_profile: "performance".into(),
            network_connected: true,
            network_kind: "wifi".into(),
            network_ssid: "Kaze".into(),
            network_signal: 80,
            network_vpn: true,
            network_status: "Connected to Kaze".into(),
            bluetooth_powered: true,
            bluetooth_connected: true,
            bluetooth_connected_count: 2,
            bluetooth_device_name: "Headphones".into(),
            keyboard_layout: "us".into(),
            caps_lock: true,
            weather_temp: Some("20 C".into()),
            weather_icon: "weather-cloud".into(),
            weather_desc: "Cloudy".into(),
            privacy_mic: true,
            ..BarSnapshot::default()
        };
        for kind in [
            "clock",
            "sysmon",
            "volume",
            "brightness",
            "battery",
            "power_profile",
            "network",
            "bluetooth",
            "privacy",
            "weather",
            "keyboard_layout",
            "lock_keys",
            "debug_indicator",
            "test",
        ] {
            assert_eq!(widget(kind, None).widget_type(), kind);
            assert!(widget(kind, None).view(&snapshot).visible, "{kind}");
        }
        assert!(
            widget(
                "clock",
                Some(&config(&[("show_seconds", WidgetSettingValue::Bool(true))]))
            )
            .view(&snapshot)
            .wants_second_ticks
        );
        assert!(
            widget(
                "clock",
                Some(&config(&[(
                    "format",
                    WidgetSettingValue::String("%H:%M:%S".into())
                )]))
            )
            .view(&snapshot)
            .wants_second_ticks
        );
        assert!(
            !widget(
                "clock",
                Some(&config(&[(
                    "format",
                    WidgetSettingValue::String("%H:%M".into())
                )]))
            )
            .view(&snapshot)
            .wants_second_ticks
        );
        assert!(widget("sysmon", None).view(&snapshot).urgent);
        assert_eq!(
            widget("sysmon", None).view(&snapshot).accent_override,
            Some(ColorSpec::Role(ColorRole::Error))
        );
        assert_eq!(
            widget("volume", None).view(&snapshot).icon.as_deref(),
            Some("volume-medium")
        );
        assert_eq!(
            widget(
                "volume",
                Some(&config(&[(
                    "device",
                    WidgetSettingValue::String("input".into())
                )]))
            )
            .view(&snapshot)
            .icon
            .as_deref(),
            Some("mic")
        );
        assert!(widget("brightness", None).view(&snapshot).label.is_some());
        assert!(widget("battery", None).view(&snapshot).urgent);
        assert!(widget("battery", None)
            .view(&snapshot)
            .tooltip
            .contains("1h 20m"));
        assert_eq!(
            widget("network", None).view(&snapshot).badge.as_deref(),
            Some("VPN")
        );
        assert_eq!(
            widget("bluetooth", None).view(&snapshot).label.as_deref(),
            Some("Headphones")
        );
        assert_eq!(
            widget("privacy", None).view(&snapshot).label.as_deref(),
            Some("Microphone")
        );
        assert_eq!(widget("weather", None).view(&snapshot).tooltip, "Cloudy");
        assert_eq!(
            widget("keyboard_layout", None)
                .view(&snapshot)
                .label
                .as_deref(),
            Some("US")
        );
        assert_eq!(
            widget("lock_keys", None).view(&snapshot).label.as_deref(),
            Some("CAPS")
        );
        assert!(widget("debug_indicator", None)
            .view(&snapshot)
            .label
            .is_some());
        assert!(widget("test", None).view(&snapshot).label.is_some());

        snapshot.brightness_percent = None;
        snapshot.battery_percent = None;
        snapshot.weather_temp = None;
        snapshot.keyboard_layout.clear();
        snapshot.caps_lock = false;
        snapshot.privacy_mic = false;
        assert!(!widget("brightness", None).view(&snapshot).visible);
        assert!(!widget("battery", None).view(&snapshot).visible);
        assert!(!widget("weather", None).view(&snapshot).visible);
        assert!(!widget("keyboard_layout", None).view(&snapshot).visible);
        assert!(!widget("lock_keys", None).view(&snapshot).visible);
        assert!(!widget("privacy", None).view(&snapshot).visible);
    }

    #[test]
    fn clock_strftime_extensions_and_t_second_ticks() {
        let ts = 1_704_100_145;
        assert_eq!(format_unix_strftime("%F %T", ts), "2024-01-01 09:09:05");
        assert_eq!(format_unix_strftime("%R %y %P", ts), "09:09 24 am");
        assert_eq!(format_unix_strftime("%k|%l|%t|%", ts), " 9| 9|\t|%");

        let snap = BarSnapshot {
            unix_seconds: ts,
            ..BarSnapshot::default()
        };
        let t_view = widget(
            "clock",
            Some(&config(&[(
                "format",
                WidgetSettingValue::String("%T".into()),
            )])),
        )
        .view(&snap);
        assert!(t_view.wants_second_ticks);
        assert_eq!(t_view.label.as_deref(), Some("09:09:05"));

        let r_view = widget(
            "clock",
            Some(&config(&[(
                "format",
                WidgetSettingValue::String("%R".into()),
            )])),
        )
        .view(&snap);
        assert!(!r_view.wants_second_ticks);
        assert_eq!(r_view.label.as_deref(), Some("09:09"));
    }

    #[test]
    fn volume_sysmon_battery_and_bluetooth_rich_states() {
        let mut snap = BarSnapshot {
            volume_percent: 125,
            volume_muted: false,
            net_rx_kbps: 2048.0,
            net_tx_kbps: 512.0,
            temp_celsius: Some(92.0),
            battery_percent: Some(64),
            battery_charging: true,
            bluetooth_adapter_present: true,
            bluetooth_powered: false,
            ..BarSnapshot::default()
        };

        let overdrive = widget("volume", None).view(&snap);
        assert_eq!(
            overdrive.accent_override,
            Some(ColorSpec::Role(ColorRole::Error))
        );
        assert_eq!(overdrive.tooltip, "Output 125%");

        snap.volume_muted = true;
        let muted = widget("volume", None).view(&snap);
        assert_eq!(muted.accent_override, None);
        assert_eq!(muted.tooltip, "Output 125% (Muted)");

        let net_view = widget(
            "sysmon",
            Some(&config(&[(
                "stat",
                WidgetSettingValue::String("net".into()),
            )])),
        )
        .view(&snap);
        assert_eq!(net_view.label.as_deref(), Some("2.0 MB/s / 512 KB/s"));
        assert_eq!(net_view.tooltip, "Net 2.0 MB/s / 512 KB/s");

        let temp_view = widget(
            "sysmon",
            Some(&config(&[(
                "stat",
                WidgetSettingValue::String("temp".into()),
            )])),
        )
        .view(&snap);
        assert!(temp_view.urgent);
        assert_eq!(
            temp_view.accent_override,
            Some(ColorSpec::Role(ColorRole::Error))
        );
        assert_eq!(temp_view.tooltip, "Temp 92 C");

        let batt_view = widget("battery", None).view(&snap);
        assert_eq!(batt_view.tooltip, "64% (Charging)");

        let bt_off = widget("bluetooth", None).view(&snap);
        assert_eq!(bt_off.tooltip, "Bluetooth Off");

        snap.bluetooth_powered = true;
        snap.bluetooth_connected = true;
        snap.bluetooth_connected_count = 1;
        snap.bluetooth_device_name = "WH-1000XM5".into();
        let bt_named = widget("bluetooth", None).view(&snap);
        assert_eq!(bt_named.tooltip, "WH-1000XM5 (1 connected)");
    }

    #[test]
    fn clock_braced_format_wired_network_and_vertical_activity_isolation() {
        let ts = 1_704_100_145;
        assert_eq!(format_unix_strftime("{:%H\n%M}", ts), "09\n09");
        assert_eq!(format_unix_strftime("{:%H\\n%M}", ts), "09\n09");
        assert_eq!(
            format_unix_strftime("{:%a %d %b | %H:%M}", ts),
            "Mon 01 Jan | 09:09"
        );
        assert_eq!(format_unix_strftime("{:%-H:%M}", ts), "9:09");

        let wired_snap = BarSnapshot {
            network_connected: true,
            network_kind: "wired".into(),
            ..BarSnapshot::default()
        };
        let net_view = widget("network", None).view(&wired_snap);
        assert_eq!(net_view.icon.as_deref(), Some("ethernet"));
        assert_eq!(net_view.label.as_deref(), Some("Ethernet"));

        let vbar = BarConfig {
            position: "left".into(),
            ..BarConfig::default()
        };
        let vclock = create_system_widget("vclock", "clock", &vbar, None).expect("vertical clock");
        let busy_snap = BarSnapshot {
            clock: "09:09".into(),
            date: "Mon 01 Jan".into(),
            timer_active: true,
            timer_remaining_secs: 90,
            timer_label: "Deep Focus Session".into(),
            ..BarSnapshot::default()
        };
        let view = vclock.view(&busy_snap);
        assert_eq!(view.label.as_deref(), Some("09:09"));
        assert!(view.tooltip.contains("Deep Focus Session"));
    }

    #[test]
    fn clock_wants_second_ticks_handles_escapes_braces_timers_and_nan_osd() {
        use crate::widget::AbsorbedOsdSnapshot;

        let snap = BarSnapshot::default();
        for (fmt, expected) in [
            ("%%S", false),
            ("%%T", false),
            ("%%%S", true),
            ("%-S", true),
            ("%-T", true),
            ("{{:%S}}", false),
            ("literal %S {:%H:%M}", false),
            ("literal {:%H:%-S}", true),
            ("{:%H:%M} {:%T}", true),
        ] {
            let clock = widget(
                "clock",
                Some(&config(&[(
                    "format",
                    WidgetSettingValue::String(fmt.into()),
                )])),
            );
            assert_eq!(clock.view(&snap).wants_second_ticks, expected, "fmt={fmt}");
        }

        let plain_clock = widget("clock", None);
        let running_timer = BarSnapshot {
            timer_active: true,
            timer_paused: false,
            timer_remaining_secs: 45,
            ..BarSnapshot::default()
        };
        assert!(plain_clock.view(&running_timer).wants_second_ticks);

        let paused_timer = BarSnapshot {
            timer_active: true,
            timer_paused: true,
            timer_remaining_secs: 45,
            ..BarSnapshot::default()
        };
        assert!(!plain_clock.view(&paused_timer).wants_second_ticks);

        let nan_osd = BarSnapshot {
            absorbed_osd: Some(AbsorbedOsdSnapshot {
                kind: "volume".into(),
                icon: "volume".into(),
                label: "Vol".into(),
                value: f32::NAN,
                muted: false,
            }),
            ..BarSnapshot::default()
        };
        let osd_view = plain_clock.view(&nan_osd);
        assert!(matches!(
            osd_view.sub_items.first().map(|item| &item.kind),
            Some(WidgetSubItemKind::ProgressBar { fraction, .. }) if *fraction == 0.0
        ));
    }
}
