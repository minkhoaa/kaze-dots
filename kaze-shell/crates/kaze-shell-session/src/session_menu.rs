use kaze_config::config_types::SessionPanelActionConfig;
use kaze_ui::input::InputEvent;
use kaze_ui::{DrawCommand, DrawList, Palette, Point, Rect, ThemeStyle, UiRoot};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Lock,
    Logout,
    Suspend,
    Hibernate,
    Reboot,
    RebootUefi,
    Shutdown,
    Command,
    Shell(String),
}

impl SessionAction {
    fn name(&self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Logout => "Logout",
            Self::Suspend => "Suspend",
            Self::Hibernate => "Hibernate",
            Self::Reboot => "Reboot",
            Self::RebootUefi => "Reboot to Firmware",
            Self::Shutdown => "Shutdown",
            Self::Command | Self::Shell(_) => "Custom command",
        }
    }
    fn icon(&self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Logout => "logout",
            Self::Suspend => "moon",
            Self::Hibernate => "snowflake",
            Self::Reboot | Self::RebootUefi => "refresh",
            Self::Shutdown => "power",
            Self::Command | Self::Shell(_) => "terminal-2",
        }
    }
    fn confirmed(&self) -> bool {
        !matches!(self, Self::Lock | Self::Suspend)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSessionAction {
    pub action: SessionAction,
    pub command: Option<String>,
    pub label: Option<String>,
    pub shortcut: Option<String>,
}

pub fn resolve_session_actions(
    configured: &[SessionPanelActionConfig],
    defaults: &[SessionPanelActionConfig],
) -> Vec<ResolvedSessionAction> {
    fn filtered(rows: &[SessionPanelActionConfig]) -> Vec<ResolvedSessionAction> {
        let explicit_suspend = rows
            .iter()
            .any(|row| row.enabled && row.action == "suspend");
        rows.iter()
            .filter_map(|row| {
                if !row.enabled
                    || row.action == "lock"
                    || row.action == "unknown"
                    || (row.action == "lock_and_suspend" && explicit_suspend)
                {
                    return None;
                }
                let action = match row.action.as_str() {
                    "logout" => SessionAction::Logout,
                    "suspend" | "lock_and_suspend" => SessionAction::Suspend,
                    "hibernate" => SessionAction::Hibernate,
                    "reboot" | "reboot_uefi" => SessionAction::Reboot,
                    "shutdown" => SessionAction::Shutdown,
                    "command" if row.command.as_deref().is_some_and(|v| !v.trim().is_empty()) => {
                        SessionAction::Command
                    }
                    _ => return None,
                };
                Some(ResolvedSessionAction {
                    action,
                    command: row.command.clone(),
                    label: row.label.clone(),
                    shortcut: row.lockscreen_shortcut.as_ref().map(|v| format!("{v:?}")),
                })
            })
            .collect()
    }
    let resolved = filtered(configured);
    if resolved.is_empty() {
        filtered(defaults)
    } else {
        resolved
    }
}

pub fn resolve_session_action_rows(
    configured: &[Value],
    defaults: &[Value],
) -> Result<Vec<Value>, String> {
    fn filtered(rows: &[Value]) -> Result<Vec<Value>, String> {
        let explicit_suspend = rows.iter().any(|row| {
            row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                && row.get("action").and_then(Value::as_str) == Some("suspend")
        });
        let mut result = Vec::new();
        for row in rows {
            let action = row
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| "action row requires string action".to_string())?;
            let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let command = match row.get("command") {
                None | Some(Value::Null) => None,
                Some(Value::String(value)) => Some(value.as_str()),
                _ => return Err("command must be string".to_string()),
            };
            if !enabled
                || !matches!(
                    action,
                    "lock"
                        | "logout"
                        | "suspend"
                        | "hibernate"
                        | "lock_and_suspend"
                        | "reboot"
                        | "reboot_uefi"
                        | "shutdown"
                        | "command"
                )
                || action == "lock"
                || (action == "command" && command.is_none_or(|value| value.trim().is_empty()))
                || (action == "lock_and_suspend" && explicit_suspend)
            {
                continue;
            }
            for key in ["label", "glyph"] {
                if row
                    .get(key)
                    .is_some_and(|value| !value.is_null() && !value.is_string())
                {
                    return Err(format!("{key} must be string"));
                }
            }
            result.push(json!({
                "action": action,
                "enabled": enabled,
                "command": command.unwrap_or_default(),
                "label": row.get("label").cloned().unwrap_or(Value::Null),
                "glyph": row.get("glyph").cloned().unwrap_or(Value::Null)
            }));
        }
        Ok(result)
    }

    let result = filtered(configured)?;
    if result.is_empty() {
        filtered(defaults)
    } else {
        Ok(result)
    }
}

