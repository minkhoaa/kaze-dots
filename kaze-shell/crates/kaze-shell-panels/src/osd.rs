use kaze_ui::{
    geometry::{Point, Rect},
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    DrawList, UiRoot,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdKind {
    Volume,
    Microphone,
    MicVolume,
    Brightness,
    CapsLock,
    KeyboardBacklight,
    LockKeys,
    KeyboardLayout,
    Media,
    MediaVolume,
    Privacy,
    PowerProfile,
    Wifi,
    Bluetooth,
    Caffeine,
    NightLight,
    Dnd,
}

#[derive(Clone, Debug)]
pub struct Osd {
    pub kind: OsdKind,
    pub value: f32,
    pub deadline: Instant,
    pub muted: bool,
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn safe_deadline(timeout: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(timeout)
        .unwrap_or_else(|| now + Duration::from_secs(86_400))
}

impl Osd {
    pub fn new(kind: OsdKind, value: f32, timeout: Duration) -> Self {
        Self {
            kind,
            value: clamp_unit(value),
            deadline: safe_deadline(timeout),
            muted: false,
        }
    }
    pub fn show_for_ms(&mut self, milliseconds: u64) {
        self.deadline = safe_deadline(Duration::from_millis(milliseconds));
    }
    pub fn visible(&self, now: Instant) -> bool {
        self.is_active_at(now)
    }
    pub fn is_active_at(&self, now: Instant) -> bool {
        now < self.deadline
    }
    pub fn remaining_ms(&self, now: Instant) -> u64 {
        let rem = self.deadline.saturating_duration_since(now);
        if rem.is_zero() {
            0
        } else {
            (rem.as_millis().min(u64::MAX as u128) as u64).max(1)
        }
    }
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }
    pub fn progress(&self) -> f32 {
        clamp_unit(self.value)
    }
    pub fn paint_styled(&self, style: &ThemeStyle) -> DrawList {
        let mut draw = DrawList::default();
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 76.0,
        };
        let tint = if self.kind == OsdKind::CapsLock || self.kind == OsdKind::LockKeys {
            style.danger
        } else if self.muted {
            style.muted
        } else {
            style.primary
        };
        let palette = Palette::from_theme_style(style);
        draw.push(DrawCommand::Shadow {
            rect,
            color: Palette::with_alpha(palette.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        draw.push_pill(
            rect,
            rect.height * 0.5,
            Palette::with_alpha(palette.surface, 0.92),
            Some(palette.outline_variant),
        );
        let (icon, label) = match self.kind {
            OsdKind::Volume => ("volume", "Volume"),
            OsdKind::Microphone | OsdKind::MicVolume => ("microphone", "Microphone"),
            OsdKind::Brightness => ("brightness", "Brightness"),
            OsdKind::CapsLock | OsdKind::LockKeys => ("caps-lock", "Caps Lock"),
            OsdKind::KeyboardBacklight => ("keyboard", "Keyboard backlight"),
            OsdKind::KeyboardLayout => ("keyboard", "Keyboard layout"),
            OsdKind::Media => ("media", "Media"),
            OsdKind::MediaVolume => ("media", "Media volume"),
            OsdKind::Privacy => ("privacy", "Privacy"),
            OsdKind::PowerProfile => ("power", "Power profile"),
            OsdKind::Wifi => ("wifi", "Wi-Fi"),
            OsdKind::Bluetooth => ("bluetooth", "Bluetooth"),
            OsdKind::Caffeine => ("coffee", "Caffeine"),
            OsdKind::NightLight => ("moon", "Night Light"),
            OsdKind::Dnd => ("bell-off", "Do Not Disturb"),
        };
        draw.push_pill(
            Rect {
                x: 12.0,
                y: 14.0,
                width: 38.0,
                height: 38.0,
            },
            19.0,
            Palette::with_alpha(tint, 0.16),
            None,
        );
        draw.push(DrawCommand::Icon {
            rect: Rect {
                x: 17.0,
                y: 19.0,
                width: 28.0,
                height: 28.0,
            },
            name: icon.into(),
            color: tint,
        });
        draw.push(DrawCommand::Text {
            origin: Point { x: 58.0, y: 28.0 },
            text: format!("{}{}", label, if self.muted { " (muted)" } else { "" }),
            color: style.text,
            size: 14.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point { x: 270.0, y: 28.0 },
            text: format!("{:.0}%", self.progress() * 100.0),
            color: style.text,
            size: 14.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: 52.0,
                y: 43.0,
                width: 254.0,
                height: 4.0,
            },
            color: Palette::with_alpha(palette.on_surface, 0.12),
            radius: 2.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: 52.0,
                y: 43.0,
                width: 254.0 * self.progress(),
                height: 4.0,
            },
            color: tint,
            radius: 2.0,
        });
        draw
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, DrawList) {
        let rect = Rect {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height.min(52.0),
        };
        let mut draw = DrawList::default();
        let palette = Palette::from_theme_style(style);
        draw.push(DrawCommand::Shadow {
            rect,
            color: Palette::with_alpha(palette.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        draw.push_pill(
            rect,
            rect.height * 0.5,
            Palette::with_alpha(palette.surface, 0.92),
            Some(palette.outline_variant),
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: rect.x + 12.0,
                y: rect.y + (rect.height - 14.0 * 1.25).max(0.0) * 0.5 - 4.0,
            },
            text: format!(
                "{}{}: {:.0}%",
                self.label(),
                if self.muted { " (muted)" } else { "" },
                self.progress() * 100.0
            ),
            color: style.text,
            size: 14.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: rect.x + 12.0,
                y: rect.y + rect.height - 12.0,
                width: (rect.width - 24.0).max(0.0),
                height: 4.0,
            },
            color: Palette::with_alpha(palette.on_surface, 0.12),
            radius: 2.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: Rect {
                x: rect.x + 12.0,
                y: rect.y + rect.height - 12.0,
                width: (rect.width - 24.0).max(0.0) * self.progress(),
                height: 4.0,
            },
            color: if self.muted {
                style.muted
            } else {
                style.primary
            },
            radius: 2.0,
        });
        (UiRoot::new(), draw)
    }
    fn label(&self) -> &'static str {
        match self.kind {
            OsdKind::Volume => "Volume",
            OsdKind::Microphone | OsdKind::MicVolume => "Microphone",
            OsdKind::Brightness => "Brightness",
            OsdKind::CapsLock | OsdKind::LockKeys => "Caps Lock",
            OsdKind::KeyboardBacklight => "Keyboard backlight",
            OsdKind::KeyboardLayout => "Keyboard layout",
            OsdKind::Media => "Media",
            OsdKind::MediaVolume => "Media volume",
            OsdKind::Privacy => "Privacy",
            OsdKind::PowerProfile => "Power profile",
            OsdKind::Wifi => "Wi-Fi",
            OsdKind::Bluetooth => "Bluetooth",
            OsdKind::Caffeine => "Caffeine",
            OsdKind::NightLight => "Night Light",
            OsdKind::Dnd => "Do Not Disturb",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Osd, OsdKind};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::style::ThemeStyle;
    use std::time::{Duration, Instant};

    fn style() -> ThemeStyle {
        let color = RgbaColor::rgb_hex(0x202020);
        ThemeStyle {
            surface: color,
            surface_variant: color,
            primary: color,
            on_primary: color,
            text: color,
            muted: color,
            outline: color,
            danger: color,
            radius: 8.0,
            spacing: 8.0,
            elevation: 4.0,
            typography_scale: 1.0,
            resolved_palette: None,
        }
    }

    #[test]
    fn expires_and_paints_styled_osd() {
        let now = Instant::now();
        let mut osd = Osd::new(OsdKind::Volume, 0.5, Duration::from_secs(5));
        osd.deadline = now + Duration::from_millis(25);
        assert!(osd.is_active_at(now));
        assert!(osd.remaining_ms(now) > 0);
        assert!(!osd.is_active_at(now + Duration::from_millis(26)));
        let draw = osd.paint_styled(&style());
        assert!(draw.commands.len() >= 5);
    }

    #[test]
    fn nan_value_and_huge_timeout_do_not_corrupt_or_panic() {
        let mut osd = Osd::new(OsdKind::Volume, f32::NAN, Duration::MAX);
        assert_eq!(osd.progress(), 0.0);
        osd.value = f32::NAN;
        assert_eq!(osd.progress(), 0.0);
        osd.show_for_ms(u64::MAX);
        assert!(osd.is_active_at(Instant::now()));
        let draw = osd.paint_styled(&style());
        assert!(!format!("{draw:?}").contains("NaN"));
    }
}
