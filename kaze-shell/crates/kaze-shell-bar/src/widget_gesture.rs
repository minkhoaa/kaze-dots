use kaze_config::widget_config::WidgetConfig;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(usize)]
pub enum Gesture {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    ScrollUp,
    ScrollDown,
}

pub const GESTURE_COUNT: usize = 7;
#[allow(non_upper_case_globals)]
pub const kGestureCount: usize = GESTURE_COUNT;

impl Gesture {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn key(self) -> &'static str {
        [
            "left",
            "right",
            "middle",
            "back",
            "forward",
            "scroll_up",
            "scroll_down",
        ][self.index()]
    }
}

pub fn parse_gesture_key(key: &str) -> Option<Gesture> {
    [
        Gesture::Left,
        Gesture::Right,
        Gesture::Middle,
        Gesture::Back,
        Gesture::Forward,
        Gesture::ScrollUp,
        Gesture::ScrollDown,
    ]
    .into_iter()
    .find(|gesture| gesture.key() == key)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GestureMask(u8);

impl GestureMask {
    pub const EMPTY: Self = Self(0);

    pub const fn from_gesture(gesture: Gesture) -> Self {
        Self(1 << gesture as u8)
    }

    pub const fn contains(self, gesture: Gesture) -> bool {
        self.0 & (1 << gesture as u8) != 0
    }

    pub fn insert(&mut self, gesture: Gesture) {
        self.0 |= 1 << gesture as u8;
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for GestureMask {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl std::ops::BitOrAssign for GestureMask {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GestureBinding {
    pub gesture: Gesture,
    pub action: &'static str,
}

static BUILTIN: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Middle,
    action: "settings-open-widget",
}];
static DEAD_ZONE: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Right,
    action: "panel-toggle control-center home",
}];
static BATTERY: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle control-center power",
}];
static BLUETOOTH: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center bluetooth",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "bluetooth-toggle",
    },
];
static BRIGHTNESS: [GestureBinding; 3] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center monitor",
    },
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "brightness-up",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "brightness-down",
    },
];
static CAFFEINE: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "caffeine-toggle",
}];
static CLIPBOARD: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle clipboard",
}];
static CLOCK: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle control-center calendar",
}];
static COLOR_PICKER: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "color-pick",
}];
static CONTROL_CENTER: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle control-center home",
}];
static KEYBOARD_LAYOUT: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "keyboard-layout-cycle",
}];
static LAUNCHER: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle launcher",
}];
static MEDIA: [GestureBinding; 6] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center media",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "media toggle",
    },
    GestureBinding {
        gesture: Gesture::Back,
        action: "media previous",
    },
    GestureBinding {
        gesture: Gesture::Forward,
        action: "media next",
    },
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "media next",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "media previous",
    },
];
static NETWORK: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center network",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "network-toggle",
    },
];
static NIGHTLIGHT: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "nightlight-toggle",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "nightlight-force-toggle",
    },
];
static NOTIFICATIONS: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center notifications",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "notification-dnd-toggle",
    },
];
static POWER_PROFILE: [GestureBinding; 4] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "power-cycle next",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "power-cycle prev",
    },
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "power-cycle next",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "power-cycle prev",
    },
];
static SCREENSHOT: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "screenshot-region",
}];
static SESSION: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle session",
}];
static TASKBAR: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "taskbar-cycle prev",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "taskbar-cycle next",
    },
];
static THEME_MODE: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "theme-mode-toggle",
}];
static WALLPAPER: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle wallpaper",
}];
static WEATHER: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle control-center weather",
}];
static WORKSPACES: [GestureBinding; 2] = [
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "workspace-switch prev",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "workspace-switch next",
    },
];
static VOLUME_OUTPUT: [GestureBinding; 4] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center audio",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "volume-mute",
    },
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "volume-up",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "volume-down",
    },
];
static VOLUME_INPUT: [GestureBinding; 4] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "panel-toggle control-center audio",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "mic-mute",
    },
    GestureBinding {
        gesture: Gesture::ScrollUp,
        action: "mic-volume-up",
    },
    GestureBinding {
        gesture: Gesture::ScrollDown,
        action: "mic-volume-down",
    },
];

pub fn builtin_gesture_defaults() -> &'static [GestureBinding] {
    &BUILTIN
}
pub fn dead_zone_gesture_defaults() -> &'static [GestureBinding] {
    &DEAD_ZONE
}

