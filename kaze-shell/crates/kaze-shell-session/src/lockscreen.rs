use crate::SecretString;
use kaze_ui::input::InputEvent;
use kaze_ui::{DrawCommand, DrawList, Palette, Point, Rect, ThemeStyle, UiRoot};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthState {
    #[default]
    Idle,
    Authenticating,
    Failed,
    FingerprintPrompt,
}

#[derive(Clone, PartialEq, Eq)]
pub enum LockScreenAction {
    SubmitPassword(String),
    Suspend,
    Reboot,
    Shutdown,
}

impl fmt::Debug for LockScreenAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmitPassword(_) => f
                .debug_tuple("SubmitPassword")
                .field(&"[REDACTED]")
                .finish(),
            Self::Suspend => f.write_str("Suspend"),
            Self::Reboot => f.write_str("Reboot"),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum LockAction {
    SubmitPassword(String),
    Media(String),
}

impl fmt::Debug for LockAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmitPassword(_) => f
                .debug_tuple("SubmitPassword")
                .field(&"[REDACTED]")
                .finish(),
            Self::Media(action) => f.debug_tuple("Media").field(action).finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockScreenHit {
    Unlock,
    Suspend,
    Reboot,
    Shutdown,
}

#[derive(Default)]
pub struct LockScreenView {
    pub clock: String,
    pub date: String,
    pub user_name: String,
    pub auth_state: AuthState,
    pub error_shake_offset: f32,
    password: SecretString,
    error_text: String,
    pub media_controls: Vec<String>,
    pub caps_lock: bool,
    pub authenticating: bool,
    pub password_revealed: bool,
    pub fingerprint_status: String,
    pub fingerprint_error: bool,
    pub keyboard_layouts: Vec<String>,
    pub keyboard_layout_index: usize,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub media_summary: String,
    pressed_hit: Option<LockScreenHit>,
}

