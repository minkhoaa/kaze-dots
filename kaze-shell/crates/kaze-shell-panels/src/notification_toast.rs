use kaze_notification::{
    notification::{Notification, Urgency},
    notification_manager::NotificationManager,
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    kit_controls::TextInput,
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    UiRoot,
};

#[derive(Clone, Debug)]
pub struct ToastReplyState {
    pub target_id: Option<u32>,
    pub input: TextInput,
    pub preedit: String,
}

impl Default for ToastReplyState {
    fn default() -> Self {
        Self {
            target_id: None,
            input: TextInput::new(""),
            preedit: String::new(),
        }
    }
}

impl ToastReplyState {
    pub fn open(&mut self, notification_id: u32, now_ms: u64) {
        self.target_id = Some(notification_id);
        self.input.enabled = true;
        self.input.set_value("");
        self.preedit.clear();
        self.input.focus(true, now_ms);
    }

    pub fn close(&mut self) {
        self.target_id = None;
        self.input.set_value("");
        self.preedit.clear();
        self.input.focus(false, 0);
    }

    pub fn display_text(&self) -> String {
        if self.preedit.is_empty() {
            return self.input.value().to_owned();
        }
        let val = self.input.value();
        let at = self.input.cursor().min(val.len());
        format!("{}{}{}", &val[..at], self.preedit, &val[at..])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationAction {
    Dismiss(u32),
    Invoke(u32, String),
    ClearAll,
    ToggleDnd(bool),
}
#[derive(Clone, Debug, Default)]
pub struct NotificationToast {
    pub items: Vec<Notification>,
    pub dnd: bool,
    toast_hit_targets: Vec<(Rect, NotificationAction)>,
}
impl NotificationToast {
    pub fn from_manager(manager: &NotificationManager) -> Self {
        Self {
            items: manager.all().iter().cloned().collect(),
            dnd: manager.dnd(),
            toast_hit_targets: Vec::new(),
        }
    }
    pub fn apply(
        &mut self,
        manager: &mut NotificationManager,
        action: &NotificationAction,
    ) -> bool {
        match action {
            NotificationAction::Dismiss(id) => {
                manager.close(*id, kaze_notification::notification::CloseReason::Dismissed)
            }
            NotificationAction::Invoke(id, key) => manager.invoke_action(*id, key, "", true),
            NotificationAction::ClearAll => {
                let ids: Vec<u32> = manager.all().iter().map(|item| item.id).collect();
                for id in ids {
                    manager.close(id, kaze_notification::notification::CloseReason::Dismissed);
                }
                true
            }
            NotificationAction::ToggleDnd(value) => {
                manager.set_dnd(*value);
                true
            }
        }
    }
    pub fn apply_reply(
        &mut self,
        manager: &mut NotificationManager,
        id: u32,
        text: &str,
        token: &str,
        close: bool,
    ) -> bool {
        let sent = manager.invoke_reply(id, text, token, close);
        if sent && close {
            self.dismiss(id);
        }
        sent
    }
    pub fn push(&mut self, notification: Notification) {
        self.items.push(notification);
    }
    pub fn paint_floating_stack(
        &mut self,
        style: &ThemeStyle,
        width: f32,
        max_visible: usize,
    ) -> Option<(kaze_ui::DrawList, u32)> {
        self.toast_hit_targets.clear();
        if self.dnd {
            return None;
        }
        let now = std::time::Instant::now();
        let active: Vec<Notification> = self
            .items
            .iter()
            .filter(|item| item.expiry_time.is_none_or(|deadline| deadline > now))
            .take(max_visible)
            .cloned()
            .collect();
        if active.is_empty() {
            return None;
        }
        let card_width = width.max(160.0);
        let card_height = 96.0;
        let gap = 10.0;
        let mut draw = kaze_ui::DrawList::default();
        for (index, item) in active.iter().enumerate() {
            let y = index as f32 * (card_height + gap);
            let card = Rect {
                x: 0.0,
                y,
                width: card_width,
                height: card_height,
            };
            draw.push(DrawCommand::Shadow {
                rect: card,
                color: style.outline,
                blur: 12.0,
                offset_x: 0.0,
                offset_y: 3.0,
            });
            draw.push_pill(card, style.radius, style.surface, Some(style.outline));
            draw.push(DrawCommand::FillRect {
                rect: Rect { width: 4.0, ..card },
                color: Self::urgency_color(item.data.urgency, style),
                radius: 2.0,
            });
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: 14.0,
                    y: y + 12.0,
                },
                text: item.data.summary.clone(),
                color: style.text,
                size: 14.0,
            });
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: 14.0,
                    y: y + 36.0,
                },
                text: item.data.body.clone(),
                color: style.muted,
                size: 12.0,
            });
            let dismiss = Rect {
                x: (card_width - 32.0).max(4.0),
                y: y + 6.0,
                width: 24.0,
                height: 24.0,
            };
            draw.push_hit(format!("toast-dismiss:{}", item.id), dismiss);
            draw.push(DrawCommand::Icon {
                rect: dismiss,
                name: "x".into(),
                color: style.muted,
            });
            self.toast_hit_targets
                .push((dismiss, NotificationAction::Dismiss(item.id)));
            for (action_index, pair) in item.data.actions.as_chunks::<2>().0.iter().enumerate() {
                let action_rect = Rect {
                    x: 12.0 + action_index as f32 * 104.0,
                    y: y + 66.0,
                    width: 96.0,
                    height: 24.0,
                };
                draw.push_hit(format!("toast-action:{}:{}", item.id, pair[0]), action_rect);
                draw.push_pill(action_rect, 8.0, style.surface_variant, None);
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: action_rect.x + 6.0,
                        y: action_rect.y + 5.0,
                    },
                    text: pair[1].clone(),
                    color: style.text,
                    size: 11.0,
                });
                self.toast_hit_targets.push((
                    action_rect,
                    NotificationAction::Invoke(item.id, pair[0].clone()),
                ));
            }
        }
        Some((
            draw,
            (active.len() as f32 * (card_height + gap) - gap).ceil() as u32,
        ))
    }
    pub fn handle_toast_click(&mut self, x: f32, y: f32) -> Option<NotificationAction> {
        if self.dnd {
            return None;
        }
        let action = self
            .toast_hit_targets
            .iter()
            .rev()
            .find(|(rect, _)| {
                x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
            })
            .map(|(_, action)| action.clone())?;
        if let NotificationAction::Dismiss(id) = action {
            self.dismiss(id);
            Some(NotificationAction::Dismiss(id))
        } else {
            Some(action)
        }
    }
    pub fn dismiss(&mut self, id: u32) -> NotificationAction {
        self.items.retain(|item| item.id != id);
        self.toast_hit_targets.retain(|(_, action)| {
            !matches!(
                action,
                NotificationAction::Dismiss(target) | NotificationAction::Invoke(target, _)
                    if *target == id
            )
        });
        NotificationAction::Dismiss(id)
    }
    pub fn clear_all(&mut self) -> NotificationAction {
        self.items.clear();
        self.toast_hit_targets.clear();
        NotificationAction::ClearAll
    }
    pub fn toggle_dnd(&mut self) -> NotificationAction {
        self.dnd = !self.dnd;
        if self.dnd {
            self.toast_hit_targets.clear();
        }
        NotificationAction::ToggleDnd(self.dnd)
    }
    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> bool {
        let position = match event {
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => position,
            _ => return false,
        };
        let x = position.x;
        let y = position.y;
        if self.items.is_empty()
            || !(bounds.x.is_finite()
                && bounds.y.is_finite()
                && bounds.width.is_finite()
                && bounds.height.is_finite()
                && x >= bounds.x
                && x < bounds.x + bounds.width
                && y >= bounds.y
                && y < bounds.y + bounds.height)
        {
            return false;
        }
        if x >= bounds.x + bounds.width - 100.0 && y >= bounds.y + 8.0 && y < bounds.y + 40.0 {
            self.clear_all();
            return true;
        }
        if y < bounds.y + 46.0 {
            return false;
        }
        let index = ((y - bounds.y - 46.0) / 86.0) as usize;
        if let Some(item) = self.items.get(index) {
            let card_top = bounds.y + 46.0 + index as f32 * 86.0;
            if x >= bounds.x
                && x < bounds.x + bounds.width
                && y < card_top + 78.0
                && x >= bounds.x + bounds.width - 38.0
            {
                self.dismiss(item.id);
                return true;
            }
        }
        false
    }
    pub fn urgency_color(urgency: Urgency, style: &ThemeStyle) -> RgbaColor {
        match urgency {
            Urgency::Low => style.muted,
            Urgency::Normal => style.primary,
            Urgency::Critical => style.danger,
        }
    }
    pub fn render_toasts(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        self.render_center(style, bounds)
    }
    pub fn render_center(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let p = Palette::from_theme_style(style);
        let root = UiRoot::new();
        let mut draw = kaze_ui::DrawList::default();
        draw.push(DrawCommand::Shadow {
            rect: bounds,
            color: Palette::with_alpha(p.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        draw.push_pill(
            bounds,
            20.0,
            Palette::with_alpha(p.surface, 0.94),
            Some(p.outline_variant),
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: bounds.x + 16.0,
                y: bounds.y + 13.0,
            },
            text: "Notifications".into(),
            color: p.on_surface,
            size: 16.0,
        });
        if !self.items.is_empty() {
            let clear = Rect {
                x: bounds.x + bounds.width - 92.0,
                y: bounds.y + 8.0,
                width: 80.0,
                height: 28.0,
            };
            draw.push_hit("clear-all", clear);
            draw.push_pill(clear, 14.0, p.surface_container_high, None);
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: clear.x + 10.0,
                    y: clear.y + 8.0,
                },
                text: "Clear All".into(),
                color: p.on_surface,
                size: 12.0,
            });
        }
        for (index, notification) in self.items.iter().enumerate() {
            let rect = Rect {
                x: bounds.x + 10.0,
                y: bounds.y + 46.0 + index as f32 * 86.0,
                width: (bounds.width - 20.0).max(0.0),
                height: 78.0,
            };
            draw.push_pill(rect, 12.0, p.surface_container, Some(p.outline_variant));
            draw.push(DrawCommand::FillRect {
                rect: Rect {
                    x: rect.x,
                    width: 4.0,
                    ..rect
                },
                color: Self::urgency_color(notification.data.urgency, style),
                radius: 2.0,
            });
            let dismiss = Rect {
                x: rect.x + rect.width - 32.0,
                y: rect.y + 6.0,
                width: 24.0,
                height: 24.0,
            };
            draw.push_hit(format!("dismiss:{}", notification.id), dismiss);
            draw.push(DrawCommand::Icon {
                rect: dismiss,
                name: "x".into(),
                color: p.on_surface_variant,
            });
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + 12.0,
                    y: rect.y + 14.0,
                },
                text: notification.data.summary.clone(),
                color: p.on_surface,
                size: 14.0,
            });
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + 12.0,
                    y: rect.y + 38.0,
                },
                text: notification.data.body.clone(),
                color: p.on_surface_variant,
                size: 12.0,
            });
        }
        (root, draw)
    }
}

