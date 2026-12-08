use kaze_scripting::ui::ui_tree::{UiTreeNode, UiTreeValue};
use kaze_ui::{widget::Widget, DrawList, Rect, ThemeStyle, UiRoot, WidgetKind};

#[derive(Default)]
pub struct PluginLayer {
    pub root: UiRoot,
}

impl PluginLayer {
    pub fn from_tree(tree: &UiTreeNode, bounds: Rect) -> Self {
        let mut layer = Self {
            root: UiRoot::new(),
        };
        let mut y = bounds.y;
        layer.add_node(tree, bounds.x, &mut y, bounds.width);
        layer
    }

    fn add_node(&mut self, node: &UiTreeNode, x: f32, y: &mut f32, width: f32) {
        let value = |key: &str| node.props.get(key);
        let text = match value("text").or_else(|| value("label")) {
            Some(UiTreeValue::String(text)) => text.clone(),
            _ => String::new(),
        };
        let kind = match node.kind.as_str() {
            "label" | "fill_label" => WidgetKind::Label(text),
            "button" => WidgetKind::Button(text),
            "toggle" => WidgetKind::Toggle(matches!(value("value"), Some(UiTreeValue::Bool(true)))),
            "slider" => {
                let current = number(value("value"), 0.0);
                WidgetKind::Slider {
                    value: current,
                    min: number(value("min"), 0.0),
                    max: number(value("max"), 1.0),
                    step: number(value("step"), 0.0),
                }
            }
            "input" => WidgetKind::TextInput(text),
            "separator" => WidgetKind::Separator,
            "spacer" => WidgetKind::Spacer,
            "select" => WidgetKind::Dropdown {
                items: strings(value("options")),
                selected: 0,
                open: false,
            },
            _ => WidgetKind::Container,
        };
        let height = if matches!(kind, WidgetKind::Separator) {
            1.0
        } else {
            32.0
        };
        let id = self.root.insert(Widget::new(kind));
        self.root.set_rect(
            id,
            Rect {
                x,
                y: *y,
                width,
                height,
            },
        );
        *y += height;
        for child in &node.children {
            self.add_node(child, x + 8.0, y, (width - 8.0).max(0.0));
        }
    }

    pub fn paint(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }
}

fn number(value: Option<&UiTreeValue>, fallback: f32) -> f32 {
    match value {
        Some(UiTreeValue::Number(number)) if number.is_finite() => *number as f32,
        _ => fallback,
    }
}
fn strings(value: Option<&UiTreeValue>) -> Vec<String> {
    match value {
        Some(UiTreeValue::Strings(items)) => items.clone(),
        _ => Vec::new(),
    }
}
