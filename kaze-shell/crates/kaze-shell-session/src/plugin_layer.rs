use kaze_scripting::ui::ui_tree::{UiTreeNode, UiTreeValue};
use kaze_ui::{widget::Widget, DrawList, Rect, ThemeStyle, UiRoot, WidgetKind};

const MAX_PLUGIN_TREE_DEPTH: usize = 64;
const MAX_PLUGIN_TREE_NODES: usize = 4096;

#[derive(Default)]
pub struct PluginLayer {
    pub root: UiRoot,
}

impl PluginLayer {
    pub fn from_tree(tree: &UiTreeNode, bounds: Rect) -> Self {
        let mut layer = Self {
            root: UiRoot::new(),
        };
        let x = if bounds.x.is_finite() { bounds.x } else { 0.0 };
        let mut y = if bounds.y.is_finite() { bounds.y } else { 0.0 };
        let width = if bounds.width.is_finite() {
            bounds.width.max(0.0)
        } else {
            0.0
        };
        let mut remaining = MAX_PLUGIN_TREE_NODES;
        layer.add_node(tree, x, &mut y, width, 0, &mut remaining);
        layer
    }

    fn add_node(
        &mut self,
        node: &UiTreeNode,
        x: f32,
        y: &mut f32,
        width: f32,
        depth: usize,
        remaining: &mut usize,
    ) {
        if depth >= MAX_PLUGIN_TREE_DEPTH || *remaining == 0 {
            return;
        }
        *remaining -= 1;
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
                let raw_min = number(value("min"), 0.0);
                let raw_max = number(value("max"), 1.0);
                let (mut min, mut max) = if raw_min <= raw_max {
                    (raw_min, raw_max)
                } else {
                    (raw_max, raw_min)
                };
                if !(max - min).is_finite() {
                    min = 0.0;
                    max = 1.0;
                }
                let step = number(value("step"), 0.0).max(0.0);
                let current = number(value("value"), min).clamp(min, max);
                WidgetKind::Slider {
                    value: current,
                    min,
                    max,
                    step,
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
            self.add_node(
                child,
                x + 8.0,
                y,
                (width - 8.0).max(0.0),
                depth + 1,
                remaining,
            );
        }
    }

    pub fn paint(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }
}

fn number(value: Option<&UiTreeValue>, fallback: f32) -> f32 {
    match value {
        Some(UiTreeValue::Number(number)) if number.is_finite() => {
            let cast = *number as f32;
            if cast.is_finite() {
                cast
            } else {
                fallback
            }
        }
        _ => fallback,
    }
}
fn strings(value: Option<&UiTreeValue>) -> Vec<String> {
    match value {
        Some(UiTreeValue::Strings(items)) => items.clone(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_ui::input::{InputEvent, Modifiers};
    use kaze_ui::{DrawCommand, Point};
    use std::collections::BTreeMap;

    fn assert_draw_finite(draw: &DrawList) {
        for cmd in &draw.commands {
            match cmd {
                DrawCommand::FillRect { rect, radius, .. } => {
                    assert!(rect.x.is_finite() && rect.y.is_finite());
                    assert!(rect.width.is_finite() && rect.height.is_finite());
                    assert!(radius.is_finite());
                }
                DrawCommand::StrokeRect {
                    rect,
                    width,
                    radius,
                    ..
                } => {
                    assert!(rect.x.is_finite() && rect.y.is_finite());
                    assert!(rect.width.is_finite() && rect.height.is_finite());
                    assert!(width.is_finite() && radius.is_finite());
                }
                DrawCommand::Text { origin, size, .. } => {
                    assert!(origin.x.is_finite() && origin.y.is_finite() && size.is_finite());
                }
                _ => {}
            }
        }
    }

    #[test]
    fn plugin_layer_sanitizes_sliders_and_caps_depth_and_nodes() {
        let mut inverted_props = BTreeMap::new();
        inverted_props.insert("min".to_owned(), UiTreeValue::Number(10.0));
        inverted_props.insert("max".to_owned(), UiTreeValue::Number(5.0));
        inverted_props.insert("value".to_owned(), UiTreeValue::Number(1e300));
        inverted_props.insert("step".to_owned(), UiTreeValue::Number(-2.0));

        let mut wide_props = BTreeMap::new();
        wide_props.insert("min".to_owned(), UiTreeValue::Number(-3e38));
        wide_props.insert("max".to_owned(), UiTreeValue::Number(3e38));
        wide_props.insert("value".to_owned(), UiTreeValue::Number(0.5));

        let tree = UiTreeNode {
            kind: "column".to_owned(),
            children: vec![
                UiTreeNode {
                    kind: "slider".to_owned(),
                    props: inverted_props,
                    ..UiTreeNode::default()
                },
                UiTreeNode {
                    kind: "slider".to_owned(),
                    props: wide_props,
                    ..UiTreeNode::default()
                },
            ],
            ..UiTreeNode::default()
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        };
        let mut layer = PluginLayer::from_tree(&tree, bounds);
        let draw = layer.paint(&ThemeStyle::dark_default());
        assert_draw_finite(&draw);

        layer.root.dispatch_input(InputEvent::Press {
            position: Point { x: 40.0, y: 40.0 },
            button: 1,
        });
        layer
            .root
            .dispatch_input(InputEvent::Move(Point { x: 120.0, y: 40.0 }));
        layer.root.dispatch_input(InputEvent::KeyPress {
            key: "ArrowRight".to_owned(),
            modifiers: Modifiers::default(),
        });
        let draw_after = layer.paint(&ThemeStyle::dark_default());
        assert_draw_finite(&draw_after);

        let mut deep = UiTreeNode {
            kind: "label".to_owned(),
            ..UiTreeNode::default()
        };
        for _ in 0..100 {
            deep = UiTreeNode {
                kind: "column".to_owned(),
                children: vec![deep],
                ..UiTreeNode::default()
            };
        }
        let mut deep_layer = PluginLayer::from_tree(&deep, bounds);
        let deep_draw = deep_layer.paint(&ThemeStyle::dark_default());
        assert_draw_finite(&deep_draw);
        assert!(deep_layer
            .root
            .widget(kaze_ui::tree::WidgetId(MAX_PLUGIN_TREE_DEPTH as u64))
            .is_some());
        assert!(deep_layer
            .root
            .widget(kaze_ui::tree::WidgetId(MAX_PLUGIN_TREE_DEPTH as u64 + 1))
            .is_none());

        let wide_tree = UiTreeNode {
            kind: "column".to_owned(),
            children: (0..(MAX_PLUGIN_TREE_NODES + 100))
                .map(|_| UiTreeNode {
                    kind: "label".to_owned(),
                    ..UiTreeNode::default()
                })
                .collect(),
            ..UiTreeNode::default()
        };
        let wide_layer = PluginLayer::from_tree(&wide_tree, bounds);
        assert!(wide_layer
            .root
            .widget(kaze_ui::tree::WidgetId(MAX_PLUGIN_TREE_NODES as u64))
            .is_some());
        assert!(wide_layer
            .root
            .widget(kaze_ui::tree::WidgetId(MAX_PLUGIN_TREE_NODES as u64 + 1))
            .is_none());
    }
}
