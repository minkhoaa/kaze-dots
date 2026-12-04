use kaze_ui::input::InputEvent;
use kaze_ui::paint::DrawCommand;
use kaze_ui::palette::Palette;
use kaze_ui::widget::Widget;
use kaze_ui::{DrawList, Point, Rect, ThemeStyle, UiRoot, WidgetId, WidgetKind};

#[derive(Clone, Debug, PartialEq)]
pub struct DockApp {
    pub id: String,
    pub title: String,
    pub running: bool,
    pub pinned: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockVisibility {
    Hidden,
    Revealing,
    #[default]
    Visible,
    Hiding,
}
impl DockVisibility {
    pub fn pointer_enter(self) -> Self {
        match self {
            Self::Hidden | Self::Hiding => Self::Revealing,
            state => state,
        }
    }
    pub fn animation_complete(self) -> Self {
        match self {
            Self::Revealing => Self::Visible,
            Self::Hiding => Self::Hidden,
            state => state,
        }
    }
    pub fn pointer_leave(self) -> Self {
        match self {
            Self::Visible | Self::Revealing => Self::Hiding,
            state => state,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockState {
    pub apps: Vec<DockApp>,
    pub hovered: Option<usize>,
    pub auto_hide: bool,
    pub floating: bool,
    pub visibility: DockVisibility,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockAction {
    LaunchOrFocus(String),
    CloseApp(String),
    TogglePin(String),
    Focus(String),
    Launch(String),
    ContextMenu(String),
}
pub struct Dock {
    pub root: UiRoot,
    pub state: DockState,
    pub size: (u32, u32),
    targets: Vec<(WidgetId, String)>,
    hits: Vec<(Rect, String)>,
    icon_paths: std::collections::HashMap<String, String>,
}

impl Dock {
    pub fn new(width: u32, height: u32, state: DockState, style: &ThemeStyle) -> Self {
        let mut root = UiRoot::new();
        let mut targets = Vec::new();
        let item = 50.0;
        let total = (state.apps.len().max(1) as f32 * item + 20.0).min(width as f32);
        let start = (width as f32 - total) / 2.0;
        for (index, app) in state.apps.iter().enumerate() {
            let id = root.insert(Widget::new(WidgetKind::Button(app.title.clone())));
            root.set_rect(
                id,
                Rect {
                    x: start + 10.0 + index as f32 * item,
                    y: ((height as f32 - 42.0) / 2.0).max(0.0),
                    width: 42.0,
                    height: 42.0,
                },
            );
            targets.push((id, app.id.clone()));
        }
        let _ = style;
        Self {
            root,
            state,
            size: (width.max(1), height.max(1)),
            targets,
            hits: Vec::new(),
            icon_paths: std::collections::HashMap::new(),
        }
    }

    pub fn set_icon_paths(&mut self, map: std::collections::HashMap<String, String>) {
        self.icon_paths = map;
    }

    pub fn reconcile_apps(&mut self, running: &[DockApp]) {
        let mut apps = self
            .state
            .apps
            .iter()
            .filter(|app| app.pinned)
            .cloned()
            .map(|mut app| {
                app.running = false;
                app
            })
            .collect::<Vec<_>>();
        for app in running {
            if let Some(existing) = apps.iter_mut().find(|existing| existing.id == app.id) {
                existing.running = true;
                existing.title = app.title.clone();
            } else if app.running {
                let mut app = app.clone();
                app.pinned = false;
                apps.push(app);
            }
        }
        self.state.apps = apps;
    }

    pub fn context_menu(&self, index: usize) -> Vec<String> {
        self.state
            .apps
            .get(index)
            .map(|app| {
                if app.pinned {
                    vec!["Open".into(), "Unpin".into(), "Close".into()]
                } else {
                    vec!["Open".into(), "Pin".into(), "Close".into()]
                }
            })
            .unwrap_or_default()
    }

    pub fn set_hover(&mut self, point: Point) -> bool {
        let next = self
            .hits
            .iter()
            .position(|(rect, _)| contains(*rect, point));
        if next != self.state.hovered {
            self.state.hovered = next;
            true
        } else {
            false
        }
    }

    pub fn hovered_title(&self) -> Option<&str> {
        self.state
            .hovered
            .and_then(|index| self.state.apps.get(index))
            .map(|app| app.title.as_str())
    }

    pub fn click_button(&mut self, point: Point, button: u32) -> Option<DockAction> {
        let id = self
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, point))
            .map(|(_, id)| id)?;
        let app = self.state.apps.iter().find(|app| &app.id == id)?;
        match button {
            1 | 0x110 => Some(DockAction::LaunchOrFocus(app.id.clone())),
            2 | 0x112 => Some(DockAction::CloseApp(app.id.clone())),
            3 | 0x111 => Some(DockAction::TogglePin(app.id.clone())),
            _ => None,
        }
    }

    pub fn click(&mut self, point: Point) -> Option<DockAction> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, point))
            .and_then(|(_, id)| self.state.apps.iter().find(|app| &app.id == id))
            .map(|app| {
                if app.running {
                    DockAction::Focus(app.id.clone())
                } else {
                    DockAction::Launch(app.id.clone())
                }
            })
    }