#[derive(Clone, Debug)]
pub struct SessionMenu {
    actions: Vec<SessionAction>,
    selected: usize,
    confirming: bool,
    pub require_confirmation: bool,
    pub pending_confirm: Option<SessionAction>,
    pressed_index: Option<usize>,
}

impl Default for SessionMenu {
    fn default() -> Self {
        Self {
            actions: vec![
                SessionAction::Lock,
                SessionAction::Suspend,
                SessionAction::Logout,
                SessionAction::Hibernate,
                SessionAction::Reboot,
                SessionAction::Shutdown,
            ],
            selected: 0,
            confirming: false,
            require_confirmation: false,
            pending_confirm: None,
            pressed_index: None,
        }
    }
}

impl SessionMenu {
    pub fn selected(&self) -> SessionAction {
        self.actions
            .get(self.selected)
            .cloned()
            .unwrap_or(SessionAction::Lock)
    }
    pub fn selected_index(&self) -> usize {
        self.selected
    }
    pub fn confirming(&self) -> bool {
        self.confirming
    }
    pub fn cancel_confirmation(&mut self) {
        self.confirming = false;
        self.pending_confirm = None;
    }
    pub fn arm_confirmation(&mut self, action: SessionAction) {
        if let Some(index) = self.actions.iter().position(|item| *item == action) {
            self.selected = index;
        }
        self.confirming = true;
        self.pending_confirm = Some(action);
    }
    fn select(&mut self, index: usize) {
        if self.selected != index {
            self.cancel_confirmation();
            self.selected = index;
        }
    }

