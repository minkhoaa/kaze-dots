use crate::widget::{MenuItem, MenuItemKind, Widget, WidgetKind};
pub fn label(text: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::Label(text.into()))
}
pub fn icon(name: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::Icon(name.into()))
}
pub fn button(text: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::Button(text.into()))
}
pub fn toggle(value: bool) -> Widget {
    Widget::new(WidgetKind::Toggle(value))
}
pub fn switch(value: bool) -> Widget {
    toggle(value)
}
pub fn checkbox(value: bool) -> Widget {
    Widget::new(WidgetKind::Checkbox(value))
}
pub fn slider(value: f32, min: f32, max: f32, step: f32) -> Widget {
    Widget::new(WidgetKind::Slider {
        value: if min.is_finite() && max.is_finite() && min < max {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                min
            }
        } else {
            0.0
        },
        min: if min.is_finite() && max.is_finite() && min < max {
            min
        } else {
            0.0
        },
        max: if min.is_finite() && max.is_finite() && min < max {
            max
        } else {
            1.0
        },
        step: if step.is_finite() { step.abs() } else { 0.0 },
    })
}
pub fn progress_bar(value: f32) -> Widget {
    let clamped = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Widget::new(WidgetKind::Progress(clamped))
}
pub fn text_input(value: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::TextInput(value.into()))
}
pub fn search_box(value: impl Into<String>) -> Widget {
    text_input(value)
}
pub fn card() -> Widget {
    Widget::new(WidgetKind::Container)
}
pub fn badge(text: impl Into<String>) -> Widget {
    label(text)
}
pub fn separator() -> Widget {
    Widget::new(WidgetKind::Separator)
}
pub fn scroll_view() -> Widget {
    Widget::new(WidgetKind::ScrollView { offset: 0.0 })
}
pub fn list_view() -> Widget {
    Widget::new(WidgetKind::ListView {
        offset: 0.0,
        selected: 0,
    })
}
pub fn dropdown() -> Widget {
    dropdown_with_items(Vec::new())
}
pub fn dropdown_with_items(items: Vec<String>) -> Widget {
    Widget::new(WidgetKind::Dropdown {
        items,
        selected: 0,
        open: false,
    })
}
pub fn select() -> Widget {
    dropdown()
}
pub fn menu() -> Widget {
    menu_with_items(Vec::new())
}
pub fn menu_with_items(items: Vec<String>) -> Widget {
    Widget::new(WidgetKind::Menu {
        items,
        selected: 0,
        open: false,
    })
}
pub fn popup_menu() -> Widget {
    menu()
}
pub fn tabs() -> Widget {
    tabs_with_items(Vec::new())
}
pub fn tabs_with_items(items: Vec<String>) -> Widget {
    Widget::new(WidgetKind::Tabs { items, active: 0 })
}
pub fn tooltip(text: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::Tooltip(text.into()))
}
pub fn avatar() -> Widget {
    Widget::new(WidgetKind::Avatar(None))
}
pub fn color_swatch() -> Widget {
    Widget::new(WidgetKind::ColorSwatch(String::new()))
}
pub fn dialog_frame() -> Widget {
    Widget::new(WidgetKind::DialogFrame)
}
pub fn context_menu() -> Widget {
    context_menu_with_items(Vec::new())
}
pub fn context_menu_with_items(items: Vec<MenuItem>) -> Widget {
    Widget::new(WidgetKind::ContextMenu {
        items,
        selected: 0,
        open: false,
    })
}
pub fn menu_item(label: impl Into<String>, kind: MenuItemKind) -> MenuItem {
    MenuItem {
        label: label.into(),
        kind,
    }
}
pub fn icon_button(name: impl Into<String>) -> Widget {
    Widget::new(WidgetKind::Button(name.into()))
}
