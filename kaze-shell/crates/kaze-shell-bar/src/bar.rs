use kaze_ui::paint::DrawCommand;
use kaze_ui::palette::Palette;
use kaze_ui::style::*;
use kaze_ui::{DrawList, Point, Rect, ThemeStyle, UiRoot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPosition {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub selector: String,
    pub coordinate: Option<u32>,
    pub occupied: bool,
    pub urgent: bool,
    pub id: i32,
    pub name: String,
    pub active: bool,
}

impl Workspace {
    pub fn target(&self) -> String {
        if self.selector.is_empty() {
            self.id.to_string()
        } else {
            self.selector.clone()
        }
    }
    pub fn contains(&self, key: &str) -> bool {
        if !self.selector.is_empty() && !self.selector.starts_with("wl:") {
            key == self.selector
        } else {
            !key.is_empty()
                && (key == self.selector || key == self.name || key == self.id.to_string())
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrayItem {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BarState {
    pub workspaces: Vec<Workspace>,
    pub active_window_title: String,
    pub clock: String,
    pub date: String,
    pub audio_volume: u8,
    pub audio_muted: bool,
    pub network_status: String,
    pub bluetooth: bool,
    pub battery_percent: Option<u8>,
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub tray_items: Vec<TrayItem>,
    pub notification_count: u32,
    pub do_not_disturb: bool,
    pub launcher_enabled: bool,
    pub control_center_enabled: bool,
    pub background_opacity: f32,
    pub floating_islands: bool,
}

impl Default for BarState {
    fn default() -> Self {
        Self {
            workspaces: Vec::new(),
            active_window_title: String::new(),
            clock: String::new(),
            date: String::new(),
            audio_volume: 0,
            audio_muted: false,
            network_status: String::new(),
            bluetooth: false,
            battery_percent: None,
            cpu_percent: 0.0,
            ram_percent: 0.0,
            tray_items: Vec::new(),
            notification_count: 0,
            do_not_disturb: false,
            launcher_enabled: true,
            control_center_enabled: true,
            background_opacity: 0.92,
            floating_islands: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarAction {
    SwitchWorkspace(i32),
    ToggleLauncher,
    ToggleControlCenter,
    ToggleCalendar,
    ToggleNotifications,
    ToggleMute,
    TrayMenu(String),
    OpenSession,
}

pub struct Bar {
    pub root: UiRoot,
    pub state: BarState,
    pub position: BarPosition,
    pub size: (u32, u32),
    hits: Vec<(Rect, BarAction, String)>,
    hovered: Option<String>,
}

impl Bar {
    pub fn new(
        width: u32,
        height: u32,
        position: BarPosition,
        state: BarState,
        _style: &ThemeStyle,
    ) -> Self {
        let mut bar = Self {
            root: UiRoot::new(),
            state,
            position,
            size: (width.max(1), height.max(1)),
            hits: Vec::new(),
            hovered: None,
        };
        bar.draw_list(_style);
        bar
    }

    pub fn set_hover(&mut self, x: f32, y: f32) -> bool {
        let next = self
            .hits
            .iter()
            .rev()
            .find(|(rect, _, _)| contains(*rect, x, y))
            .map(|(_, _, id)| id.clone());
        if next != self.hovered {
            self.hovered = next;
            true
        } else {
            false
        }
    }

    pub fn click(&mut self, x: f32, y: f32) -> Option<BarAction> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _, _)| contains(*rect, x, y))
            .map(|(_, action, _)| action.clone())
    }

    pub fn dispatch_click(&mut self, x: f32, y: f32) -> Option<BarAction> {
        self.click(x, y)
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        let palette = Palette::from_theme_style(style);
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let vertical = matches!(self.position, BarPosition::Left | BarPosition::Right);
        let main = if vertical { height } else { width };
        let cross = if vertical { width } else { height };
        let mut list = DrawList::new();
        self.hits.clear();
        let bg = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        if self.state.floating_islands && !vertical {
            return self.paint_floating_islands(&palette, width, height);
        }
        if self.state.background_opacity.is_finite() && self.state.background_opacity > 0.01 {
            let radius = if self.state.floating_islands {
                (height * 0.5).min(18.0)
            } else {
                12.0
            };
            list.push_pill(
                bg,
                radius,
                Palette::with_alpha(
                    palette.surface_container_low,
                    self.state.background_opacity.clamp(0.86, 0.96),
                ),
                Some(palette.outline_variant),
            );
        }
        let mut left = 8.0;
        let mut right = main - 8.0;
        let add = |id: String,
                   rect: Rect,
                   action: BarAction,
                   icon: &str,
                   text: Option<String>,
                   tint: kaze_theme::color::RgbaColor,
                   list: &mut DrawList,
                   hits: &mut Vec<(Rect, BarAction, String)>| {
            let grouped = matches!(
                id.as_str(),
                "audio" | "battery" | "stats" | "notifications" | "clock"
            );
            let fill = if self.hovered.as_deref() == Some(&id) {
                palette.hover
            } else if grouped {
                Palette::with_alpha(palette.surface_container, 0.65)
            } else {
                palette.surface_container
            };
            list.push_pill(rect, 12.0, fill, Some(palette.outline_variant));
            let icon_size = 16.0_f32.min((rect.height - 8.0).max(12.0));
            let iy = rect.y + (rect.height - icon_size) / 2.0;
            list.push(DrawCommand::Icon {
                rect: Rect {
                    x: rect.x + 8.0,
                    y: iy,
                    width: icon_size,
                    height: icon_size,
                },
                name: icon.into(),
                color: tint,
            });
            if let Some(label) = text {
                list.push(DrawCommand::Text {
                    origin: Point {
                        x: rect.x + icon_size + 14.0,
                        y: rect.y + (rect.height - 13.0 * 1.25) * 0.5,
                    },
                    text: label,
                    color: palette.on_surface,
                    size: 13.0,
                });
            }
            list.push_hit(id.clone(), rect);
            hits.push((rect, action, id));
        };
        let capsule_h = (cross - 10.0).max(24.0);
        let along_rect = |start: f32, length: f32| {
            if vertical {
                Rect {
                    x: (cross - capsule_h) / 2.0,
                    y: start,
                    width: capsule_h,
                    height: length,
                }
            } else {
                Rect {
                    x: start,
                    y: (cross - capsule_h) / 2.0,
                    width: length,
                    height: capsule_h,
                }
            }
        };
        if self.state.launcher_enabled {
            let rect = along_rect(left, 40.0);
            add(
                "launcher".into(),
                rect,
                BarAction::ToggleLauncher,
                "apps",
                None,
                palette.primary,
                &mut list,
                &mut self.hits,
            );
            left += 46.0;
        }
        for workspace in &self.state.workspaces {
            let item_w = if workspace.active { 30.0 } else { 24.0 };
            let rect = along_rect(left, item_w);
            let fill = if workspace.active {
                palette.primary
            } else if self.hovered.as_deref() == Some(&format!("workspace:{}", workspace.id)) {
                palette.hover
            } else {
                palette.surface_container_high
            };
            list.push_pill(
                rect,
                (rect.height * 0.5).min(18.0),
                fill,
                if workspace.active {
                    None
                } else {
                    Some(palette.outline_variant)
                },
            );
            list.push(DrawCommand::Text {
                origin: if vertical {
                    Point {
                        x: rect.x + 8.0,
                        y: rect.y + (rect.height - 13.0 * 1.25) * 0.5,
                    }
                } else {
                    Point {
                        x: rect.x + (item_w - workspace.name.len() as f32 * 7.0) / 2.0,
                        y: rect.y + (rect.height - 13.0 * 1.25) * 0.5,
                    }
                },
                text: workspace.name.clone(),
                color: if workspace.active {
                    palette.on_primary
                } else {
                    palette.on_surface_variant
                },
                size: 13.0,
            });
            let id = format!("workspace:{}", workspace.id);
            list.push_hit(id.clone(), rect);
            self.hits
                .push((rect, BarAction::SwitchWorkspace(workspace.id), id));
            left += item_w + 4.0;
        }
        if !self.state.active_window_title.is_empty() && !vertical {
            let title = truncate(&self.state.active_window_title, 32);
            let rect = along_rect(left, 230.0f32.min((right - left - 200.0).max(0.0)));
            if rect.width > 30.0 {
                add(
                    "active-window".into(),
                    rect,
                    BarAction::ToggleControlCenter,
                    "app-window",
                    Some(title),
                    palette.on_surface_variant,
                    &mut list,
                    &mut self.hits,
                );
                left = rect.x + rect.width + 6.0;
            }
        }
        right -= 40.0;
        let power_rect = along_rect(right, 40.0);
        add(
            "power".into(),
            power_rect,
            BarAction::OpenSession,
            "power",
            None,
            palette.error,
            &mut list,
            &mut self.hits,
        );
        right -= 6.0;
        if self.state.control_center_enabled {
            right -= 78.0;
            let rect = along_rect(right, 78.0);
            let fill = if self.hovered.as_deref() == Some("controls") {
                palette.hover
            } else {
                palette.surface_container_high
            };
            list.push_pill(
                rect,
                RADIUS_LG.min(10.0),
                fill,
                Some(palette.outline_variant),
            );
            let icon_size = 16.0_f32.min((rect.height - 8.0).max(12.0));
            let iy = rect.y + (rect.height - icon_size) / 2.0;
            for (idx, icon_name) in ["wifi", "bluetooth", "adjustments"].iter().enumerate() {
                list.push(DrawCommand::Icon {
                    rect: Rect {
                        x: rect.x + 10.0 + idx as f32 * 21.0,
                        y: iy,
                        width: icon_size,
                        height: icon_size,
                    },
                    name: (*icon_name).to_owned(),
                    color: palette.on_surface_variant,
                });
            }
            list.push_hit("controls".to_owned(), rect);
            self.hits
                .push((rect, BarAction::ToggleControlCenter, "controls".to_owned()));
            right -= 6.0;
        }
        let mut right_item =
            |id: String,
             width: f32,
             action: BarAction,
             icon: &str,
             text: Option<String>,
             tint: kaze_theme::color::RgbaColor,
             list: &mut DrawList,
             hits: &mut Vec<(Rect, BarAction, String)>| {
                right -= width;
                let rect = along_rect(right, width);
                add(id, rect, action, icon, text, tint, list, hits);
                right -= 6.0;
            };
        right_item(
            "notifications".into(),
            48.0,
            BarAction::ToggleNotifications,
            if self.state.do_not_disturb {
                "bell-off"
            } else {
                "bell"
            },
            Some(self.state.notification_count.to_string()),
            palette.on_surface_variant,
            &mut list,
            &mut self.hits,
        );
        if let Some(percent) = self.state.battery_percent {
            right_item(
                "battery".into(),
                54.0,
                BarAction::ToggleControlCenter,
                "battery-3",
                Some(format!("{}%", percent)),
                palette.on_surface_variant,
                &mut list,
                &mut self.hits,
            );
        }
        right_item(
            "audio".into(),
            54.0,
            BarAction::ToggleMute,
            if self.state.audio_muted {
                "volume-off"
            } else {
                "volume"
            },
            Some(format!("{}%", self.state.audio_volume)),
            palette.on_surface_variant,
            &mut list,
            &mut self.hits,
        );
        right_item(
            "stats".into(),
            96.0,
            BarAction::ToggleControlCenter,
            "cpu",
            Some(format!(
                "{:.0}% {:.0}%",
                self.state.cpu_percent, self.state.ram_percent
            )),
            palette.on_surface_variant,
            &mut list,
            &mut self.hits,
        );
        for tray in &self.state.tray_items {
            right_item(
                format!("tray:{}", tray.id),
                52.0,
                BarAction::TrayMenu(tray.id.clone()),
                "apps",
                Some(truncate(&tray.title, 5)),
                palette.on_surface_variant,
                &mut list,
                &mut self.hits,
            );
        }
        let center_len = if vertical {
            100.0
        } else {
            (right - left - 12.0).clamp(0.0, 190.0)
        };
        if center_len >= 50.0 {
            let start = ((left + right - center_len) / 2.0).max(left);
            let rect = along_rect(start, center_len);
            add(
                "clock".into(),
                rect,
                BarAction::ToggleCalendar,
                "clock",
                Some(format!("{} {}", self.state.clock, self.state.date)),
                palette.on_surface_variant,
                &mut list,
                &mut self.hits,
            );
        }
        list
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> kaze_render::Scene {
        let mut scene = crate::bridge::draw_list_to_scene(&self.draw_list(style));
        scene.width = self.size.0;
        scene.height = self.size.1;
        scene
    }

    fn paint_floating_islands(&mut self, palette: &Palette, width: f32, height: f32) -> DrawList {
        let mut list = DrawList::new();
        self.hits.clear();
        let pill_h = height.max(32.0);
        let radius = pill_h * 0.5;
        let opacity = if self.state.background_opacity.is_finite() {
            self.state.background_opacity.clamp(0.86, 0.96)
        } else {
            0.92
        };
        let fill = Palette::with_alpha(palette.surface_container_low, opacity);
        let icon_size = 16.0_f32;
        let text_y = (pill_h - FONT_SIZE_CAPTION) * 0.5 - 1.0;

        let push_icon_btn = |list: &mut DrawList,
                             hits: &mut Vec<(Rect, BarAction, String)>,
                             id: &str,
                             rect: Rect,
                             icon: &str,
                             tint: kaze_theme::color::RgbaColor,
                             action: BarAction| {
            if self.hovered.as_deref() == Some(id) {
                list.push_pill(rect, rect.height * 0.5, palette.hover, None);
            }
            list.push(DrawCommand::Icon {
                rect: Rect {
                    x: rect.x + (rect.width - icon_size) * 0.5,
                    y: rect.y + (rect.height - icon_size) * 0.5,
                    width: icon_size,
                    height: icon_size,
                },
                name: icon.to_owned(),
                color: tint,
            });
            list.push_hit(id.to_owned(), rect);
            hits.push((rect, action, id.to_owned()));
        };

        let ws_w = self.state.workspaces.iter().fold(0.0_f32, |acc, ws| {
            acc + if ws.active { 30.0 } else { 18.0 } + 4.0
        });
        let left_w = (if self.state.launcher_enabled {
            34.0
        } else {
            0.0
        } + ws_w
            + 16.0)
            .max(52.0);
        let left_island = Rect {
            x: 0.0,
            y: 0.0,
            width: left_w,
            height: pill_h,
        };
        list.push_pill(left_island, radius, fill, Some(palette.outline_variant));
        let mut cursor_x = 8.0;
        if self.state.launcher_enabled {
            push_icon_btn(
                &mut list,
                &mut self.hits,
                "launcher",
                Rect {
                    x: cursor_x,
                    y: 4.0,
                    width: 30.0,
                    height: pill_h - 8.0,
                },
                "apps",
                palette.primary,
                BarAction::ToggleLauncher,
            );
            cursor_x += 34.0;
        }
        for workspace in &self.state.workspaces {
            let item_w = if workspace.active { 30.0 } else { 18.0 };
            let item_h = if workspace.active { 12.0 } else { 10.0 };
            let hit_rect = Rect {
                x: cursor_x,
                y: 4.0,
                width: item_w,
                height: pill_h - 8.0,
            };
            let id = format!("workspace:{}", workspace.id);
            let dot = Rect {
                x: cursor_x + if workspace.active { 0.0 } else { 4.0 },
                y: (pill_h - item_h) * 0.5,
                width: if workspace.active { 30.0 } else { 10.0 },
                height: item_h,
            };
            let dot_fill = if workspace.active {
                palette.primary
            } else if self.hovered.as_deref() == Some(id.as_str()) {
                palette.secondary
            } else {
                palette.on_surface_variant
            };
            list.push_pill(dot, item_h * 0.5, dot_fill, None);
            list.push_hit(id.clone(), hit_rect);
            self.hits
                .push((hit_rect, BarAction::SwitchWorkspace(workspace.id), id));
            cursor_x += item_w + 4.0;
        }

        let clock_label = if self.state.clock.is_empty() {
            "00:00".to_owned()
        } else {
            self.state.clock.clone()
        };
        let clock_w = (clock_label.len() as f32 * 8.0 + 18.0).max(56.0);
        let center_w = clock_w + 32.0 + 32.0 + 16.0;
        let center_x = ((width - center_w) * 0.5).max(left_w + 12.0);
        let center_island = Rect {
            x: center_x,
            y: 0.0,
            width: center_w,
            height: pill_h,
        };
        list.push_pill(center_island, radius, fill, Some(palette.outline_variant));
        let clock_rect = Rect {
            x: center_x + 8.0,
            y: 4.0,
            width: clock_w,
            height: pill_h - 8.0,
        };
        if self.hovered.as_deref() == Some("clock") {
            list.push_pill(clock_rect, clock_rect.height * 0.5, palette.hover, None);
        }
        list.push(DrawCommand::Text {
            origin: Point {
                x: clock_rect.x + 10.0,
                y: text_y,
            },
            text: clock_label,
            color: palette.on_surface,
            size: FONT_SIZE_CAPTION,
        });
        list.push_hit("clock".to_owned(), clock_rect);
        self.hits
            .push((clock_rect, BarAction::ToggleCalendar, "clock".to_owned()));

        let bell_x = clock_rect.x + clock_rect.width + 4.0;
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "notifications",
            Rect {
                x: bell_x,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            if self.state.do_not_disturb {
                "bell-off"
            } else {
                "bell"
            },
            if self.state.notification_count > 0 {
                palette.primary
            } else {
                palette.on_surface_variant
            },
            BarAction::ToggleNotifications,
        );
        let cc_x = bell_x + 32.0;
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "controls",
            Rect {
                x: cc_x,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            "adjustments",
            palette.on_surface_variant,
            BarAction::ToggleControlCenter,
        );

        let has_bat = self.state.battery_percent.is_some();
        let right_slots = 4 + usize::from(has_bat);
        let right_w = right_slots as f32 * 32.0 + 16.0;
        let right_x = (width - right_w).max(center_x + center_w + 12.0);
        let right_island = Rect {
            x: right_x,
            y: 0.0,
            width: right_w,
            height: pill_h,
        };
        list.push_pill(right_island, radius, fill, Some(palette.outline_variant));
        let mut rx = right_x + 8.0;
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "wifi",
            Rect {
                x: rx,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            "wifi",
            palette.on_surface_variant,
            BarAction::ToggleControlCenter,
        );
        rx += 32.0;
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "bluetooth",
            Rect {
                x: rx,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            "bluetooth",
            palette.on_surface_variant,
            BarAction::ToggleControlCenter,
        );
        rx += 32.0;
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "audio",
            Rect {
                x: rx,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            if self.state.audio_muted {
                "volume-off"
            } else {
                "volume"
            },
            palette.on_surface_variant,
            BarAction::ToggleMute,
        );
        rx += 32.0;
        if let Some(percent) = self.state.battery_percent {
            push_icon_btn(
                &mut list,
                &mut self.hits,
                "battery",
                Rect {
                    x: rx,
                    y: 4.0,
                    width: 30.0,
                    height: pill_h - 8.0,
                },
                if percent <= 20 {
                    "battery-1"
                } else {
                    "battery-3"
                },
                palette.on_surface_variant,
                BarAction::ToggleControlCenter,
            );
            rx += 32.0;
        }
        push_icon_btn(
            &mut list,
            &mut self.hits,
            "power",
            Rect {
                x: rx,
                y: 4.0,
                width: 30.0,
                height: pill_h - 8.0,
            },
            "power",
            palette.error,
            BarAction::OpenSession,
        );
        list
    }
}

fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
}

fn truncate(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let value = chars.by_ref().take(max).collect::<String>();
    if chars.next().is_some() {
        format!("{}...", value)
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_islands_guards_non_finite_background_opacity() {
        let style = ThemeStyle::dark_default();
        for opacity in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut bar = Bar::new(
                800,
                36,
                BarPosition::Top,
                BarState {
                    floating_islands: true,
                    background_opacity: opacity,
                    clock: "12:00".into(),
                    ..BarState::default()
                },
                &style,
            );
            let list = bar.draw_list(&style);
            assert!(!list.commands.is_empty());
            for cmd in &list.commands {
                if let DrawCommand::FillRect { color, .. } = cmd {
                    assert!(color.a.is_finite() && (0.0..=1.0).contains(&color.a));
                }
            }
        }
    }
}