    pub fn key(&mut self, key: &str) -> Option<SessionAction> {
        let count = self.actions.len();
        if count == 0 {
            self.cancel_confirmation();
            return None;
        }
        match key {
            "ArrowDown" | "Down" | "Tab" | "Right" => self.select((self.selected + 1) % count),
            "ArrowUp" | "Up" | "Left" | "ISO_Left_Tab" => {
                self.select(self.selected.checked_sub(1).unwrap_or(count - 1))
            }
            "Home" => self.select(0),
            "End" => self.select(count - 1),
            "Escape" => self.cancel_confirmation(),
            "Enter" | "Return" | "KP_Enter" if self.confirming => return self.confirm(true),
            "Enter" | "Return" | "KP_Enter" => return self.activate(self.selected()),
            _ => {}
        }
        None
    }
    pub fn activate(&mut self, action: SessionAction) -> Option<SessionAction> {
        if let Some(index) = self.actions.iter().position(|item| *item == action) {
            self.selected = index;
        }
        if self.require_confirmation && action.confirmed() {
            self.confirming = true;
            self.pending_confirm = Some(action);
            None
        } else {
            self.confirming = false;
            self.pending_confirm = None;
            Some(action)
        }
    }
    pub fn confirm(&mut self, accepted: bool) -> Option<SessionAction> {
        let pending = self.pending_confirm.take();
        let confirmed = self.confirming && accepted;
        self.confirming = false;
        pending.filter(|action| confirmed && self.actions.get(self.selected) == Some(action))
    }
    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> Option<SessionAction> {
        let (panel, cards) = card_rects(bounds);
        match event {
            InputEvent::Move(point) => {
                if panel.contains(point) {
                    if let Some(index) = cards.iter().position(|rect| rect.contains(point)) {
                        self.select(index);
                    }
                }
                None
            }
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                self.pressed_index = if panel.contains(position) {
                    cards.iter().position(|rect| rect.contains(position))
                } else {
                    None
                };
                if let Some(index) = self.pressed_index {
                    self.select(index);
                }
                None
            }
            InputEvent::Release { position, button } if button == 1 || button == 0x110 => {
                let pressed = self.pressed_index.take();
                if panel.contains(position) {
                    if let Some(index) = cards.iter().position(|rect| rect.contains(position)) {
                        self.select(index);
                        if pressed == Some(index) {
                            return self
                                .actions
                                .get(index)
                                .cloned()
                                .and_then(|action| self.activate(action));
                        }
                    }
                }
                None
            }
            InputEvent::Leave => {
                self.pressed_index = None;
                None
            }
            _ => None,
        }
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, DrawList) {
        let mut draw = DrawList::default();
        let palette = Palette::from_theme_style(style);
        let (panel, cards) = card_rects(bounds);
        draw.push(DrawCommand::Shadow {
            rect: panel,
            color: Palette::with_alpha(palette.shadow, 0.28),
            blur: 32.0,
            offset_x: 0.0,
            offset_y: 8.0,
        });
        draw.push_pill(
            panel,
            20.0,
            Palette::with_alpha(palette.surface, 0.94),
            Some(palette.outline_variant),
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: panel.x + 24.0,
                y: panel.y + 16.0,
            },
            text: "Session".to_owned(),
            color: style.text,
            size: 22.0,
        });
        draw.push(DrawCommand::Text {
            origin: Point {
                x: panel.x + panel.width - 100.0,
                y: panel.y + 22.0,
            },
            text: "Esc to close".to_owned(),
            color: style.muted,
            size: 12.0,
        });
        for (index, (action, rect)) in self.actions.iter().zip(cards).enumerate() {
            let selected = index == self.selected;
            let fill = if matches!(action, SessionAction::Reboot | SessionAction::Shutdown) {
                Palette::with_alpha(palette.error, 0.12)
            } else if selected {
                palette.hover
            } else {
                palette.surface_container
            };
            draw.push_pill(
                rect,
                12.0,
                fill,
                Some(if selected {
                    palette.primary
                } else {
                    palette.outline_variant
                }),
            );
            let badge = Rect {
                x: rect.x + rect.width * 0.5 - 23.0,
                y: rect.y + 12.0,
                width: 46.0,
                height: 46.0,
            };
            let danger = matches!(action, SessionAction::Shutdown | SessionAction::Reboot);
            draw.push_pill(
                badge,
                23.0,
                if danger {
                    Palette::with_alpha(palette.error, 0.18)
                } else if selected {
                    Palette::with_alpha(palette.primary, 0.16)
                } else {
                    palette.surface_container_highest
                },
                None,
            );
            draw.push(DrawCommand::Icon {
                rect: Rect {
                    x: badge.x + 12.0,
                    y: badge.y + 12.0,
                    width: 22.0,
                    height: 22.0,
                },
                name: action.icon().to_owned(),
                color: if danger {
                    palette.error
                } else if selected {
                    palette.primary
                } else {
                    palette.on_surface
                },
            });
            let label = action.name();
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + (rect.width - label.len() as f32 * 7.5).max(8.0) * 0.5,
                    y: badge.y + badge.height + 10.0,
                },
                text: label.to_owned(),
                color: style.text,
                size: 14.0,
            });
            draw.push_hit(format!("action-{index}"), rect);
        }
        if self.confirming {
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: panel.x + 20.0,
                    y: panel.y + panel.height - 10.0,
                },
                text: format!(
                    "Confirm {}? Enter to proceed, Escape to cancel",
                    self.pending_confirm
                        .clone()
                        .unwrap_or_else(|| self.selected())
                        .name()
                ),
                color: style.danger,
                size: 13.0,
            });
        }
        (UiRoot::new(), draw)
    }
}

