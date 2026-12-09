use crate::geometry::{Rect, Size};
use crate::paint::{DrawCommand, DrawList};
use crate::style::ThemeStyle;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, PartialEq)]
pub enum WidgetKind {
    Container,
    Label(String),
    Button(String),
    Toggle(bool),
    Checkbox(bool),
    Slider {
        value: f32,
        min: f32,
        max: f32,
        step: f32,
    },
    Progress(f32),
    TextInput(String),
    Icon(String),
    Separator,
    Spacer,
    ScrollView {
        offset: f32,
    },
    ListView {
        offset: f32,
        selected: usize,
    },
    Tabs {
        items: Vec<String>,
        active: usize,
    },
    Dropdown {
        items: Vec<String>,
        selected: usize,
        open: bool,
    },
    Menu {
        items: Vec<String>,
        selected: usize,
        open: bool,
    },
    Tooltip(String),
    Avatar(Option<String>),
    ColorSwatch(String),
    DialogFrame,
    ContextMenu {
        items: Vec<MenuItem>,
        selected: usize,
        open: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuItemKind {
    Action,
    Disabled,
    Header,
    Separator,
    Check { checked: bool },
    Radio { selected: bool },
    Submenu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub kind: MenuItemKind,
}

#[derive(Clone, PartialEq)]
pub struct Widget {
    pub kind: WidgetKind,
    pub rect: Rect,
    pub children: Vec<u64>,
    pub focusable: bool,
    pub dirty: bool,
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
    pub password: bool,
    secret: bool,
    pub content_extent: f32,
    pub dragging: bool,
    pub committed: String,
    pub hovered: bool,
    pub pressed: bool,
}

impl std::fmt::Debug for Widget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("Widget");
        if self.is_secret() {
            s.field("kind", &"[REDACTED]")
                .field("committed", &"[REDACTED]");
        } else {
            s.field("kind", &self.kind)
                .field("committed", &self.committed);
        }
        s.field("rect", &self.rect)
            .field("children", &self.children)
            .field("focusable", &self.focusable)
            .field("dirty", &self.dirty)
            .field("caret", &self.caret)
            .field("selection", &self.selection)
            .field("password", &self.password)
            .field("secret", &self.secret)
            .field("content_extent", &self.content_extent)
            .field("dragging", &self.dragging)
            .field("hovered", &self.hovered)
            .field("pressed", &self.pressed)
            .finish()
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        if self.is_secret() {
            if let WidgetKind::TextInput(value) = &mut self.kind {
                crate::zeroize_string(value);
            }
            crate::zeroize_string(&mut self.committed);
        }
    }
}

impl Widget {
    pub(crate) fn is_secret(&self) -> bool {
        self.password || self.secret
    }

    pub(crate) fn mark_secret(&mut self) {
        self.secret = true;
    }

