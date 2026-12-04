use kaze_ui::input::InputEvent;
use kaze_ui::{DrawCommand, DrawList, Palette, Point, Rect, ThemeStyle, UiRoot};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthState {
    #[default]
    Idle,
    Authenticating,
    Failed,
    FingerprintPrompt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockScreenAction {
    SubmitPassword(String),
    Suspend,
    Reboot,
    Shutdown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LockAction {
    SubmitPassword(String),
    Media(String),
}

#[derive(Default)]
pub struct LockScreenView {
    pub clock: String,
    pub date: String,
    pub user_name: String,
    pub auth_state: AuthState,
    pub error_shake_offset: f32,
    password: String,
    error_text: String,
    pub media_controls: Vec<String>,
    pub caps_lock: bool,
    pub authenticating: bool,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub media_summary: String,
}

impl LockScreenView {
    pub fn handle_input(&mut self, event: &InputEvent, bounds: Rect) -> Option<LockScreenAction> {
        match event {
            InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(text))
            | InputEvent::TextInput(kaze_ui::input::TextEvent::Paste(text)) => {
                self.password.extend(
                    text.chars()
                        .filter(|character| !character.is_ascii_control()),
                );
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "Backspace" | "BackSpace" => {
                    self.password.pop();
                    None
                }
                "Escape" => {
                    self.clear_password();
                    None
                }
                "u" | "U" if modifiers.control => {
                    self.clear_password();
                    None
                }
                "Enter" | "Return" | "KP_Enter"
                    if !self.password.is_empty()
                        && self.auth_state != AuthState::Authenticating =>
                {
                    let password = std::mem::take(&mut self.password);
                    self.auth_state = AuthState::Authenticating;
                    Some(LockScreenAction::SubmitPassword(password))
                }
                _ => None,
            },
            InputEvent::Press { position, button }
                if (*button == 1 || *button == 0x110)
                    && unlock_rect(bounds).contains(*position)
                    && !self.password.is_empty()
                    && self.auth_state != AuthState::Authenticating =>
            {
                let password = std::mem::take(&mut self.password);
                self.auth_state = AuthState::Authenticating;
                Some(LockScreenAction::SubmitPassword(password))
            }
            InputEvent::Press { position, button }
                if (*button == 1 || *button == 0x110)
                    && position.y >= bounds.y + bounds.height - 64.0 =>
            {
                let center = bounds.x + bounds.width * 0.5;
                if (position.x - (center - 64.0)).abs() <= 24.0 {
                    Some(LockScreenAction::Suspend)
                } else if (position.x - center).abs() <= 24.0 {
                    Some(LockScreenAction::Reboot)
                } else if (position.x - (center + 64.0)).abs() <= 24.0 {
                    Some(LockScreenAction::Shutdown)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    pub fn set_auth_failed(&mut self, message: impl Into<String>) {
        self.auth_state = AuthState::Failed;
        self.error_shake_offset = 8.0;
        self.error_text = message.into();
        self.clear_password();
    }
    pub fn reset_for_lock(&mut self) {
        self.auth_state = AuthState::Idle;
        self.error_shake_offset = 0.0;
        self.error_text.clear();
        self.clear_password();
    }
    pub fn set_password(&mut self, password: &str) {
        self.password.zeroize();
        self.password.push_str(password);
    }
    pub fn password_mask(&self) -> String {
        "*".repeat(self.password.chars().count())
    }
    pub fn submit(&mut self) -> Option<LockAction> {
        if self.password.is_empty() || self.auth_state == AuthState::Authenticating {
            return None;
        }
        let password = std::mem::take(&mut self.password);
        self.auth_state = AuthState::Authenticating;
        Some(LockAction::SubmitPassword(password))
    }
    pub fn authentication_failed(&mut self) {
        self.auth_state = AuthState::Failed;
        self.error_shake_offset = 8.0;
        self.clear_password();
    }
    pub fn clear_password(&mut self) {
        self.password.zeroize();
        self.password.clear();
    }
    pub fn media_action(&self, action: &str) -> Option<LockAction> {
        self.media_controls
            .iter()
            .any(|item| item == action)
            .then(|| LockAction::Media(action.to_owned()))
    }
    pub fn paint(&self) -> DrawList {
        let style = ThemeStyle {
            surface: color(13, 16, 19),
            surface_variant: color(23, 26, 29),
            primary: color(137, 180, 250),
            on_primary: color(8, 10, 13),
            text: color(232, 237, 245),
            muted: color(154, 164, 178),
            outline: kaze_theme::color::RgbaColor::rgba(1.0, 1.0, 1.0, 0.10),
            danger: color(226, 107, 92),
            radius: 12.0,
            spacing: 8.0,
            elevation: 4.0,
            typography_scale: 1.0,
            resolved_palette: None,
        };
        self.paint_styled(
            &style,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
        )
    }
    pub fn paint_styled(&self, style: &ThemeStyle, bounds: Rect) -> DrawList {
        let mut list = DrawList::default();
        let palette = Palette::from_theme_style(style);
        list.push(DrawCommand::FillRect {
            rect: bounds,
            color: Palette::with_alpha(palette.scrim, 0.62),
            radius: 0.0,
        });
        let center = bounds.x + bounds.width * 0.5;
        push_centered_text(
            &mut list,
            style,
            center,
            self.error_shake_offset,
            self.clock.clone(),
            bounds.y + bounds.height * 0.25,
            56.0,
        );
        push_centered_text(
            &mut list,
            style,
            center,
            self.error_shake_offset,
            self.date.clone(),
            bounds.y + bounds.height * 0.30,
            16.0,
        );
        let card = Rect {
            x: center - 170.0,
            y: bounds.y + bounds.height * 0.37,
            width: 340.0,
            height: 220.0,
        };
        list.push(DrawCommand::Shadow {
            rect: card,
            color: Palette::with_alpha(palette.shadow, 0.34),
            blur: 32.0,
            offset_x: 0.0,
            offset_y: 8.0,
        });
        list.push_pill(
            card,
            20.0,
            Palette::with_alpha(palette.surface, 0.94),
            Some(palette.outline_variant),
        );
        let badge = Rect {
            x: center - 24.0,
            y: card.y + 16.0,
            width: 48.0,
            height: 48.0,
        };
        list.push_pill(badge, 24.0, palette.primary_container, None);
        list.push(DrawCommand::Icon {
            rect: Rect {
                x: center - 12.0,
                y: badge.y + 12.0,
                width: 24.0,
                height: 24.0,
            },
            name: "user".to_owned(),
            color: palette.on_primary_container,
        });
        push_centered_text(
            &mut list,
            style,
            center,
            0.0,
            self.user_name.clone(),
            card.y + 72.0,
            17.0,
        );
        if self.caps_lock {
            push_centered_text(
                &mut list,
                style,
                center,
                0.0,
                "Caps Lock is on".to_owned(),
                card.y - 20.0,
                13.0,
            );
        }
        let input = Rect {
            x: card.x + 24.0,
            y: card.y + 100.0,
            width: card.width - 48.0,
            height: 42.0,
        };
        list.push(DrawCommand::FillRect {
            rect: input,
            color: palette.surface_container,
            radius: 21.0,
        });
        list.push(DrawCommand::StrokeRect {
            rect: input,
            color: if self.auth_state == AuthState::Idle {
                palette.primary
            } else {
                palette.outline_variant
            },
            width: 1.0,
            radius: 21.0,
        });
        let masked = self.password_mask();
        push_centered_text(
            &mut list,
            style,
            center,
            self.error_shake_offset,
            if masked.is_empty() {
                "Password".to_owned()
            } else {
                masked
            },
            input.y + 12.0,
            15.0,
        );
        let status = if self.authenticating || self.auth_state == AuthState::Authenticating {
            "Authenticating"
        } else {
            match self.auth_state {
                AuthState::Idle => "Enter to unlock",
                AuthState::Authenticating => "Authenticating",
                AuthState::Failed => "Authentication failed",
                AuthState::FingerprintPrompt => "Use fingerprint",
            }
        };
        push_centered_text(
            &mut list,
            style,
            center,
            0.0,
            status.to_owned(),
            card.y + 164.0,
            12.0,
        );
        if self.auth_state == AuthState::Failed {
            list.push(DrawCommand::Text {
                origin: Point {
                    x: card.x + 18.0,
                    y: card.y + 162.0,
                },
                text: if self.error_text.is_empty() {
                    status.to_owned()
                } else {
                    self.error_text.clone()
                },
                color: palette.error,
                size: 12.0,
            });
        }
        for (index, (name, icon)) in [
            ("Suspend", "moon"),
            ("Reboot", "refresh"),
            ("Shutdown", "power"),
        ]
        .iter()
        .enumerate()
        {
            let x = center + (index as f32 - 1.0) * 64.0;
            list.push(DrawCommand::Icon {
                rect: Rect {
                    x: x - 10.0,
                    y: bounds.y + bounds.height - 56.0,
                    width: 20.0,
                    height: 20.0,
                },
                name: (*icon).to_owned(),
                color: palette.on_surface_variant,
            });
            list.push(DrawCommand::Text {
                origin: Point {
                    x: x - 24.0,
                    y: bounds.y + bounds.height - 20.0,
                },
                text: (*name).to_owned(),
                color: style.muted,
                size: 10.0,
            });
        }
        if let Some(percent) = self.battery_percent {
            let charging = if self.battery_charging {
                " Charging"
            } else {
                ""
            };
            list.push(DrawCommand::Text {
                origin: Point {
                    x: bounds.x + bounds.width - 150.0,
                    y: bounds.y + 32.0,
                },
                text: format!("Battery: {percent}%{charging}"),
                color: style.text,
                size: 13.0,
            });
        }
        if !self.media_summary.is_empty() {
            list.push(DrawCommand::Text {
                origin: Point {
                    x: bounds.x + 40.0,
                    y: bounds.y + bounds.height - 76.0,
                },
                text: self.media_summary.clone(),
                color: style.text,
                size: 13.0,
            });
        }
        let unlock = unlock_rect(bounds);
        list.push(DrawCommand::FillRect {
            rect: unlock,
            color: palette.primary,
            radius: 8.0,
        });
        push_centered_text(
            &mut list,
            style,
            center,
            0.0,
            "Unlock".to_owned(),
            unlock.y + 10.0,
            14.0,
        );
        for (index, action) in self.media_controls.iter().enumerate() {
            list.push(DrawCommand::Text {
                origin: Point {
                    x: bounds.x + 40.0 + index as f32 * 72.0,
                    y: bounds.y + bounds.height - 48.0,
                },
                text: action.clone(),
                color: style.text,
                size: 16.0,
            });
        }
        list
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, DrawList) {
        (UiRoot::new(), self.paint_styled(style, bounds))
    }
}

fn unlock_rect(bounds: Rect) -> Rect {
    Rect {
        x: bounds.x + bounds.width * 0.5 - 64.0,
        y: bounds.y + bounds.height * 0.37 + 220.0 - 42.0,
        width: 128.0,
        height: 32.0,
    }
}

fn push_centered_text(
    list: &mut DrawList,
    style: &ThemeStyle,
    center: f32,
    offset: f32,
    text: String,
    y: f32,
    size: f32,
) {
    list.push(DrawCommand::Text {
        origin: Point {
            x: center - text.chars().count() as f32 * size * 0.25 + offset,
            y,
        },
        text,
        color: style.text,
        size,
    });
}
fn color(r: u8, g: u8, b: u8) -> kaze_theme::color::RgbaColor {
    kaze_theme::color::RgbaColor {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_lock_and_authenticating_status_render() {
        let view = LockScreenView {
            caps_lock: true,
            authenticating: true,
            ..LockScreenView::default()
        };
        let rendered = format!("{:?}", view.paint());
        assert!(rendered.contains("Caps Lock is on"));
        assert!(rendered.contains("Authenticating"));
    }
}
