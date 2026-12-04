use kaze_ui::widget::Widget;
use kaze_ui::{DrawList, Rect, ThemeStyle, UiRoot, WidgetKind};

pub struct Tooltip {
    pub root: UiRoot,
    pub size: (u32, u32),
}
impl Tooltip {
    pub fn new(text: impl Into<String>, x: f32, y: f32, style: &ThemeStyle) -> Self {
        let text = text.into();
        let width = (text.chars().count() as f32 * 8.0 + style.spacing * 2.0).ceil() as u32;
        let height = 28;
        let mut root = UiRoot::new();
        let bg = root.insert(Widget::new(WidgetKind::Button(text)));
        root.set_rect(
            bg,
            Rect {
                x,
                y,
                width: width as f32,
                height: height as f32,
            },
        );
        Self {
            root,
            size: (width.max(1), height),
        }
    }
    pub fn draw_list(&mut self, style: &ThemeStyle) -> DrawList {
        self.root.paint(style)
    }
    pub fn scene(&mut self, style: &ThemeStyle) -> kaze_render::Scene {
        crate::bridge::draw_list_to_scene(&self.draw_list(style))
    }
}