pub fn widget_type_gesture_defaults(
    widget_type: &str,
    config: Option<&WidgetConfig>,
) -> &'static [GestureBinding] {
    match widget_type {
        "battery" => &BATTERY,
        "bluetooth" => &BLUETOOTH,
        "brightness" => &BRIGHTNESS,
        "caffeine" => &CAFFEINE,
        "clipboard" => &CLIPBOARD,
        "clock" => &CLOCK,
        "color_picker" => &COLOR_PICKER,
        "control-center" => &CONTROL_CENTER,
        "keyboard_layout" => &KEYBOARD_LAYOUT,
        "launcher" => &LAUNCHER,
        "media" => &MEDIA,
        "network" => &NETWORK,
        "nightlight" => &NIGHTLIGHT,
        "notifications" => &NOTIFICATIONS,
        "power_profile" => &POWER_PROFILE,
        "screenshot" => &SCREENSHOT,
        "session" => &SESSION,
        "settings" => &SETTINGS,
        "sysmon" => &SYSMON,
        "taskbar" => &TASKBAR,
        "theme_mode" => &THEME_MODE,
        "timer" => &TIMER,
        "wallpaper" => &WALLPAPER,
        "weather" => &WEATHER,
        "workspaces" => &WORKSPACES,
        "volume" if config.is_some_and(|c| c.get_string("device", "") == "input") => &VOLUME_INPUT,
        "volume" => &VOLUME_OUTPUT,
        _ => &[],
    }
}

static SETTINGS: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "settings-open",
}];
static SYSMON: [GestureBinding; 1] = [GestureBinding {
    gesture: Gesture::Left,
    action: "panel-toggle control-center system",
}];
static TIMER: [GestureBinding; 3] = [
    GestureBinding {
        gesture: Gesture::Left,
        action: "timer-toggle",
    },
    GestureBinding {
        gesture: Gesture::Right,
        action: "panel-toggle control-center home",
    },
    GestureBinding {
        gesture: Gesture::Middle,
        action: "timer-stop",
    },
];

pub fn widget_type_reserved_gestures(widget_type: &str) -> GestureMask {
    match widget_type {
        "workspaces" => GestureMask::from_gesture(Gesture::Left),
        "taskbar" => {
            GestureMask::from_gesture(Gesture::Left)
                | GestureMask::from_gesture(Gesture::Middle)
                | GestureMask::from_gesture(Gesture::Right)
        }
        "tray" => {
            GestureMask::from_gesture(Gesture::Left) | GestureMask::from_gesture(Gesture::Right)
        }
        "screenshot" => GestureMask::from_gesture(Gesture::Right),
        _ => GestureMask::EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_canonical_gesture_keys() {
        for gesture in [
            Gesture::Left,
            Gesture::Right,
            Gesture::Middle,
            Gesture::Back,
            Gesture::Forward,
            Gesture::ScrollUp,
            Gesture::ScrollDown,
        ] {
            assert_eq!(parse_gesture_key(gesture.key()), Some(gesture));
            assert_eq!(gesture.index(), gesture as usize);
        }
        assert_eq!(parse_gesture_key("scroll-up"), None);
        assert_eq!(parse_gesture_key("LEFT"), None);
    }

    #[test]
    fn type_defaults_and_reserved_masks_match_tables() {
        let types = [
            "battery",
            "bluetooth",
            "brightness",
            "caffeine",
            "clipboard",
            "clock",
            "color_picker",
            "control-center",
            "keyboard_layout",
            "launcher",
            "media",
            "network",
            "nightlight",
            "notifications",
            "power_profile",
            "screenshot",
            "session",
            "settings",
            "sysmon",
            "taskbar",
            "theme_mode",
            "timer",
            "wallpaper",
            "weather",
            "workspaces",
            "volume",
        ];
        for ty in types {
            assert!(!widget_type_gesture_defaults(ty, None).is_empty(), "{ty}");
        }
        assert_eq!(
            widget_type_gesture_defaults("volume", None)[1].action,
            "volume-mute"
        );
        let mut input = WidgetConfig::default();
        input.settings.insert(
            "device".into(),
            kaze_config::widget_setting_value::WidgetSettingValue::String("input".into()),
        );
        assert_eq!(
            widget_type_gesture_defaults("volume", Some(&input))[1].action,
            "mic-mute"
        );
        let reserved = widget_type_reserved_gestures("taskbar");
        assert!(reserved.contains(Gesture::Left) && reserved.contains(Gesture::Middle));
        assert!(widget_type_reserved_gestures("tray").contains(Gesture::Right));
        assert!(widget_type_reserved_gestures("screenshot").contains(Gesture::Right));
        assert_eq!(
            widget_type_gesture_defaults("timer", None)[0].action,
            "timer-toggle"
        );
        assert_eq!(
            widget_type_gesture_defaults("timer", None)[1].action,
            "panel-toggle control-center home"
        );
        assert_eq!(
            widget_type_gesture_defaults("timer", None)[2].action,
            "timer-stop"
        );
        assert_eq!(builtin_gesture_defaults()[0].gesture, Gesture::Middle);
        assert_eq!(dead_zone_gesture_defaults()[0].gesture, Gesture::Right);
    }
}
