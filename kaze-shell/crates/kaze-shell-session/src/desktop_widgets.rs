use kaze_ui::paint::{DrawCommand, DrawList};
use kaze_ui::{
    widget::{Widget, WidgetKind},
    Point, Rect, ThemeStyle, UiRoot,
};

pub const DESKTOP_GRID_SIZE: f32 = 16.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesktopSnapshot {
    pub clock: String,
    pub date: String,
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub media_title: String,
    pub media_artist: String,
    pub weather_temp: String,
    pub weather_desc: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopWidgetKind {
    Clock,
    Weather,
    SystemMonitor,
    SystemStats,
    Media,
    Calendar,
    Notes,
}

impl DesktopWidgetKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "clock" => Some(Self::Clock),
            "weather" => Some(Self::Weather),
            "system_monitor" | "system-monitor" => Some(Self::SystemMonitor),
            "system_stats" | "system-stats" => Some(Self::SystemStats),
            "media" => Some(Self::Media),
            "calendar" => Some(Self::Calendar),
            "notes" => Some(Self::Notes),
            _ => None,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Clock => "Clock",
            Self::Weather => "Weather",
            Self::SystemMonitor | Self::SystemStats => "System Stats",
            Self::Media => "Media",
            Self::Calendar => "Calendar",
            Self::Notes => "Notes",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopWidgetCard {
    pub id: u64,
    pub kind: DesktopWidgetKind,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutputPlacement {
    pub id: u64,
    pub output: String,
    pub rect: Rect,
}

#[derive(Default)]
pub struct DesktopWidgetsHost {
    pub root: UiRoot,
    placements: Vec<(u64, Rect)>,
    output_placements: Vec<OutputPlacement>,
    cards: Vec<DesktopWidgetCard>,
    editing: bool,
    dragging: Option<(u64, f32, f32)>,
}

impl DesktopWidgetsHost {
    pub fn add(&mut self, widget: Widget, rect: Rect) -> u64 {
        let id = self.root.insert(widget);
        self.root.set_rect(id, rect);
        self.placements.push((id.0, rect));
        id.0
    }
    pub fn add_for_output(&mut self, widget: Widget, output: impl Into<String>, rect: Rect) -> u64 {
        let id = self.add(widget, rect);
        self.output_placements.push(OutputPlacement {
            id,
            output: output.into(),
            rect,
        });
        id
    }
    pub fn add_builtin(
        &mut self,
        kind: DesktopWidgetKind,
        output: impl Into<String>,
        rect: Rect,
    ) -> u64 {
        let snapped = Self::snap_rect(rect);
        let id = self.add_for_output(
            Widget::new(WidgetKind::Label(kind.title().to_owned())),
            output,
            snapped,
        );
        self.cards.push(DesktopWidgetCard {
            id,
            kind,
            rect: snapped,
        });
        id
    }
    pub fn add_card(&mut self, kind: DesktopWidgetKind, rect: Rect) -> u64 {
        let snapped = Self::snap_rect(rect);
        let id = self.add(
            Widget::new(WidgetKind::Label(kind.title().to_owned())),
            snapped,
        );
        self.cards.push(DesktopWidgetCard {
            id,
            kind,
            rect: snapped,
        });
        id
    }
    pub fn cards(&self) -> &[DesktopWidgetCard] {
        &self.cards
    }
    pub fn placements(&self) -> &[(u64, Rect)] {
        &self.placements
    }
    pub fn placements_for_output(&self, output: &str) -> Vec<OutputPlacement> {
        self.output_placements
            .iter()
            .filter(|placement| placement.output == output)
            .cloned()
            .collect()
    }
    pub fn set_edit_mode(&mut self, editing: bool) {
        self.editing = editing;
        if !editing {
            self.dragging = None;
        }
    }
    pub fn is_editing(&self) -> bool {
        self.editing
    }
    pub fn handle_pointer(&mut self, event: &kaze_ui::input::InputEvent, bounds: Rect) -> bool {
        use kaze_ui::input::InputEvent;
        match event {
            InputEvent::Press { position, button }
                if self.editing && (*button == 1 || *button == 0x110) =>
            {
                if !bounds.x.is_finite()
                    || !bounds.y.is_finite()
                    || !bounds.width.is_finite()
                    || !bounds.height.is_finite()
                {
                    return false;
                }
                let hit = self.cards.iter().rev().find_map(|card| {
                    let rect = Self::visible_card_rect(card.rect, bounds);
                    (rect.width > 0.0 && rect.height > 0.0 && rect.contains(*position))
                        .then_some((card.id, rect))
                });
                if let Some((id, rect)) = hit {
                    self.dragging = Some((id, position.x - rect.x, position.y - rect.y));
                    true
                } else {
                    false
                }
            }
            InputEvent::Move(position) if self.editing => {
                if !position.x.is_finite()
                    || !position.y.is_finite()
                    || !bounds.x.is_finite()
                    || !bounds.y.is_finite()
                    || !bounds.width.is_finite()
                    || !bounds.height.is_finite()
                {
                    return false;
                }
                if let Some((id, offset_x, offset_y)) = self.dragging {
                    let mut updated_rect = None;
                    if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
                        let target_x = position.x - offset_x;
                        let target_y = position.y - offset_y;
                        let x = (target_x / DESKTOP_GRID_SIZE).round() * DESKTOP_GRID_SIZE;
                        let y = (target_y / DESKTOP_GRID_SIZE).round() * DESKTOP_GRID_SIZE;
                        let max_x = (bounds.x + bounds.width - card.rect.width).max(bounds.x);
                        let max_y = (bounds.y + bounds.height - card.rect.height).max(bounds.y);
                        if !x.is_finite()
                            || !y.is_finite()
                            || !max_x.is_finite()
                            || !max_y.is_finite()
                        {
                            return false;
                        }
                        let displayed = Self::visible_card_rect(card.rect, bounds);
                        let x = x.clamp(bounds.x, max_x);
                        let y = y.clamp(bounds.y, max_y);
                        if ((target_x - displayed.x).abs() < 0.01
                            && (target_y - displayed.y).abs() < 0.01)
                            || (x == displayed.x && y == displayed.y)
                        {
                            return true;
                        }
                        card.rect.x = x;
                        card.rect.y = y;
                        updated_rect = Some(card.rect);
                    }
                    if let Some(new_rect) = updated_rect {
                        for (pid, rect) in &mut self.placements {
                            if *pid == id {
                                *rect = new_rect;
                            }
                        }
                        for placement in &mut self.output_placements {
                            if placement.id == id {
                                placement.rect = new_rect;
                            }
                        }
                        self.root.set_rect(kaze_ui::tree::WidgetId(id), new_rect);
                    }
                    true
                } else {
                    false
                }
            }
            InputEvent::Release { button, .. } if *button == 1 || *button == 0x110 => {
                self.dragging.take().is_some()
            }
            InputEvent::Leave => self.dragging.take().is_some(),
            _ => false,
        }
    }
    pub fn paint_styled(
        &self,
        snapshot: &DesktopSnapshot,
        style: &ThemeStyle,
        width: u32,
        height: u32,
    ) -> DrawList {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let mut draw = DrawList::new();
        for card in &self.cards {
            let rect = Self::visible_card_rect(card.rect, bounds);
            draw.push(DrawCommand::FillRect {
                rect,
                color: style.surface,
                radius: style.radius,
            });
            draw.push(DrawCommand::StrokeRect {
                rect,
                color: style.outline,
                width: 1.0,
                radius: style.radius,
            });
            let (first, second) = match card.kind {
                DesktopWidgetKind::Clock => (snapshot.clock.as_str(), snapshot.date.as_str()),
                DesktopWidgetKind::Weather => (
                    snapshot.weather_temp.as_str(),
                    snapshot.weather_desc.as_str(),
                ),
                DesktopWidgetKind::SystemMonitor | DesktopWidgetKind::SystemStats => ("CPU", "RAM"),
                DesktopWidgetKind::Media => (
                    snapshot.media_title.as_str(),
                    snapshot.media_artist.as_str(),
                ),
                DesktopWidgetKind::Calendar => (snapshot.date.as_str(), "Calendar"),
                DesktopWidgetKind::Notes => ("Notes", ""),
            };
            let mut lines = [
                card.kind.title().to_owned(),
                first.to_owned(),
                second.to_owned(),
            ];
            if matches!(
                card.kind,
                DesktopWidgetKind::SystemMonitor | DesktopWidgetKind::SystemStats
            ) {
                let cpu = if snapshot.cpu_percent.is_finite() {
                    snapshot.cpu_percent
                } else {
                    0.0
                };
                let ram = if snapshot.ram_percent.is_finite() {
                    snapshot.ram_percent
                } else {
                    0.0
                };
                lines[1] = format!("CPU {cpu:.0}%");
                lines[2] = format!("RAM {ram:.0}%");
            }
            for (index, text) in lines.iter().enumerate() {
                draw.push(DrawCommand::Text {
                    origin: Point {
                        x: rect.x + 12.0,
                        y: rect.y + 24.0 + index as f32 * 20.0,
                    },
                    text: text.clone(),
                    color: if index == 0 { style.text } else { style.muted },
                    size: if index == 0 { 16.0 } else { 13.0 },
                });
            }
            if self.editing {
                for step in (0..8).step_by(2) {
                    let fraction = step as f32 / 8.0;
                    let dash_w = rect.width / 8.0;
                    let dash_h = rect.height / 8.0;
                    for dash in [
                        Rect {
                            x: rect.x + fraction * rect.width,
                            y: rect.y,
                            width: dash_w,
                            height: 2.0,
                        },
                        Rect {
                            x: rect.x + fraction * rect.width,
                            y: rect.y + rect.height - 2.0,
                            width: dash_w,
                            height: 2.0,
                        },
                        Rect {
                            x: rect.x,
                            y: rect.y + fraction * rect.height,
                            width: 2.0,
                            height: dash_h,
                        },
                        Rect {
                            x: rect.x + rect.width - 2.0,
                            y: rect.y + fraction * rect.height,
                            width: 2.0,
                            height: dash_h,
                        },
                    ] {
                        draw.push(DrawCommand::FillRect {
                            rect: dash,
                            color: style.primary,
                            radius: 0.0,
                        });
                    }
                }
            }
        }
        draw
    }
    pub fn remove_layout(&mut self) {
        self.placements.clear();
        self.output_placements.clear();
        self.cards.clear();
        self.dragging = None;
        self.root = UiRoot::new();
    }
    fn visible_card_rect(rect: Rect, bounds: Rect) -> Rect {
        let card_w = if rect.width.is_finite() {
            rect.width.max(0.0).min(bounds.width)
        } else {
            0.0
        };
        let card_h = if rect.height.is_finite() {
            rect.height.max(0.0).min(bounds.height)
        } else {
            0.0
        };
        Rect {
            x: if rect.x.is_finite() {
                rect.x
                    .clamp(bounds.x, (bounds.x + bounds.width - card_w).max(bounds.x))
            } else {
                bounds.x
            },
            y: if rect.y.is_finite() {
                rect.y
                    .clamp(bounds.y, (bounds.y + bounds.height - card_h).max(bounds.y))
            } else {
                bounds.y
            },
            width: card_w,
            height: card_h,
        }
    }

    fn snap_rect(rect: Rect) -> Rect {
        let snap = |value: f32| {
            if value.is_finite() {
                let snapped = (value / DESKTOP_GRID_SIZE).round() * DESKTOP_GRID_SIZE;
                if snapped.is_finite() {
                    snapped
                } else {
                    0.0
                }
            } else {
                0.0
            }
        };
        Rect {
            x: snap(rect.x),
            y: snap(rect.y),
            width: snap(rect.width).max(DESKTOP_GRID_SIZE),
            height: snap(rect.height).max(DESKTOP_GRID_SIZE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_theme::palette::UiPalette;
    use kaze_ui::input::InputEvent;

    #[test]
    fn builtin_cards_snap_drag_clamp_and_paint() {
        let mut host = DesktopWidgetsHost::default();
        let id = host.add_builtin(
            DesktopWidgetKind::Clock,
            "display",
            Rect {
                x: 13.0,
                y: 19.0,
                width: 121.0,
                height: 81.0,
            },
        );
        assert_eq!(
            host.cards()[0].rect,
            Rect {
                x: 16.0,
                y: 16.0,
                width: 128.0,
                height: 80.0
            }
        );
        host.set_edit_mode(true);
        assert!(host.handle_pointer(
            &InputEvent::Press {
                position: Point { x: 20.0, y: 20.0 },
                button: 0x110
            },
            Rect {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 120.0
            }
        ));
        host.handle_pointer(
            &InputEvent::Move(Point { x: 300.0, y: 300.0 }),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 120.0,
            },
        );
        assert_eq!(host.cards()[0].rect.x, 72.0);
        assert_eq!(host.cards()[0].rect.y, 40.0);
        assert_eq!(host.placements(), &[(id, host.cards()[0].rect)]);
        let out_placements = host.placements_for_output("display");
        assert_eq!(out_placements.len(), 1);
        assert_eq!(out_placements[0].id, id);
        assert_eq!(out_placements[0].rect, host.cards()[0].rect);
        assert_eq!(
            host.root
                .widget(kaze_ui::tree::WidgetId(id))
                .map(|w| w.rect),
            Some(host.cards()[0].rect)
        );
        let draw = host.paint_styled(
            &DesktopSnapshot {
                clock: "12:00".into(),
                ..DesktopSnapshot::default()
            },
            &ThemeStyle::from(&UiPalette::default()),
            200,
            120,
        );
        assert!(!draw.commands.is_empty());
        assert_eq!(host.cards()[0].id, id);
        assert!(draw
            .commands
            .iter()
            .any(|command| matches!(command, DrawCommand::StrokeRect { .. })));
    }

    #[test]
    fn leave_clears_active_drag() {
        let mut host = DesktopWidgetsHost::default();
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 240.0,
        };
        host.add_builtin(
            DesktopWidgetKind::Clock,
            "DP-1",
            Rect {
                x: 16.0,
                y: 16.0,
                width: 96.0,
                height: 64.0,
            },
        );
        host.set_edit_mode(true);
        assert!(host.handle_pointer(
            &InputEvent::Press {
                position: Point { x: 32.0, y: 32.0 },
                button: 1
            },
            bounds
        ));
        assert!(host.handle_pointer(&InputEvent::Leave, bounds));
        assert!(!host.handle_pointer(&InputEvent::Leave, bounds));
        let before = host.cards()[0].rect;
        assert!(!host.handle_pointer(&InputEvent::Move(Point { x: 200.0, y: 180.0 }), bounds));
        assert_eq!(host.cards()[0].rect, before);
    }

    #[test]
    fn add_card_and_add_builtin_have_distinct_ids_and_reject_nan() {
        let mut host = DesktopWidgetsHost::default();
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 500.0,
            height: 400.0,
        };
        let id1 = host.add_card(
            DesktopWidgetKind::Clock,
            Rect {
                x: 16.0,
                y: 16.0,
                width: 96.0,
                height: 64.0,
            },
        );
        let id2 = host.add_builtin(
            DesktopWidgetKind::SystemStats,
            "DP-1",
            Rect {
                x: 160.0,
                y: 16.0,
                width: 96.0,
                height: 64.0,
            },
        );
        assert_ne!(id1, id2);
        let card1_before = host.cards()[0].rect;
        host.set_edit_mode(true);
        assert!(host.handle_pointer(
            &InputEvent::Press {
                position: Point { x: 180.0, y: 32.0 },
                button: 1,
            },
            bounds
        ));
        assert!(!host.handle_pointer(
            &InputEvent::Move(Point {
                x: f32::NAN,
                y: 64.0
            }),
            bounds
        ));
        assert!(host.cards()[1].rect.x.is_finite() && host.cards()[1].rect.y.is_finite());
        assert!(host.handle_pointer(&InputEvent::Move(Point { x: 240.0, y: 96.0 }), bounds));
        assert_eq!(host.cards()[0].rect, card1_before);
        assert_ne!(host.cards()[1].rect.x, 160.0);

        let _ = host.add_card(
            DesktopWidgetKind::Notes,
            Rect {
                x: f32::NAN,
                y: f32::INFINITY,
                width: f32::NAN,
                height: 32.0,
            },
        );
        let draw = host.paint_styled(
            &DesktopSnapshot {
                cpu_percent: f32::NAN,
                ram_percent: f32::INFINITY,
                ..DesktopSnapshot::default()
            },
            &ThemeStyle::from(&UiPalette::default()),
            500,
            400,
        );
        let rendered = format!("{draw:?}");
        assert!(!rendered.contains("NaN"));
        assert!(rendered.contains("CPU 0%"));
        assert!(rendered.contains("RAM 0%"));
    }
}
