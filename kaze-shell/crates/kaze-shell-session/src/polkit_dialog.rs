use crate::SecretString;
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::{DrawCommand, DrawList, Palette, Point, Rect, ThemeStyle, UiRoot};
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub enum PolkitAction {
    Authenticate { identity: String, password: String },
    Cancel,
}

impl fmt::Debug for PolkitAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authenticate { identity, .. } => f
                .debug_struct("Authenticate")
                .field("identity", identity)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::Cancel => f.write_str("Cancel"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PolkitHit {
    Identity,
    Cancel,
    Authenticate,
}

#[derive(Default)]
pub struct PolkitDialog {
    pub action_message: String,
    pub echo: bool,
    pub identities: Vec<String>,
    selected: usize,
    password: SecretString,
    pub error_message: String,
    pressed_hit: Option<PolkitHit>,
}

impl PolkitDialog {
    pub fn select_identity(&mut self, index: usize) -> bool {
        if index < self.identities.len() {
            self.selected = index;
            true
        } else {
            false
        }
    }
    fn clamped_selected(&self) -> Option<usize> {
        (!self.identities.is_empty()).then(|| self.selected.min(self.identities.len() - 1))
    }
    pub fn selected_identity(&self) -> Option<&str> {
        self.clamped_selected()
            .and_then(|idx| self.identities.get(idx))
            .map(String::as_str)
    }
    pub fn set_password(&mut self, value: &str) {
        self.password.set(value);
    }
    pub fn password_mask(&self) -> String {
        if self.echo {
            self.password.as_str().to_owned()
        } else {
            "*".repeat(self.password.chars_count())
        }
    }
    pub fn key(&mut self, key: &str) -> Option<PolkitAction> {
        match key {
            "Escape" => Some(self.cancel()),
            "Tab" | "ArrowDown" | "Down" if !self.identities.is_empty() => {
                let cur = self.selected.min(self.identities.len() - 1);
                self.selected = (cur + 1) % self.identities.len();
                None
            }
            "ISO_Left_Tab" | "ArrowUp" | "Up" if !self.identities.is_empty() => {
                let cur = self.selected.min(self.identities.len() - 1);
                self.selected = cur.checked_sub(1).unwrap_or(self.identities.len() - 1);
                None
            }
            "Enter" | "Return" | "KP_Enter" => self.authenticate(),
            "Backspace" | "BackSpace" => {
                self.password.pop();
                None
            }
            _ => None,
        }
    }
    pub fn push_text(&mut self, text: &str) {
        self.password.push_filtered(text);
    }
    pub fn handle_input(&mut self, event: &InputEvent, bounds: Rect) -> Option<PolkitAction> {
        match event {
            InputEvent::TextInput(TextEvent::DeleteSurrounding { before_bytes, .. }) => {
                let mut start = self.password.len().saturating_sub(*before_bytes);
                while start > 0 && !self.password.is_char_boundary(start) {
                    start -= 1;
                }
                self.password.truncate(start);
                None
            }
            InputEvent::TextInput(TextEvent::Commit(text))
            | InputEvent::TextInput(TextEvent::Paste(text)) => {
                self.push_text(text);
                None
            }
            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                "u" | "U" if modifiers.control => {
                    self.password.clear();
                    None
                }
                "Tab" if modifiers.shift => self.key("ISO_Left_Tab"),
                _ => self.key(key),
            },
            InputEvent::Press { position, button } if *button == 1 || *button == 0x110 => {
                let (_, identity, cancel, authenticate) = button_rects(bounds);
                self.pressed_hit = if identity.contains(*position) {
                    Some(PolkitHit::Identity)
                } else if cancel.contains(*position) {
                    Some(PolkitHit::Cancel)
                } else if authenticate.contains(*position) {
                    Some(PolkitHit::Authenticate)
                } else {
                    None
                };
                None
            }
            InputEvent::Release { position, button } if *button == 1 || *button == 0x110 => {
                let pressed = self.pressed_hit.take();
                let (_, identity, cancel, authenticate) = button_rects(bounds);
                match pressed {
                    Some(PolkitHit::Identity) if identity.contains(*position) => {
                        if !self.identities.is_empty() {
                            let cur = self.selected.min(self.identities.len() - 1);
                            self.selected = (cur + 1) % self.identities.len();
                        }
                        None
                    }
                    Some(PolkitHit::Cancel) if cancel.contains(*position) => Some(self.cancel()),
                    Some(PolkitHit::Authenticate) if authenticate.contains(*position) => {
                        self.authenticate()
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
    pub fn authenticate(&mut self) -> Option<PolkitAction> {
        self.pressed_hit = None;
        if self.password.is_empty() {
            return None;
        }
        let Some(idx) = self.clamped_selected() else {
            self.password.clear();
            return None;
        };
        self.selected = idx;
        let identity = self.identities[idx].clone();
        let password = self.password.take();
        Some(PolkitAction::Authenticate { identity, password })
    }
    pub fn cancel(&mut self) -> PolkitAction {
        self.pressed_hit = None;
        self.password.clear();
        PolkitAction::Cancel
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, DrawList) {
        let mut root = UiRoot::new();
        let mut draw = DrawList::default();
        let panel = Rect {
            x: bounds.x + bounds.width * 0.15,
            y: bounds.y + bounds.height * 0.2,
            width: bounds.width * 0.7,
            height: bounds.height * 0.6,
        };
        draw.push(DrawCommand::FillRect {
            rect: bounds,
            color: Palette::with_alpha(Palette::from_theme_style(style).scrim, 0.62),
            radius: 0.0,
        });
        draw.push(DrawCommand::Shadow {
            rect: panel,
            color: Palette::with_alpha(Palette::from_theme_style(style).shadow, 0.32),
            blur: 32.0,
            offset_x: 0.0,
            offset_y: 8.0,
        });
        draw.push(DrawCommand::FillRect {
            rect: panel,
            color: Palette::with_alpha(style.surface, 0.94),
            radius: 20.0,
        });
        draw.push(DrawCommand::StrokeRect {
            rect: panel,
            color: style.outline,
            width: 1.0,
            radius: 20.0,
        });
        let label = |draw: &mut DrawList, x, y, text: String, size| {
            draw.push(DrawCommand::Text {
                origin: Point { x, y },
                text,
                color: style.text,
                size,
            })
        };
        label(
            &mut draw,
            panel.x + 24.0,
            panel.y + 32.0,
            "Authentication Required".to_owned(),
            20.0,
        );
        label(
            &mut draw,
            panel.x + 24.0,
            panel.y + 64.0,
            self.action_message.clone(),
            14.0,
        );
        label(
            &mut draw,
            panel.x + 24.0,
            panel.y + 96.0,
            self.selected_identity()
                .unwrap_or("Select identity")
                .to_owned(),
            14.0,
        );
        let (_, identity, cancel, authenticate) = button_rects(bounds);
        let input = Rect {
            x: panel.x + 24.0,
            y: panel.y + 116.0,
            width: panel.width - 48.0,
            height: 40.0,
        };
        draw.push(DrawCommand::FillRect {
            rect: input,
            color: Palette::with_alpha(style.surface_variant, 0.9),
            radius: 20.0,
        });
        draw.push(DrawCommand::StrokeRect {
            rect: input,
            color: style.outline,
            width: 1.0,
            radius: 20.0,
        });
        label(
            &mut draw,
            input.x + 10.0,
            input.y + 25.0,
            self.password_mask(),
            14.0,
        );
        let switch = identity;
        for (rect, text) in [
            (switch, "Switch Identity"),
            (cancel, "Cancel"),
            (authenticate, "Authenticate"),
        ] {
            draw.push(DrawCommand::FillRect {
                rect,
                color: if text == "Authenticate" {
                    style.primary
                } else {
                    style.surface_variant
                },
                radius: 12.0,
            });
            label(
                &mut draw,
                rect.x + 8.0,
                rect.y + (rect.height - 16.0) * 0.5 + 12.0,
                text.to_owned(),
                13.0,
            );
            let id = root.insert(kaze_ui::widget::Widget::new(
                kaze_ui::widget::WidgetKind::Button(text.to_owned()),
            ));
            root.set_rect(id, rect);
        }
        if !self.error_message.is_empty() {
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: panel.x + 24.0,
                    y: panel.y + panel.height - 72.0,
                },
                text: self.error_message.clone(),
                color: style.danger,
                size: 13.0,
            });
        }
        (root, draw)
    }
}

fn button_rects(bounds: Rect) -> (Rect, Rect, Rect, Rect) {
    let panel = Rect {
        x: bounds.x + bounds.width * 0.15,
        y: bounds.y + bounds.height * 0.2,
        width: bounds.width * 0.7,
        height: bounds.height * 0.6,
    };
    let y = panel.y + panel.height - 56.0;
    (
        panel,
        Rect {
            x: panel.x + 24.0,
            y: panel.y + 84.0,
            width: panel.width - 48.0,
            height: 32.0,
        },
        Rect {
            x: panel.x + panel.width - 212.0,
            y,
            width: 84.0,
            height: 36.0,
        },
        Rect {
            x: panel.x + panel.width - 116.0,
            y,
            width: 92.0,
            height: 36.0,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_cycle_submit_and_cancel_buttons_work() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let mut dialog = PolkitDialog {
            identities: vec!["alice".to_owned(), "admin".to_owned()],
            ..PolkitDialog::default()
        };
        assert_eq!(dialog.key("Tab"), None);
        assert_eq!(dialog.selected_identity(), Some("admin"));
        dialog.push_text("secret");
        let (_, identity, _, authenticate) = button_rects(bounds);
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point {
                        x: identity.x + 1.0,
                        y: identity.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point {
                        x: identity.x + 1.0,
                        y: identity.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(dialog.selected_identity(), Some("alice"));
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point {
                        x: authenticate.x + 1.0,
                        y: authenticate.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point {
                        x: bounds.x + 1.0,
                        y: bounds.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point {
                        x: authenticate.x + 1.0,
                        y: authenticate.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point {
                        x: authenticate.x + 1.0,
                        y: authenticate.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            Some(PolkitAction::Authenticate {
                identity: "alice".to_owned(),
                password: "secret".to_owned()
            })
        );
        let (_, _, cancel, _) = button_rects(bounds);
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Press {
                    position: Point {
                        x: cancel.x + 1.0,
                        y: cancel.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            None
        );
        assert_eq!(
            dialog.handle_input(
                &InputEvent::Release {
                    position: Point {
                        x: cancel.x + 1.0,
                        y: cancel.y + 1.0
                    },
                    button: 0x110
                },
                bounds
            ),
            Some(PolkitAction::Cancel)
        );
    }

    #[test]
    fn polkit_redacts_action_debug_and_zeroizes_password_capacity() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let mut dialog = PolkitDialog {
            identities: vec!["admin".to_owned()],
            ..PolkitDialog::default()
        };
        dialog.push_text("polkit-root-pw!");
        assert_eq!(dialog.key("BackSpace"), None);
        let _ = dialog.handle_input(
            &InputEvent::TextInput(TextEvent::DeleteSurrounding {
                before_bytes: 3,
                after_bytes: 0,
            }),
            bounds,
        );
        dialog.password.assert_spare_capacity_zeroed();

        let action = dialog.authenticate().expect("auth action");
        let debug = format!("{action:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("polkit-root"));

        dialog.set_password("second-polkit-secret");
        let cap = dialog.password.capacity();
        assert_eq!(dialog.cancel(), PolkitAction::Cancel);
        assert_eq!(dialog.password.capacity(), cap);
        dialog.password.assert_spare_capacity_zeroed();
    }

    #[test]
    fn polkit_clamps_shrunk_identities_and_supports_ctrl_u_and_shift_tab() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let mut dialog = PolkitDialog {
            identities: vec!["alice".to_owned(), "bob".to_owned(), "root".to_owned()],
            ..PolkitDialog::default()
        };
        assert!(dialog.select_identity(2));
        assert_eq!(dialog.selected_identity(), Some("root"));

        dialog.identities = vec!["root".to_owned()];
        assert_eq!(dialog.selected_identity(), Some("root"));
        assert_eq!(dialog.key("ArrowUp"), None);
        assert_eq!(dialog.selected_identity(), Some("root"));

        let (_, identity, _, _) = button_rects(bounds);
        let id_pt = Point {
            x: identity.x + 2.0,
            y: identity.y + 2.0,
        };
        dialog.selected = 99;
        let _ = dialog.handle_input(
            &InputEvent::Press {
                position: id_pt,
                button: 1,
            },
            bounds,
        );
        let _ = dialog.handle_input(
            &InputEvent::Release {
                position: id_pt,
                button: 1,
            },
            bounds,
        );
        assert_eq!(dialog.selected_identity(), Some("root"));

        dialog.identities = vec!["alice".to_owned(), "bob".to_owned(), "root".to_owned()];
        assert!(dialog.select_identity(0));
        let _ = dialog.handle_input(
            &InputEvent::KeyPress {
                key: "Tab".to_owned(),
                modifiers: kaze_ui::input::Modifiers {
                    shift: true,
                    ..kaze_ui::input::Modifiers::default()
                },
            },
            bounds,
        );
        assert_eq!(dialog.selected_identity(), Some("root"));
        assert_eq!(dialog.key("ISO_Left_Tab"), None);
        assert_eq!(dialog.selected_identity(), Some("bob"));

        dialog.set_password("secret-to-clear");
        let _ = dialog.handle_input(
            &InputEvent::KeyPress {
                key: "u".to_owned(),
                modifiers: kaze_ui::input::Modifiers {
                    control: true,
                    ..kaze_ui::input::Modifiers::default()
                },
            },
            bounds,
        );
        assert_eq!(dialog.password_mask(), "");
        dialog.password.assert_spare_capacity_zeroed();

        dialog.identities.clear();
        dialog.set_password("orphan-polkit-secret");
        assert_eq!(dialog.authenticate(), None);
        assert_eq!(dialog.password_mask(), "");
        dialog.password.assert_spare_capacity_zeroed();
    }
}