    pub fn right_click(&mut self, point: Point) -> Option<DockAction> {
        self.root.dispatch_input(InputEvent::Press {
            position: point,
            button: 3,
        });
        let target = self.root.actions.last()?.target;
        self.targets
            .iter()
            .find(|(id, _)| id.0 == target)
            .map(|(_, app)| DockAction::ContextMenu(app.clone()))
    }

    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        let palette = Palette::from_theme_style(style);
        let mut list = DrawList::new();
        self.hits.clear();
        let count = self.state.apps.len().max(1);
        let total = count as f32 * 50.0 + 20.0;
        let x = ((self.size.0 as f32 - total) / 2.0).max(0.0);
        let height = self.size.1 as f32;
        let outer = Rect {
            x,
            y: ((height - 58.0) / 2.0).max(0.0),
            width: total.min(self.size.0 as f32),
            height: 58.0f32.min(height),
        };
        list.push_pill(
            outer,
            kaze_ui::style::RADIUS_XL,
            Palette::with_alpha(palette.surface_container, 0.94),
            Some(palette.outline_variant),
        );
        for (index, app) in self.state.apps.iter().enumerate() {
            let tile = Rect {
                x: outer.x + 10.0 + index as f32 * 50.0,
                y: outer.y + (outer.height - 42.0) / 2.0,
                width: 42.0,
                height: 42.0,
            };
            let hovered = self.state.hovered == Some(index);
            if hovered {
                list.push_pill(tile, 10.0, palette.hover, None);
            }
            let icon_rect = Rect {
                x: tile.x + 9.0,
                y: tile.y + 8.0,
                width: 24.0,
                height: 24.0,
            };
            if let Some(path) = self
                .icon_paths
                .get(&app.id)
                .filter(|path| std::path::Path::new(path).is_file())
            {
                list.push(DrawCommand::Image {
                    rect: icon_rect,
                    source: path.clone(),
                });
            } else {
                list.push(DrawCommand::Icon {
                    rect: icon_rect,
                    name: app_icon(&app.id, &app.title).into(),
                    color: palette.primary,
                });
            }
            if app.running {
                list.push_pill(
                    Rect {
                        x: tile.x + 19.0,
                        y: tile.y + 35.0,
                        width: 4.0,
                        height: 4.0,
                    },
                    2.0,
                    palette.primary,
                    None,
                );
            }
            list.push_hit(app.id.clone(), tile);
            self.hits.push((tile, app.id.clone()));
        }
        list
    }

    pub fn scene(&mut self, style: &ThemeStyle) -> kaze_render::Scene {
        let mut scene = crate::bridge::draw_list_to_scene(&self.draw_list(style));
        scene.width = self.size.0;
        scene.height = self.size.1;
        scene
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.y >= rect.y
        && point.x < rect.x + rect.width
        && point.y < rect.y + rect.height
}

fn app_icon(id: &str, title: &str) -> &'static str {
    let value = format!("{} {}", id, title).to_lowercase();
    if value.contains("terminal") || value.contains("foot") {
        "terminal-2"
    } else if value.contains("browser") || value.contains("firefox") || value.contains("chrom") {
        "world"
    } else if value.contains("files") || value.contains("thunar") || value.contains("folder") {
        "folder"
    } else if value.contains("settings") {
        "settings"
    } else {
        "app-window"
    }
}

#[cfg(test)]
mod tests {
    use super::{Dock, DockAction, DockApp, DockState};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::{Point, ThemeStyle};

    fn style() -> ThemeStyle {
        ThemeStyle {
            surface: RgbaColor::rgb_hex(0x202020),
            surface_variant: RgbaColor::rgb_hex(0x303030),
            primary: RgbaColor::rgb_hex(0x6080ff),
            on_primary: RgbaColor::rgb_hex(0xffffff),
            text: RgbaColor::rgb_hex(0xffffff),
            muted: RgbaColor::rgb_hex(0xaaaaaa),
            outline: RgbaColor::rgb_hex(0x666666),
            danger: RgbaColor::rgb_hex(0xff0000),
            radius: 6.0,
            spacing: 6.0,
            elevation: 2.0,
            typography_scale: 1.0,
            resolved_palette: None,
        }
    }

    #[test]
    fn button_actions_and_hover_title() {
        let mut dock = Dock::new(
            200,
            56,
            DockState {
                apps: vec![DockApp {
                    id: "app.test".into(),
                    title: "Test App".into(),
                    running: true,
                    pinned: true,
                }],
                ..DockState::default()
            },
            &style(),
        );
        let _ = dock.draw_list(&style());
        let point = Point { x: 100.0, y: 28.0 };
        assert!(dock.set_hover(point));
        assert_eq!(dock.hovered_title(), Some("Test App"));
        assert_eq!(
            dock.click_button(point, 0x112),
            Some(DockAction::CloseApp("app.test".into()))
        );
        assert_eq!(
            dock.click_button(point, 0x111),
            Some(DockAction::TogglePin("app.test".into()))
        );
        assert_eq!(
            dock.click_button(point, 0x110),
            Some(DockAction::LaunchOrFocus("app.test".into()))
        );
    }
}