#[cfg(test)]
mod tests {
    use super::{NotificationAction, NotificationToast};
    use kaze_notification::notification::{Notification, NotificationRequest, Urgency};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::style::ThemeStyle;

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

    fn notification() -> Notification {
        Notification {
            id: 7,
            data: NotificationRequest {
                summary: "Alert".into(),
                urgency: Urgency::Normal,
                ..NotificationRequest::default()
            },
            ..Notification::default()
        }
    }

    #[test]
    fn floating_toasts_respect_dnd_and_dismiss_on_click() {
        let mut toast = NotificationToast::default();
        toast.push(notification());
        toast.dnd = true;
        assert!(toast.paint_floating_stack(&style(), 300.0, 3).is_none());
        toast.dnd = false;
        let painted = toast.paint_floating_stack(&style(), 300.0, 3);
        assert!(painted.is_some());
        assert_eq!(
            toast.handle_toast_click(280.0, 12.0),
            Some(NotificationAction::Dismiss(7))
        );
        assert!(toast.items.is_empty());
    }

    #[test]
    fn stale_toast_targets_are_pruned_and_oob_pointer_clicks_ignored() {
        let mut toast = NotificationToast::default();
        toast.push(notification());
        assert!(toast.paint_floating_stack(&style(), 300.0, 3).is_some());
        assert_eq!(
            toast.handle_toast_click(280.0, 12.0),
            Some(NotificationAction::Dismiss(7))
        );
        assert_eq!(toast.handle_toast_click(280.0, 12.0), None);

        toast.push(notification());
        assert!(toast.paint_floating_stack(&style(), 300.0, 3).is_some());
        toast.dnd = true;
        assert_eq!(toast.handle_toast_click(280.0, 12.0), None);
        toast.dnd = false;
        assert_eq!(toast.toggle_dnd(), NotificationAction::ToggleDnd(true));
        assert_eq!(toast.handle_toast_click(280.0, 12.0), None);
        assert_eq!(toast.toggle_dnd(), NotificationAction::ToggleDnd(false));
        assert!(toast.paint_floating_stack(&style(), 300.0, 3).is_some());
        assert_eq!(toast.clear_all(), NotificationAction::ClearAll);
        assert_eq!(toast.handle_toast_click(280.0, 12.0), None);

        let mut manager = kaze_notification::notification_manager::NotificationManager::default();
        let req = NotificationRequest {
            summary: "Chat".into(),
            actions: vec!["inline-reply".into(), "Reply".into()],
            ..NotificationRequest::default()
        };
        let reply_id = manager.add_or_replace(req, std::time::Instant::now(), 0);
        let mut reply_toast = NotificationToast::from_manager(&manager);
        assert!(reply_toast
            .paint_floating_stack(&style(), 300.0, 3)
            .is_some());
        assert!(reply_toast.apply_reply(&mut manager, reply_id, "hi", "", true));
        assert_eq!(reply_toast.handle_toast_click(280.0, 12.0), None);

        toast.push(notification());

        let bounds = kaze_ui::geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        };
        assert!(!toast.handle_pointer(
            kaze_ui::input::InputEvent::Press {
                position: kaze_ui::geometry::Point { x: 350.0, y: 20.0 },
                button: 1,
            },
            bounds,
        ));
        assert!(!toast.handle_pointer(
            kaze_ui::input::InputEvent::Press {
                position: kaze_ui::geometry::Point { x: 280.0, y: 250.0 },
                button: 1,
            },
            bounds,
        ));
        assert_eq!(toast.items.len(), 1);
    }
}
