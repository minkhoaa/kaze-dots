use kaze_render::{Color, Rect, RenderCommand, Scene};

pub fn backdrop_scene(width: u32, height: u32, opacity: f32, color: Color) -> Scene {
    let mut scene = Scene::new(width.max(1), height.max(1));
    scene.push(RenderCommand::Rect {
        rect: Rect::new(0.0, 0.0, width as f32, height as f32),
        color: color.with_opacity(opacity),
    });
    scene
}
