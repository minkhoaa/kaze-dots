use kaze_config::Config;
use kaze_ui::input::InputEvent;
use kaze_ui::{DrawCommand, DrawList, Palette, Point, Rect, ThemeStyle, UiRoot};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Bar,
    Widgets,
    Dock,
    Launcher,
    ControlCenter,
    LockScreen,
    Wallpaper,
    Audio,
    Network,
    Notifications,
    Idle,
    Shortcuts,
    Plugins,
    About,
    Panels,
}

impl SettingsTab {
    pub const ALL: [Self; 12] = [
        Self::General,
        Self::Appearance,
        Self::Bar,
        Self::Widgets,
        Self::Dock,
        Self::Launcher,
        Self::ControlCenter,
        Self::Notifications,
        Self::LockScreen,
        Self::Wallpaper,
        Self::Plugins,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Bar => "Bar",
            Self::Widgets => "Widgets",
            Self::Dock => "Dock",
            Self::Launcher => "Launcher",
            Self::ControlCenter => "Control Center",
            Self::LockScreen => "Lock Screen",
            Self::Wallpaper => "Wallpaper",
            Self::Audio => "Audio",
            Self::Network => "Network",
            Self::Notifications => "Notifications",
            Self::Idle => "Idle & Lock",
            Self::Shortcuts => "Shortcuts",
            Self::Plugins => "Plugins",
            Self::About => "About",
            Self::Panels => "Panels",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Appearance => "palette",
            Self::Bar => "layout-navbar",
            Self::Widgets => "widgets",
            Self::Dock => "layout-bottombar",
            Self::Launcher => "search",
            Self::ControlCenter => "sliders",
            Self::LockScreen => "moon",
            Self::Wallpaper => "photo",
            Self::Audio => "volume",
            Self::Network => "wifi",
            Self::Notifications => "bell",
            Self::Idle => "moon",
            Self::Shortcuts => "keyboard",
            Self::Plugins => "puzzle",
            Self::About => "info-circle",
            Self::Panels => "layout-grid",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingValueType {
    Boolean,
    Number,
    String,
    Object,
    Array,
    Null,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingEntry {
    pub section: SettingsTab,
    pub title: String,
    pub description: String,
    pub config_key: String,
    pub value_type: SettingValueType,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPatch {
    pub path: String,
    pub value: Value,
}

pub struct SettingsWindow {
    pub config: Config,
    active: SettingsTab,
    patches: Vec<SettingsPatch>,
    query: String,
    hovered: Option<String>,
    pub focused_widget: Option<String>,
    scroll: usize,
}

impl SettingsWindow {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            active: SettingsTab::Appearance,
            patches: Vec::new(),
            query: String::new(),
            hovered: None,
            focused_widget: None,
            scroll: 0,
        }
    }
    pub fn active_tab(&self) -> SettingsTab {
        self.active
    }
    pub fn select_tab(&mut self, tab: SettingsTab) {
        self.active = tab;
        self.scroll = 0;
    }
    pub fn open_widget(&mut self, widget_name: &str) {
        self.focused_widget = Some(widget_name.to_owned());
        self.active = SettingsTab::Widgets;
        self.scroll = 0;
    }
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn registry(&self) -> Vec<SettingEntry> {
        let value = serde_json::to_value(&self.config).unwrap_or(Value::Null);
        let mut entries = Vec::new();
        registry_walk(&value, String::new(), &mut entries);
        entries
    }
    pub fn search(&self, query: &str) -> Vec<SettingEntry> {
        let needle = normalize(query);
        let mut rows: Vec<_> = self
            .registry()
            .into_iter()
            .filter_map(|entry| {
                let haystack = normalize(&format!(
                    "{} {} {} {}",
                    entry.section.title(),
                    entry.title,
                    entry.description,
                    entry.config_key
                ));
                search_score(&haystack, &needle).map(|score| (score, entry))
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
        rows.into_iter().map(|(_, entry)| entry).collect()
    }
    pub fn set(&mut self, path: impl Into<String>, value: Value) {
        self.patches.push(SettingsPatch {
            path: path.into(),
            value,
        });
    }
    pub fn toggle(&mut self, path: impl Into<String>, value: bool) {
        self.set(path, Value::Bool(value));
    }
    pub fn slider(&mut self, path: impl Into<String>, value: f64) {
        if value.is_finite() {
            self.set(path, Value::from(value));
        }
    }
    pub fn dropdown(&mut self, path: impl Into<String>, value: impl Into<String>) {
        self.set(path, Value::String(value.into()));
    }
    pub fn drain_patches(&mut self) -> Vec<SettingsPatch> {
        std::mem::take(&mut self.patches)
    }

    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> Option<(String, String)> {
        let (position, pressed) = match event {
            InputEvent::Move(point) => (point, false),
            InputEvent::Press { position, button } => (position, button == 1 || button == 0x110),
            InputEvent::Scroll { dy, .. } => {
                let max_scroll = self.visible_entries().len().saturating_sub(1);
                if dy < 0.0 {
                    self.scroll = self.scroll.saturating_add(1).min(max_scroll);
                } else if dy > 0.0 {
                    self.scroll = self.scroll.saturating_sub(1);
                }
                return None;
            }
            InputEvent::KeyPress { key, .. } => {
                match key.as_str() {
                    "Up" => self.active = previous_tab(self.active),
                    "Down" => self.active = next_tab(self.active),
                    "Enter" | "Return" | "KP_Enter" => {
                        if let Some(entry) = self.visible_entries().get(self.scroll) {
                            if let Some(value) = value_at(&self.config, &entry.config_key) {
                                let next = toggle_value_for(&entry.config_key, value)?;
                                let text = value_text(&next);
                                self.set(entry.config_key.clone(), next);
                                return Some((entry.config_key.clone(), text));
                            }
                        }
                    }
                    "Escape" => self.focused_widget = None,
                    _ => {}
                }
                return None;
            }
            InputEvent::Leave => {
                self.hovered = None;
                return None;
            }
            _ => return None,
        };
        let side = 180.0_f32.min(bounds.width);
        for (index, tab) in SettingsTab::ALL.iter().enumerate() {
            let rect = Rect {
                x: bounds.x + 10.0,
                y: bounds.y + 78.0 + index as f32 * 36.0,
                width: side - 20.0,
                height: 32.0,
            };
            if rect.contains(position) {
                self.hovered = Some(format!("tab-{index}"));
                if pressed {
                    self.select_tab(*tab);
                }
                return None;
            }
        }
        if self.active == SettingsTab::Widgets {
            if let Some(name) = self.focused_widget.as_deref() {
                let rect = setting_rect(bounds, side, 0);
                if rect.contains(position) && pressed {
                    let path = format!("widget.{name}.enabled");
                    let currently_enabled = self
                        .config
                        .widgets
                        .get(name)
                        .is_none_or(|widget| widget.get_bool("enabled", true));
                    let next = !currently_enabled;
                    self.set(path.clone(), Value::Bool(next));
                    return Some((path, next.to_string()));
                }
            }
        }
        let entries = self.visible_entries();
        let offset =
            usize::from(self.active == SettingsTab::Widgets && self.focused_widget.is_some());
        for (index, entry) in entries.iter().enumerate().skip(self.scroll) {
            let rect = setting_rect(bounds, side, index - self.scroll + offset);
            if rect.contains(position) {
                self.hovered = Some(format!("setting-{index}"));
                if pressed {
                    let value = value_at(&self.config, &entry.config_key)?;
                    let next = if let Some(unsigned) = value.as_u64() {
                        let (decrease, _increase) = stepper_rects(rect);
                        let stepped = if decrease.contains(position) {
                            unsigned.saturating_sub(1)
                        } else {
                            unsigned.saturating_add(1)
                        };
                        Value::from(stepped)
                    } else if let Some(signed) = value.as_i64() {
                        let (decrease, _increase) = stepper_rects(rect);
                        let delta: i64 = if decrease.contains(position) { -1 } else { 1 };
                        Value::from(signed.saturating_add(delta))
                    } else if let Some(number) = value.as_f64() {
                        let (decrease, _increase) = stepper_rects(rect);
                        let amount = if decrease.contains(position) {
                            -1.0
                        } else {
                            1.0
                        };
                        Value::from(number + amount)
                    } else {
                        toggle_value_for(&entry.config_key, value)?
                    };
                    let text = value_text(&next);
                    self.set(entry.config_key.clone(), next);
                    return Some((entry.config_key.clone(), text));
                }
                return None;
            }
        }
        self.hovered = None;
        None
    }

    fn visible_entries(&self) -> Vec<SettingEntry> {
        if self.query.is_empty() {
            self.registry()
                .into_iter()
                .filter(|entry| entry.section == self.active)
                .collect()
        } else {
            self.search(&self.query)
        }
    }

    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, DrawList) {
        let mut draw = DrawList::default();
        let palette = Palette::from_theme_style(style);
        let panel = bounds;
        draw.push(DrawCommand::Shadow {
            rect: panel,
            color: Palette::with_alpha(palette.shadow, 0.24),
            blur: 24.0,
            offset_x: 0.0,
            offset_y: 8.0,
        });
        draw.push_pill(
            panel,
            20.0,
            Palette::with_alpha(palette.surface, 0.94),
            Some(palette.outline_variant),
        );
        text(
            &mut draw,
            style,
            panel.x + 18.0,
            panel.y + 12.0,
            "Settings",
            20.0,
        );
        let side = 180.0_f32.min(bounds.width);
        let search = Rect {
            x: bounds.x + 10.0,
            y: bounds.y + 40.0,
            width: side - 20.0,
            height: 30.0,
        };
        draw.push_pill(search, 9.0, palette.surface_container_high, None);
        draw.push(DrawCommand::Icon {
            rect: Rect {
                x: search.x + 8.0,
                y: search.y + 7.0,
                width: 16.0,
                height: 16.0,
            },
            name: "search".to_owned(),
            color: palette.on_surface_variant,
        });
        text(
            &mut draw,
            style,
            search.x + 30.0,
            search.y + 7.0,
            if self.query.is_empty() {
                "Search"
            } else {
                &self.query
            },
            12.0,
        );
        for (i, tab) in SettingsTab::ALL.iter().enumerate() {
            let rect = Rect {
                x: bounds.x + 10.0,
                y: bounds.y + 78.0 + i as f32 * 36.0,
                width: side - 20.0,
                height: 32.0,
            };
            let active = *tab == self.active;
            let hovered = self.hovered.as_deref() == Some(format!("tab-{i}").as_str());
            if active || hovered {
                draw.push_pill(
                    rect,
                    16.0,
                    if active {
                        Palette::with_alpha(palette.primary, 0.16)
                    } else {
                        palette.hover
                    },
                    None,
                );
            }
            draw.push(DrawCommand::Icon {
                rect: Rect {
                    x: rect.x + 9.0,
                    y: rect.y + 8.0,
                    width: 16.0,
                    height: 16.0,
                },
                name: tab.icon().to_owned(),
                color: if active {
                    palette.primary
                } else {
                    palette.on_surface_variant
                },
            });
            text(
                &mut draw,
                style,
                rect.x + 32.0,
                rect.y + 8.0,
                tab.title(),
                13.0,
            );
            draw.push_hit(format!("tab-{i}"), rect);
        }
        let found = self.visible_entries();
        if self.active == SettingsTab::Widgets {
            if let Some(name) = self.focused_widget.as_deref() {
                let rect = setting_rect(bounds, side, 0);
                draw.push_pill(rect, 10.0, palette.surface_container_high, None);
                text(&mut draw, style, rect.x + 12.0, rect.y + 9.0, name, 14.0);
                text(
                    &mut draw,
                    style,
                    rect.x + 12.0,
                    rect.y + 36.0,
                    "Widget enabled",
                    10.0,
                );
                draw.push_hit("focused-widget-enabled", rect);
            }
        }
        text(
            &mut draw,
            style,
            bounds.x + side + 16.0,
            bounds.y + 14.0,
            self.active.title(),
            20.0,
        );
        let offset =
            usize::from(self.active == SettingsTab::Widgets && self.focused_widget.is_some());
        for (index, entry) in found.iter().enumerate().skip(self.scroll) {
            let rect = setting_rect(bounds, side, index - self.scroll + offset);
            if rect.y + rect.height > bounds.y + bounds.height {
                break;
            }
            draw.push_pill(
                rect,
                12.0,
                palette.surface_container,
                Some(palette.outline_variant),
            );
            text(
                &mut draw,
                style,
                rect.x + 12.0,
                rect.y + 9.0,
                &entry.title,
                14.0,
            );
            text(
                &mut draw,
                style,
                rect.x + 12.0,
                rect.y + 40.0,
                &entry.description,
                10.0,
            );
            if let Some(value) = value_at(&self.config, &entry.config_key) {
                match value {
                    Value::Bool(enabled) => {
                        let toggle = Rect {
                            x: rect.x + rect.width - 48.0,
                            y: rect.y + 15.0,
                            width: 40.0,
                            height: 24.0,
                        };
                        draw.push_pill(
                            toggle,
                            12.0,
                            if enabled {
                                palette.primary
                            } else {
                                palette.surface_container_highest
                            },
                            None,
                        );
                        draw.push(DrawCommand::FillRect {
                            rect: Rect {
                                x: toggle.x + if enabled { 20.0 } else { 4.0 },
                                y: toggle.y + 4.0,
                                width: 16.0,
                                height: 16.0,
                            },
                            color: if enabled {
                                palette.on_primary
                            } else {
                                palette.on_surface_variant
                            },
                            radius: 8.0,
                        });
                    }
                    Value::Number(number) => {
                        let (decrease, increase) = stepper_rects(rect);
                        draw.push_pill(
                            decrease,
                            8.0,
                            palette.surface_container_highest,
                            Some(palette.outline_variant),
                        );
                        draw.push_pill(
                            increase,
                            8.0,
                            palette.surface_container_highest,
                            Some(palette.outline_variant),
                        );
                        text(
                            &mut draw,
                            style,
                            decrease.x + 8.0,
                            decrease.y + 4.0,
                            "-",
                            13.0,
                        );
                        text(
                            &mut draw,
                            style,
                            increase.x + 8.0,
                            increase.y + 4.0,
                            "+",
                            13.0,
                        );
                        let formatted = format_number(&number);
                        let num_w = formatted.len() as f32 * 6.8;
                        text(
                            &mut draw,
                            style,
                            (decrease.x - num_w - 10.0).max(rect.x + 180.0),
                            decrease.y + 5.0,
                            &formatted,
                            11.0,
                        );
                        draw.push_hit(format!("setting-{index}-decrease"), decrease);
                        draw.push_hit(format!("setting-{index}-increase"), increase);
                    }
                    Value::Null => {
                        draw.push(DrawCommand::Text {
                            origin: Point {
                                x: rect.x + rect.width - 68.0,
                                y: rect.y + 19.0,
                            },
                            text: "Default".to_owned(),
                            color: palette.on_surface_variant,
                            size: 11.0,
                        });
                    }
                    other => {
                        let value = other
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| other.to_string());
                        let text_w = value.chars().count() as f32 * 6.5;
                        text(
                            &mut draw,
                            style,
                            (rect.x + rect.width - text_w - 14.0).max(rect.x + 220.0),
                            rect.y + 19.0,
                            &value,
                            11.0,
                        );
                        if entry.config_key.ends_with(".position") {
                            text(
                                &mut draw,
                                style,
                                rect.x + rect.width - 112.0,
                                rect.y + 36.0,
                                "top bottom left right",
                                9.0,
                            );
                        }
                    }
                }
            }
            draw.push_hit(format!("setting-{index}"), rect);
        }
        (UiRoot::new(), draw)
    }
}

fn stepper_rects(rect: Rect) -> (Rect, Rect) {
    (
        Rect {
            x: rect.x + rect.width - 58.0,
            y: rect.y + 14.0,
            width: 22.0,
            height: 24.0,
        },
        Rect {
            x: rect.x + rect.width - 30.0,
            y: rect.y + 14.0,
            width: 22.0,
            height: 24.0,
        },
    )
}

fn setting_rect(bounds: Rect, side: f32, row: usize) -> Rect {
    Rect {
        x: bounds.x + side + 16.0,
        y: bounds.y + 56.0 + row as f32 * 60.0,
        width: (bounds.width - side - 32.0).max(0.0),
        height: 52.0,
    }
}

fn toggle_value_for(path: &str, value: Value) -> Option<Value> {
    match value {
        Value::Bool(value) => Some(Value::Bool(!value)),
        Value::Number(value) => Some(Value::from(value.as_f64()? + 1.0)),
        Value::String(value) => {
            let options: &[&str] = if path.ends_with(".position") {
                &["top", "bottom", "left", "right"]
            } else if path.ends_with(".mode") {
                &["dark", "light"]
            } else {
                &["auto", "manual"]
            };
            let index = options.iter().position(|item| *item == value).unwrap_or(0);
            Some(Value::String(
                options[(index + 1) % options.len()].to_owned(),
            ))
        }
        _ => None,
    }
}

fn format_number(number: &serde_json::Number) -> String {
    if let Some(v) = number.as_i64() {
        return v.to_string();
    }
    if let Some(v) = number.as_u64() {
        return v.to_string();
    }
    if let Some(v) = number.as_f64() {
        let rounded = format!("{v:.2}");
        let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
        return if trimmed.is_empty() || trimmed == "-0" {
            "0".to_owned()
        } else {
            trimmed.to_owned()
        };
    }
    number.to_string()
}

fn value_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

fn previous_tab(tab: SettingsTab) -> SettingsTab {
    let index = SettingsTab::ALL
        .iter()
        .position(|item| *item == tab)
        .unwrap_or(0);
    SettingsTab::ALL[index.saturating_sub(1)]
}

fn next_tab(tab: SettingsTab) -> SettingsTab {
    let index = SettingsTab::ALL
        .iter()
        .position(|item| *item == tab)
        .unwrap_or(0);
    SettingsTab::ALL[(index + 1).min(SettingsTab::ALL.len() - 1)]
}

fn value_at(config: &Config, path: &str) -> Option<Value> {
    let value = serde_json::to_value(config).ok()?;
    path.split('.')
        .try_fold(&value, |current, part| current.get(part))
        .cloned()
}

fn registry_walk(value: &Value, path: String, out: &mut Vec<SettingEntry>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let next = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                registry_walk(child, next, out);
            }
        }
        leaf => {
            let section = match path.split('.').next().unwrap_or("") {
                "appearance" | "theme" | "color_scheme" | "colors" | "shell" => {
                    SettingsTab::Appearance
                }
                "bar" => SettingsTab::Bar,
                "widgets" | "widget" => SettingsTab::Widgets,
                "dock" => SettingsTab::Dock,
                "launcher" => SettingsTab::Launcher,
                "control_center" | "controlcenter" => SettingsTab::ControlCenter,
                "lockscreen" | "lock_screen" | "idle" | "lock" => SettingsTab::LockScreen,
                "wallpaper" => SettingsTab::Wallpaper,
                "audio" => SettingsTab::Audio,
                "network" => SettingsTab::Network,
                "notifications" => SettingsTab::Notifications,
                "shortcuts" | "keybinds" => SettingsTab::General,
                "plugins" => SettingsTab::Plugins,
                _ => SettingsTab::General,
            };
            let value_type = match leaf {
                Value::Bool(_) => SettingValueType::Boolean,
                Value::Number(_) => SettingValueType::Number,
                Value::String(_) => SettingValueType::String,
                Value::Array(_) => SettingValueType::Array,
                Value::Object(_) => SettingValueType::Object,
                Value::Null => SettingValueType::Null,
            };
            let title = path.rsplit('.').next().unwrap_or(&path).replace('_', " ");
            out.push(SettingEntry {
                section,
                title,
                description: format!("Configure {}", path),
                config_key: path,
                value_type,
            });
        }
    }
}