fn card_rects(bounds: Rect) -> (Rect, [Rect; 6]) {
    let width = 3.0_f32
        .mul_add(150.0, 64.0)
        .min(bounds.width - 32.0)
        .max(0.0);
    let height = 2.0_f32
        .mul_add(112.0, 104.0)
        .min(bounds.height - 32.0)
        .max(0.0);
    let panel = Rect {
        x: bounds.x + (bounds.width - width) * 0.5,
        y: bounds.y + (bounds.height - height) * 0.5,
        width,
        height,
    };
    let gap = 12.0;
    let card_width = (panel.width - 48.0 - gap * 2.0) / 3.0;
    let card_height = (panel.height - 92.0 - gap) / 2.0;
    let cards = std::array::from_fn(|index| Rect {
        x: panel.x + 24.0 + (index % 3) as f32 * (card_width + gap),
        y: panel.y + 60.0 + (index / 3) as f32 * (card_height + gap),
        width: card_width,
        height: card_height,
    });
    (panel, cards)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_and_navigation_work_with_wayland_left_button() {
        let mut menu = SessionMenu {
            require_confirmation: true,
            ..SessionMenu::default()
        };
        for key in ["l", "e", "s", "h", "r", "p"] {
            assert_eq!(menu.key(key), None);
            assert!(!menu.confirming());
        }
        assert_eq!(menu.activate(SessionAction::Reboot), None);
        assert_eq!(menu.pending_confirm, Some(SessionAction::Reboot));
        assert_eq!(menu.key("Return"), Some(SessionAction::Reboot));
        assert_eq!(menu.key("End"), None);
        assert_eq!(menu.key("Enter"), None);
        assert_eq!(menu.pending_confirm, Some(SessionAction::Shutdown));
        assert_eq!(menu.key("Home"), None);
        assert!(!menu.confirming());
        assert_eq!(menu.key("Enter"), Some(SessionAction::Lock));
        menu.require_confirmation = false;

        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0,
        };
        let (_, cards) = card_rects(bounds);
        assert_eq!(
            menu.handle_pointer(
                InputEvent::Press {
                    position: Point {
                        x: cards[2].x + 2.0,
                        y: cards[2].y + 2.0,
                    },
                    button: 0x110,
                },
                bounds,
            ),
            None
        );
        assert_eq!(
            menu.handle_pointer(
                InputEvent::Release {
                    position: Point {
                        x: cards[0].x + 2.0,
                        y: cards[0].y + 2.0,
                    },
                    button: 0x110,
                },
                bounds,
            ),
            None
        );
        assert_eq!(
            menu.handle_pointer(
                InputEvent::Press {
                    position: Point {
                        x: cards[2].x + 2.0,
                        y: cards[2].y + 2.0,
                    },
                    button: 0x110,
                },
                bounds,
            ),
            None
        );
        let action = menu.handle_pointer(
            InputEvent::Release {
                position: Point {
                    x: cards[2].x + 2.0,
                    y: cards[2].y + 2.0,
                },
                button: 0x110,
            },
            bounds,
        );
        assert_eq!(action, Some(SessionAction::Logout));
    }

    #[test]
    fn non_confirmed_activation_clears_armed_confirmation_and_rows_preserve_hibernate_and_null() {
        let mut menu = SessionMenu {
            require_confirmation: true,
            ..SessionMenu::default()
        };
        assert_eq!(menu.activate(SessionAction::Reboot), None);
        assert!(menu.confirming());
        assert_eq!(menu.pending_confirm, Some(SessionAction::Reboot));

        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0,
        };
        let (_, cards) = card_rects(bounds);
        let lock_pt = Point {
            x: cards[0].x + 2.0,
            y: cards[0].y + 2.0,
        };
        assert_eq!(
            menu.handle_pointer(
                InputEvent::Press {
                    position: lock_pt,
                    button: 1,
                },
                bounds,
            ),
            None
        );
        assert_eq!(
            menu.handle_pointer(
                InputEvent::Release {
                    position: lock_pt,
                    button: 1,
                },
                bounds,
            ),
            Some(SessionAction::Lock)
        );
        assert!(!menu.confirming());
        assert_eq!(menu.pending_confirm, None);
        assert_eq!(menu.key("Enter"), Some(SessionAction::Lock));

        let rows = vec![
            json!({ "action": "hibernate", "enabled": true }),
            json!({ "action": "reboot", "enabled": true, "label": Value::Null, "glyph": Value::Null }),
        ];
        let resolved = resolve_session_action_rows(&rows, &[]).expect("resolved rows");
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0]["action"], "hibernate");
        let second = resolve_session_action_rows(&resolved, &[]).expect("idempotent rows");
        assert_eq!(second, resolved);
    }
}