impl LockScreenView {
    pub fn handle_input(&mut self, event: &InputEvent, bounds: Rect) -> Option<LockScreenAction> {
        match event {
            InputEvent::TextInput(kaze_ui::input::TextEvent::DeleteSurrounding {
                before_bytes,
                ..
            }) => {
                if self.auth_state == AuthState::Authenticating || self.authenticating {
                    return None;
                }
                if self.auth_state == AuthState::Failed {
                    self.auth_state = AuthState::Idle;
                    self.error_text.clear();
                    self.error_shake_offset = 0.0;
                }
                let mut start = self.password.len().saturating_sub(*before_bytes);
                while start > 0 && !self.password.is_char_boundary(start) {
                    start -= 1;
                }
                self.password.truncate(start);
                None
            }
            InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(text))
            | InputEvent::TextInput(kaze_ui::input::TextEvent::Paste(text)) => {
                if self.auth_state == AuthState::Authenticating || self.authenticating {
                    return None;
                }
                if self.auth_state == AuthState::Failed {
                    self.auth_state = AuthState::Idle;
                    self.error_text.clear();
                    self.error_shake_offset = 0.0;
                }
                self.password.push_filtered(text);
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "Backspace" | "BackSpace" => {
                    if self.auth_state == AuthState::Authenticating || self.authenticating {
                        return None;
                    }
                    if self.auth_state == AuthState::Failed {
                        self.auth_state = AuthState::Idle;
                        self.error_text.clear();
                        self.error_shake_offset = 0.0;
                    }
                    self.password.pop();
                    None
                }
                "Escape" => {
                    if self.auth_state == AuthState::Failed {
                        self.auth_state = AuthState::Idle;
                        self.error_text.clear();
                        self.error_shake_offset = 0.0;
                    }
                    self.clear_password();
                    None
                }
                "u" | "U" if modifiers.control => {
                    if self.auth_state == AuthState::Failed {
                        self.auth_state = AuthState::Idle;
                        self.error_text.clear();
                        self.error_shake_offset = 0.0;
                    }
                    self.clear_password();
                    None
                }
                "Enter" | "Return" | "KP_Enter"
                    if !self.password.is_empty()
                        && self.auth_state != AuthState::Authenticating
                        && !self.authenticating =>
                {
                    let password = self.password.take();
                    self.password_revealed = false;
                    self.auth_state = AuthState::Authenticating;
                    self.authenticating = true;
                    self.error_text.clear();
                    Some(LockScreenAction::SubmitPassword(password))
                }
                _ => None,
            },
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                self.pressed_hit = lockscreen_hit_at(*position, bounds);
                None
            }
            InputEvent::Release { position, button } if *button == 1 || *button == 0x110 => {
                let pressed = self.pressed_hit.take();
                let hit = lockscreen_hit_at(*position, bounds);
                match (pressed, hit) {
                    (Some(LockScreenHit::Unlock), Some(LockScreenHit::Unlock))
                        if !self.password.is_empty()
                            && self.auth_state != AuthState::Authenticating
                            && !self.authenticating =>
                    {
                        let password = self.password.take();
                        self.password_revealed = false;
                        self.auth_state = AuthState::Authenticating;
                        self.authenticating = true;
                        self.error_text.clear();
                        Some(LockScreenAction::SubmitPassword(password))
                    }
                    (Some(LockScreenHit::Suspend), Some(LockScreenHit::Suspend)) => {
                        self.clear_password();
                        Some(LockScreenAction::Suspend)
                    }
                    (Some(LockScreenHit::Reboot), Some(LockScreenHit::Reboot)) => {
                        self.clear_password();
                        Some(LockScreenAction::Reboot)
                    }
                    (Some(LockScreenHit::Shutdown), Some(LockScreenHit::Shutdown)) => {
                        self.clear_password();
                        Some(LockScreenAction::Shutdown)
                    }
                    _ => None,
                }
            }
            InputEvent::Leave => {
                self.pressed_hit = None;
                None
            }
            _ => None,
        }
    }
    pub fn set_auth_failed(&mut self, message: impl Into<String>) {
        self.auth_state = AuthState::Failed;
        self.authenticating = false;
        self.error_shake_offset = 8.0;
        self.error_text = message.into();
        self.clear_password();
    }
    pub fn reset_for_lock(&mut self) {
        self.auth_state = AuthState::Idle;
        self.authenticating = false;
        self.password_revealed = false;
        self.fingerprint_status.clear();
        self.fingerprint_error = false;
        self.error_shake_offset = 0.0;
        self.error_text.clear();
        self.pressed_hit = None;
        self.clear_password();
    }
    pub fn set_fingerprint_status(&mut self, localized: impl Into<String>, is_error: bool) {
        self.fingerprint_status = localized.into();
        self.fingerprint_error = is_error;
    }
    pub fn clear_fingerprint_status(&mut self) {
        self.fingerprint_status.clear();
        self.fingerprint_error = false;
    }
    pub fn current_keyboard_layout(&self) -> Option<&str> {
        if self.keyboard_layouts.is_empty() {
            return None;
        }
        let idx = self.keyboard_layout_index % self.keyboard_layouts.len();
        self.keyboard_layouts
            .get(idx)
            .map(String::as_str)
            .filter(|layout| !layout.is_empty())
    }
    pub fn can_cycle_keyboard_layout(&self) -> bool {
        self.keyboard_layouts.len() > 1
    }
    pub fn cycle_keyboard_layout(&mut self) -> Option<&str> {
        if self.keyboard_layouts.len() <= 1 {
            return None;
        }
        self.keyboard_layout_index = (self.keyboard_layout_index % self.keyboard_layouts.len() + 1)
            % self.keyboard_layouts.len();
        self.current_keyboard_layout()
    }
    pub fn handle_keyboard_layout_press(&mut self, position: Point, bounds: Rect) -> Option<&str> {
        let layout = self.current_keyboard_layout()?;
        let chip = keyboard_layout_chip_rect(bounds, layout);
        if chip.contains(position) {
            self.cycle_keyboard_layout()
        } else {
            None
        }
    }
    pub fn error_text(&self) -> &str {
        &self.error_text
    }
    pub fn password_text(&self) -> &str {
        self.password.as_str()
    }
    pub fn set_password(&mut self, password: &str) {
        self.password.set(password);
    }
    pub fn password_mask(&self) -> String {
        "*".repeat(self.password.chars_count())
    }
    pub fn submit(&mut self) -> Option<LockAction> {
        if self.password.is_empty()
            || self.auth_state == AuthState::Authenticating
            || self.authenticating
        {
            return None;
        }
        let password = self.password.take();
        self.password_revealed = false;
        self.auth_state = AuthState::Authenticating;
        self.authenticating = true;
        self.error_text.clear();
        Some(LockAction::SubmitPassword(password))
    }
    pub fn authentication_failed(&mut self) {
        self.auth_state = AuthState::Failed;
        self.authenticating = false;
        self.error_shake_offset = 8.0;
        self.error_text.clear();
        self.clear_password();
    }
    pub fn clear_password(&mut self) {
        self.password.clear();
        self.password_revealed = false;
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
        let shake = if self.error_shake_offset.is_finite() {
            self.error_shake_offset
        } else {
            0.0
        };
        push_centered_text(
            &mut list,
            style,
            center,
            0.0,
            self.clock.clone(),
            bounds.y + bounds.height * 0.25,
            56.0,
        );
        push_centered_text(
            &mut list,
            style,
            center,
            0.0,
            self.date.clone(),
            bounds.y + bounds.height * 0.30,
            16.0,
        );
        let card = Rect {
            x: center - 170.0 + shake,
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
            x: center - 24.0 + shake,
            y: card.y + 16.0,
            width: 48.0,
            height: 48.0,
        };
        list.push_pill(badge, 24.0, palette.primary_container, None);
        list.push(DrawCommand::Icon {
            rect: Rect {
                x: center - 12.0 + shake,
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
            shake,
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
            shake,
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
        if !self.fingerprint_status.is_empty() {
            list.push(DrawCommand::Text {
                origin: Point {
                    x: card.x + 18.0,
                    y: card.y + 148.0,
                },
                text: self.fingerprint_status.clone(),
                color: if self.fingerprint_error {
                    palette.error
                } else {
                    style.muted
                },
                size: 12.0,
            });
        }
        if let Some(layout) = self.current_keyboard_layout() {
            let chip = keyboard_layout_chip_rect(bounds, layout);
            list.push_pill(
                chip,
                6.0,
                palette.surface_container_high,
                Some(palette.outline_variant),
            );
            list.push(DrawCommand::Text {
                origin: Point {
                    x: chip.x + 10.0,
                    y: chip.y + 17.0,
                },
                text: layout.to_owned(),
                color: style.text,
                size: 11.0,
            });
            list.push_hit("keyboard-layout", chip);
        }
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

fn lockscreen_hit_at(position: Point, bounds: Rect) -> Option<LockScreenHit> {
    if !bounds.contains(position) {
        return None;
    }
    if unlock_rect(bounds).contains(position) {
        Some(LockScreenHit::Unlock)
    } else if position.y >= bounds.y + bounds.height - 64.0 {
        let center = bounds.x + bounds.width * 0.5;
        if (position.x - (center - 64.0)).abs() <= 24.0 {
            Some(LockScreenHit::Suspend)
        } else if (position.x - center).abs() <= 24.0 {
            Some(LockScreenHit::Reboot)
        } else if (position.x - (center + 64.0)).abs() <= 24.0 {
            Some(LockScreenHit::Shutdown)
        } else {
            None
        }
    } else {
        None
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

fn keyboard_layout_chip_rect(bounds: Rect, layout: &str) -> Rect {
    let center = bounds.x + bounds.width * 0.5;
    let card_x = center - 170.0;
    let card_y = bounds.y + bounds.height * 0.37;
    let chip_w = (layout.chars().count() as f32 * 7.5 + 24.0).clamp(56.0, 140.0);
    Rect {
        x: card_x + 340.0 - chip_w - 14.0,
        y: card_y + 14.0,
        width: chip_w,
        height: 26.0,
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

    #[test]
    fn keyboard_layout_chip_hit_and_cycling_work() {
        let mut view = LockScreenView {
            keyboard_layouts: vec!["English (US)".to_owned(), "German".to_owned()],
            ..LockScreenView::default()
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        };
        let draw = view.paint_styled(&ThemeStyle::dark_default(), bounds);
        let hit = draw
            .hit_regions
            .iter()
            .find(|region| region.id == "keyboard-layout")
            .expect("keyboard-layout hit registered");
        let center = Point {
            x: hit.rect.x + hit.rect.width * 0.5,
            y: hit.rect.y + hit.rect.height * 0.5,
        };
        assert_eq!(
            view.handle_keyboard_layout_press(center, bounds),
            Some("German")
        );
        assert_eq!(view.current_keyboard_layout(), Some("German"));
        assert_eq!(
            view.handle_keyboard_layout_press(center, bounds),
            Some("English (US)")
        );
    }

    #[test]
    fn fingerprint_error_uses_error_color_and_shake_offsets_card() {
        let mut view = LockScreenView::default();
        view.set_fingerprint_status("Fingerprint did not match", true);
        view.set_auth_failed("Invalid password");
        let draw = view.paint();
        assert!(format!("{draw:?}").contains("Fingerprint did not match"));
        let shaken_card = draw.commands.iter().find_map(|cmd| match cmd {
            DrawCommand::FillRect { rect, radius, .. } if (*radius - 20.0).abs() < 0.01 => {
                Some(rect.x)
            }
            _ => None,
        });
        assert_eq!(shaken_card, Some(1920.0 * 0.5 - 170.0 + 8.0));
    }

    #[test]
    fn pointer_buttons_activate_only_on_release_inside_hit_rect() {
        let mut view = LockScreenView::default();
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        };
        view.set_password("secret");
        let unlock = unlock_rect(bounds);
        let inside = Point {
            x: unlock.x + 10.0,
            y: unlock.y + 10.0,
        };
        let outside = Point { x: 10.0, y: 10.0 };
        assert_eq!(
            view.handle_input(
                &InputEvent::Press {
                    position: inside,
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            view.handle_input(
                &InputEvent::Release {
                    position: outside,
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            view.handle_input(
                &InputEvent::Press {
                    position: inside,
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            view.handle_input(
                &InputEvent::Release {
                    position: inside,
                    button: 0x110
                },
                bounds
            ),
            Some(LockScreenAction::SubmitPassword("secret".to_owned()))
        );
        let suspend = Point {
            x: bounds.width * 0.5 - 64.0,
            y: bounds.height - 32.0,
        };
        assert_eq!(
            view.handle_input(
                &InputEvent::Press {
                    position: suspend,
                    button: 1
                },
                bounds
            ),
            None
        );
        assert_eq!(
            view.handle_input(
                &InputEvent::Release {
                    position: suspend,
                    button: 1
                },
                bounds
            ),
            Some(LockScreenAction::Suspend)
        );
    }

    #[test]
    fn lockscreen_redacts_action_debug_and_zeroizes_password_capacity() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let mut view = LockScreenView::default();
        view.set_password("lock-secret-12345");
        let _ = view.handle_input(
            &InputEvent::KeyPress {
                key: "BackSpace".to_owned(),
                modifiers: kaze_ui::input::Modifiers::default(),
            },
            bounds,
        );
        let _ = view.handle_input(
            &InputEvent::TextInput(kaze_ui::input::TextEvent::DeleteSurrounding {
                before_bytes: 4,
                after_bytes: 0,
            }),
            bounds,
        );
        view.password.assert_spare_capacity_zeroed();

        let screen_action = LockScreenAction::SubmitPassword("top-secret-pw".to_owned());
        let screen_dbg = format!("{screen_action:?}");
        assert!(screen_dbg.contains("REDACTED"));
        assert!(!screen_dbg.contains("top-secret-pw"));

        let lock_action = view.submit().expect("submit");
        let lock_dbg = format!("{lock_action:?}");
        assert!(lock_dbg.contains("REDACTED"));
        assert!(!lock_dbg.contains("lock-secret"));

        view.reset_for_lock();
        view.set_password("another-lock-secret");
        let cap = view.password.capacity();
        view.clear_password();
        assert_eq!(view.password.capacity(), cap);
        view.password.assert_spare_capacity_zeroed();
    }

    #[test]
    fn password_reveal_error_power_bounds_and_layout_index_are_hardened() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        };
        let mut view = LockScreenView::default();

        view.set_password("pw1");
        view.password_revealed = true;
        assert_eq!(
            view.handle_input(
                &InputEvent::KeyPress {
                    key: "Enter".to_owned(),
                    modifiers: kaze_ui::input::Modifiers::default(),
                },
                bounds
            ),
            Some(LockScreenAction::SubmitPassword("pw1".to_owned()))
        );
        assert!(!view.password_revealed);

        view.set_auth_failed("Invalid password");
        assert_eq!(view.error_text(), "Invalid password");
        view.password_revealed = true;
        view.authentication_failed();
        assert!(!view.password_revealed);
        assert!(view.error_text().is_empty());

        view.set_password("pw2");
        view.password_revealed = true;
        let unlock = unlock_rect(bounds);
        let unlock_pt = Point {
            x: unlock.x + 10.0,
            y: unlock.y + 10.0,
        };
        let _ = view.handle_input(
            &InputEvent::Press {
                position: unlock_pt,
                button: 1,
            },
            bounds,
        );
        assert_eq!(
            view.handle_input(
                &InputEvent::Release {
                    position: unlock_pt,
                    button: 1,
                },
                bounds
            ),
            Some(LockScreenAction::SubmitPassword("pw2".to_owned()))
        );
        assert!(!view.password_revealed);

        view.reset_for_lock();
        view.set_password("pw3");
        view.password_revealed = true;
        assert_eq!(
            view.submit(),
            Some(LockAction::SubmitPassword("pw3".to_owned()))
        );
        assert!(!view.password_revealed);

        view.reset_for_lock();
        view.set_password("pw4");
        view.password_revealed = true;
        let _ = view.handle_input(
            &InputEvent::KeyPress {
                key: "Escape".to_owned(),
                modifiers: kaze_ui::input::Modifiers::default(),
            },
            bounds,
        );
        assert!(!view.password_revealed);
        assert!(view.password_text().is_empty());

        view.set_password("pw5");
        view.password_revealed = true;
        let _ = view.handle_input(
            &InputEvent::KeyPress {
                key: "u".to_owned(),
                modifiers: kaze_ui::input::Modifiers {
                    control: true,
                    ..kaze_ui::input::Modifiers::default()
                },
            },
            bounds,
        );
        assert!(!view.password_revealed);
        assert!(view.password_text().is_empty());

        for (offset, expected) in [
            (-64.0, LockScreenAction::Suspend),
            (0.0, LockScreenAction::Reboot),
            (64.0, LockScreenAction::Shutdown),
        ] {
            view.set_password("secret-before-power");
            view.password_revealed = true;
            let pt = Point {
                x: bounds.width * 0.5 + offset,
                y: bounds.height - 20.0,
            };
            let _ = view.handle_input(
                &InputEvent::Press {
                    position: pt,
                    button: 1,
                },
                bounds,
            );
            assert_eq!(
                view.handle_input(
                    &InputEvent::Release {
                        position: pt,
                        button: 1,
                    },
                    bounds
                ),
                Some(expected)
            );
            assert!(!view.password_revealed);
            assert!(view.password_text().is_empty());
            view.password.assert_spare_capacity_zeroed();
        }

        let below_bounds = Point {
            x: bounds.width * 0.5,
            y: bounds.height + 200.0,
        };
        assert_eq!(lockscreen_hit_at(below_bounds, bounds), None);
        assert_eq!(
            lockscreen_hit_at(Point { x: 0.0, y: 0.0 }, Rect::default()),
            None
        );
        let short_bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 100.0,
        };
        let short_unlock = unlock_rect(short_bounds);
        assert_eq!(
            lockscreen_hit_at(
                Point {
                    x: short_unlock.x + 10.0,
                    y: short_unlock.y + 10.0,
                },
                short_bounds,
            ),
            None
        );

        view.keyboard_layouts = vec!["US".to_owned(), "DE".to_owned(), "FR".to_owned()];
        view.keyboard_layout_index = usize::MAX;
        assert!(view.current_keyboard_layout().is_some());
        assert!(view.cycle_keyboard_layout().is_some());
        view.keyboard_layouts.truncate(1);
        view.keyboard_layout_index = 5;
        assert_eq!(view.current_keyboard_layout(), Some("US"));
    }
}