pub fn matches_normalized_setting_query(search_text: &str, normalized_query: &str) -> bool {
    normalized_query.is_empty() || search_text.contains(normalized_query)
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn search_score(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || haystack == needle {
        Some(0)
    } else if haystack.starts_with(needle) {
        Some(1)
    } else if haystack
        .split_whitespace()
        .any(|word| word.starts_with(needle))
    {
        Some(2)
    } else {
        haystack.find(needle).map(|_| 3)
    }
}
fn text(draw: &mut DrawList, style: &ThemeStyle, x: f32, y: f32, value: &str, size: f32) {
    draw.push(DrawCommand::Text {
        origin: Point { x, y },
        text: value.to_owned(),
        color: style.text,
        size,
    });
}

#[cfg(test)]
mod tests {
    use super::{SettingsTab, SettingsWindow};
    use kaze_config::Config;
    use kaze_ui::input::InputEvent;
    use kaze_ui::{Point, Rect};

    fn bounds() -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        }
    }

    #[test]
    fn open_widget_selects_widgets_category_and_focus() {
        let mut settings = SettingsWindow::new(Config::default());
        settings.open_widget("clock");
        assert_eq!(settings.active_tab(), SettingsTab::Widgets);
        assert_eq!(settings.focused_widget.as_deref(), Some("clock"));
    }

    #[test]
    fn sidebar_switches_categories_with_wayland_button() {
        let mut settings = SettingsWindow::new(Config::default());
        settings.handle_pointer(
            InputEvent::Press {
                position: Point {
                    x: 60.0,
                    y: 78.0 + 3.0 * 36.0 + 10.0,
                },
                button: 0x110,
            },
            bounds(),
        );
        assert_eq!(settings.active_tab(), SettingsTab::Widgets);
    }

    #[test]
    fn focused_widget_control_emits_patch_with_wayland_button() {
        let mut settings = SettingsWindow::new(Config::default());
        settings.open_widget("clock");
        let result = settings.handle_pointer(
            InputEvent::Press {
                position: Point { x: 300.0, y: 70.0 },
                button: 0x110,
            },
            bounds(),
        );
        assert_eq!(
            result.map(|item| item.0),
            Some("widget.clock.enabled".to_owned())
        );
        let patches = settings.drain_patches();
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].path, "widget.clock.enabled");
    }
}