    pub fn new(kind: WidgetKind) -> Self {
        let caret = match &kind {
            WidgetKind::TextInput(value) => value.graphemes(true).count(),
            _ => 0,
        };
        let focusable = matches!(
            kind,
            WidgetKind::Button(_)
                | WidgetKind::Toggle(_)
                | WidgetKind::Checkbox(_)
                | WidgetKind::Slider { .. }
                | WidgetKind::TextInput(_)
                | WidgetKind::ListView { .. }
                | WidgetKind::Tabs { .. }
                | WidgetKind::Dropdown { .. }
                | WidgetKind::Menu { .. }
                | WidgetKind::ContextMenu { .. }
        );
        Self {
            kind,
            rect: Rect::default(),
            children: Vec::new(),
            focusable,
            dirty: true,
            caret,
            selection: None,
            password: false,
            secret: false,
            content_extent: 0.0,
            dragging: false,
            committed: String::new(),
            hovered: false,
            pressed: false,
        }
    }
    pub fn measure(&self) -> Size {
        match &self.kind {
            WidgetKind::Label(text) | WidgetKind::Button(text) => Size {
                width: text.chars().count() as f32 * 8.0,
                height: 20.0,
            },
            WidgetKind::Tooltip(value) => Size {
                width: value.chars().count() as f32 * 8.0,
                height: 20.0,
            },
            WidgetKind::Avatar(_) | WidgetKind::ColorSwatch(_) => Size {
                width: 32.0,
                height: 32.0,
            },
            WidgetKind::DialogFrame => Size::default(),
            WidgetKind::ContextMenu { items, .. } => Size {
                width: items
                    .iter()
                    .map(|item| item.label.chars().count())
                    .max()
                    .unwrap_or(0) as f32
                    * 8.0
                    + 24.0,
                height: items.len() as f32 * 28.0,
            },
            WidgetKind::Icon(_) => Size {
                width: 20.0,
                height: 20.0,
            },
            WidgetKind::Separator => Size {
                width: 1.0,
                height: 1.0,
            },
            _ => Size::default(),
        }
    }
    pub fn paint(&self, style: &ThemeStyle, list: &mut DrawList) {
        let text = |list: &mut DrawList, origin, value: String| {
            list.push(DrawCommand::Text {
                origin,
                text: value,
                color: style.text,
                size: 14.0 * style.typography_scale,
            })
        };
        match &self.kind {
            WidgetKind::Label(value) | WidgetKind::Tooltip(value) => text(
                list,
                crate::geometry::Point {
                    x: self.rect.x,
                    y: self.rect.y,
                },
                value.clone(),
            ),
            WidgetKind::Button(value) => {
                let highlighted = self.pressed || self.hovered;
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: if highlighted {
                        style.surface_variant
                    } else {
                        style.primary
                    },
                    radius: style.radius,
                });
                list.push(DrawCommand::Text {
                    origin: crate::geometry::Point {
                        x: self.rect.x + style.spacing,
                        y: self.rect.y
                            + (self.rect.height - 14.0 * style.typography_scale * 1.25).max(0.0)
                                * 0.5,
                    },
                    text: value.clone(),
                    color: if highlighted {
                        style.text
                    } else {
                        style.on_primary
                    },
                    size: 14.0 * style.typography_scale,
                });
            }
            WidgetKind::Toggle(value) => {
                let height = self.rect.height.max(0.0);
                let diameter = (height - 6.0).max(0.0);
                let radius = height * 0.5;
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: if *value {
                        style.primary
                    } else {
                        style.surface_variant
                    },
                    radius,
                });
                if !*value {
                    list.push(DrawCommand::StrokeRect {
                        rect: self.rect,
                        color: style.outline,
                        width: 1.0,
                        radius,
                    });
                }
                list.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: if *value {
                            self.rect.x + self.rect.width - diameter - 3.0
                        } else {
                            self.rect.x + 3.0
                        },
                        y: self.rect.y + (height - diameter) * 0.5,
                        width: diameter,
                        height: diameter,
                    },
                    color: style.on_primary,
                    radius: diameter * 0.5,
                });
            }
            WidgetKind::Checkbox(value) => {
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: if *value {
                        style.primary
                    } else {
                        style.surface_variant
                    },
                    radius: style.radius,
                });
                list.push(DrawCommand::StrokeRect {
                    rect: self.rect,
                    color: style.outline,
                    width: 1.0,
                    radius: style.radius,
                });
            }
            WidgetKind::Slider {
                value, min, max, ..
            } => {
                let fraction =
                    if value.is_finite() && min.is_finite() && max.is_finite() && *max > *min {
                        ((f64::from(*value) - f64::from(*min))
                            / (f64::from(*max) - f64::from(*min)))
                        .clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                let center_y = self.rect.y + self.rect.height * 0.5;
                let track = Rect {
                    y: center_y - 2.0,
                    height: 4.0,
                    ..self.rect
                };
                list.push(DrawCommand::FillRect {
                    rect: track,
                    color: style.surface_variant,
                    radius: 2.0,
                });
                list.push(DrawCommand::FillRect {
                    rect: Rect {
                        width: self.rect.width * fraction,
                        ..track
                    },
                    color: style.primary,
                    radius: 2.0,
                });
                list.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: self.rect.x + self.rect.width * fraction - 6.0,
                        y: center_y - 6.0,
                        width: 12.0,
                        height: 12.0,
                    },
                    color: style.primary,
                    radius: 6.0,
                });
            }
            WidgetKind::Progress(value) => {
                let progress = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                list.push(DrawCommand::FillRect {
                    rect: Rect {
                        width: self.rect.width * progress,
                        ..self.rect
                    },
                    color: style.primary,
                    radius: style.radius,
                });
            }
            WidgetKind::TextInput(value) => {
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: style.surface_variant,
                    radius: style.radius,
                });
                list.push(DrawCommand::StrokeRect {
                    rect: self.rect,
                    color: style.outline,
                    width: 1.0,
                    radius: style.radius,
                });
                let shown = if self.password {
                    "*".repeat(value.graphemes(true).count())
                } else {
                    value.clone()
                };
                text(
                    list,
                    crate::geometry::Point {
                        x: self.rect.x + style.spacing,
                        y: self.rect.y
                            + (self.rect.height - 14.0 * style.typography_scale * 1.25).max(0.0)
                                * 0.5,
                    },
                    shown,
                );
            }
            WidgetKind::ScrollView { .. } | WidgetKind::ListView { .. } => {
                list.push(DrawCommand::ClipPush(self.rect));
                list.push(DrawCommand::ClipPop);
            }
            WidgetKind::Tabs { items, active } => {
                paint_items(list, self.rect, items, *active, style)
            }
            WidgetKind::Dropdown {
                items,
                selected,
                open,
            }
            | WidgetKind::Menu {
                items,
                selected,
                open,
            } => {
                if let Some(value) = items.get(*selected) {
                    text(
                        list,
                        crate::geometry::Point {
                            x: self.rect.x,
                            y: self.rect.y,
                        },
                        value.clone(),
                    );
                }
                if *open {
                    list.push(DrawCommand::ClipPush(self.rect));
                    paint_items(list, self.rect, items, *selected, style);
                    list.push(DrawCommand::ClipPop);
                }
            }
            WidgetKind::ContextMenu {
                items,
                selected,
                open,
            } => {
                if *open {
                    list.push(DrawCommand::ClipPush(self.rect));
                    for (index, item) in items.iter().enumerate() {
                        if matches!(item.kind, MenuItemKind::Separator) {
                            continue;
                        }
                        let color = if index == *selected {
                            style.primary
                        } else {
                            style.surface_variant
                        };
                        list.push(DrawCommand::FillRect {
                            rect: Rect {
                                x: self.rect.x,
                                y: self.rect.y + index as f32 * 28.0,
                                width: self.rect.width,
                                height: 28.0,
                            },
                            color,
                            radius: style.radius,
                        });
                        list.push(DrawCommand::Text {
                            origin: crate::geometry::Point {
                                x: self.rect.x + 8.0,
                                y: self.rect.y
                                    + index as f32 * 28.0
                                    + (28.0 - 14.0 * style.typography_scale * 1.25).max(0.0) * 0.5,
                            },
                            text: item.label.clone(),
                            color: if index == *selected {
                                style.on_primary
                            } else {
                                style.text
                            },
                            size: 14.0 * style.typography_scale,
                        });
                    }
                    list.push(DrawCommand::ClipPop);
                }
            }
            WidgetKind::Avatar(value) => {
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: style.surface_variant,
                    radius: self.rect.width.min(self.rect.height),
                });
                if let Some(value) = value {
                    text(
                        list,
                        crate::geometry::Point {
                            x: self.rect.x,
                            y: self.rect.y,
                        },
                        value.clone(),
                    );
                }
            }
            WidgetKind::ColorSwatch(value) => {
                let swatch = u32::from_str_radix(value.trim().trim_start_matches('#'), 16)
                    .ok()
                    .filter(|_| value.trim().trim_start_matches('#').len() == 6)
                    .map(kaze_theme::color::RgbaColor::rgb_hex)
                    .unwrap_or(style.primary);
                list.push(DrawCommand::FillRect {
                    rect: self.rect,
                    color: swatch,
                    radius: style.radius,
                });
            }
            WidgetKind::DialogFrame => list.push(DrawCommand::FillRect {
                rect: self.rect,
                color: style.surface_variant,
                radius: style.radius,
            }),
            _ => {}
        }
    }
}
fn paint_items(
    list: &mut DrawList,
    rect: Rect,
    items: &[String],
    active: usize,
    style: &ThemeStyle,
) {
    for (index, value) in items.iter().enumerate() {
        let item_rect = Rect {
            x: rect.x + index as f32 * rect.width / items.len().max(1) as f32,
            y: rect.y,
            width: rect.width / items.len().max(1) as f32,
            height: rect.height,
        };
        if index == active {
            list.push(DrawCommand::FillRect {
                rect: item_rect,
                color: style.primary,
                radius: style.radius,
            });
        }
        list.push(DrawCommand::Text {
            origin: crate::geometry::Point {
                x: item_rect.x,
                y: item_rect.y
                    + (item_rect.height - 14.0 * style.typography_scale * 1.25).max(0.0) * 0.5,
            },
            text: value.clone(),
            color: if index == active {
                style.on_primary
            } else {
                style.text
            },
            size: 14.0 * style.typography_scale,
        });
    }
}
