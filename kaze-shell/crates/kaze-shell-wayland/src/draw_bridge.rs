use kaze_render::{
    core::{Color, CornerRadius, Point, Rect},
    scene::RenderCommand,
    Scene,
};
use kaze_ui::{DrawCommand, DrawList};

fn color(value: kaze_theme::color::RgbaColor) -> Color {
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgba(
        channel(value.r),
        channel(value.g),
        channel(value.b),
        channel(value.a),
    )
}

fn rect(value: kaze_ui::Rect) -> Rect {
    Rect::new(
        value.x,
        value.y,
        value.width.max(0.0),
        value.height.max(0.0),
    )
}

pub fn ui_draw_list_to_scene(draw_list: &DrawList, width: u32, height: u32) -> Scene {
    let mut scene = Scene::new(width.max(1), height.max(1));
    let surface_w = width as f32;
    let surface_h = height as f32;
    for (idx, command) in draw_list.commands.iter().enumerate() {
        match command {
            DrawCommand::FillRect {
                rect: bounds,
                color: value,
                radius,
            } => {
                if *radius > 0.0 {
                    scene.push(RenderCommand::RoundedRect {
                        rect: rect(*bounds),
                        radius: CornerRadius::uniform(*radius),
                        color: color(*value),
                    });
                } else {
                    scene.push(RenderCommand::Rect {
                        rect: rect(*bounds),
                        color: color(*value),
                    });
                }
            }
            DrawCommand::StrokeRect {
                rect: bounds,
                color: value,
                width,
                radius,
            } => scene.push(RenderCommand::Border {
                rect: rect(*bounds),
                radius: CornerRadius::uniform(*radius),
                color: color(*value),
                width: width.max(0.0),
            }),
            DrawCommand::Shadow {
                rect: bounds,
                color: value,
                blur,
                offset_x,
                offset_y,
            } => {
                let fills_surface = bounds.x <= 1.0
                    && bounds.y <= 1.0
                    && bounds.x + bounds.width >= surface_w - 1.0
                    && bounds.y + bounds.height >= surface_h - 1.0;
                if !fills_surface {
                    let matched_radius = draw_list.commands[idx + 1..]
                        .iter()
                        .find_map(|next| match next {
                            DrawCommand::FillRect {
                                rect: next_rect,
                                radius,
                                ..
                            } if (next_rect.x - bounds.x).abs() < 1.0
                                && (next_rect.y - bounds.y).abs() < 1.0
                                && (next_rect.width - bounds.width).abs() < 1.0
                                && (next_rect.height - bounds.height).abs() < 1.0 =>
                            {
                                Some(*radius)
                            }
                            _ => None,
                        })
                        .unwrap_or(0.0);
                    scene.push(RenderCommand::Shadow {
                        rect: rect(*bounds),
                        radius: CornerRadius::uniform(matched_radius),
                        color: color(*value),
                        blur: blur.max(0.0),
                        offset: Point::new(*offset_x, *offset_y),
                    });
                }
            }
            DrawCommand::Text {
                origin,
                text,
                color: value,
                size,
            } => scene.push(RenderCommand::Text {
                position: Point::new(origin.x, origin.y),
                text: text.clone(),
                color: color(*value),
                size: size.max(0.0),
            }),
            DrawCommand::ClipPush(bounds) => scene.push(RenderCommand::ClipPush(rect(*bounds))),
            DrawCommand::ClipPop => scene.push(RenderCommand::ClipPop),
            DrawCommand::OpacityPush(value) => {
                scene.push(RenderCommand::OpacityPush(value.clamp(0.0, 1.0)))
            }
            DrawCommand::OpacityPop => scene.push(RenderCommand::OpacityPop),
            DrawCommand::Icon {
                rect: bounds,
                name,
                color: value,
            } => scene.push(RenderCommand::Glyph {
                rect: rect(*bounds),
                name: name.clone(),
                color: color(*value),
            }),
            DrawCommand::Image {
                rect: bounds,
                source,
            } => {
                if let Some(texture) = kaze_render::load_icon_texture(
                    source,
                    bounds.width.round().max(1.0) as u32,
                    bounds.height.round().max(1.0) as u32,
                ) {
                    scene.push(RenderCommand::Image {
                        rect: rect(*bounds),
                        texture,
                    });
                }
            }
        }
    }
    scene
}
