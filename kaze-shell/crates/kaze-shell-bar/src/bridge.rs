use kaze_render::core::CornerRadius;
use kaze_render::{Color, Point as RenderPoint, Rect as RenderRect, RenderCommand, Scene};
use kaze_ui::{DrawCommand, DrawList};

fn color(value: kaze_theme::color::RgbaColor) -> Color {
    Color::rgba(
        (value.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (value.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (value.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (value.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn rect(value: kaze_ui::Rect) -> RenderRect {
    RenderRect::new(value.x, value.y, value.width, value.height)
}

pub fn draw_list_to_scene(list: &DrawList) -> Scene {
    let mut width: f32 = 1.0;
    let mut height: f32 = 1.0;
    for command in &list.commands {
        let bounds = match command {
            DrawCommand::FillRect { rect, .. }
            | DrawCommand::StrokeRect { rect, .. }
            | DrawCommand::Shadow { rect, .. }
            | DrawCommand::Icon { rect, .. }
            | DrawCommand::Image { rect, .. }
            | DrawCommand::TintedImage { rect, .. }
            | DrawCommand::ClipPush(rect) => Some(*rect),
            DrawCommand::Text {
                origin, text, size, ..
            } => Some(kaze_ui::Rect {
                x: origin.x,
                y: origin.y - size,
                width: text.chars().count() as f32 * size * 0.7,
                height: size * 1.3,
            }),
            _ => None,
        };
        if let Some(bounds) = bounds {
            if bounds.x.is_finite() && bounds.width.is_finite() {
                width = width.max((bounds.x + bounds.width).ceil());
            }
            if bounds.y.is_finite() && bounds.height.is_finite() {
                height = height.max((bounds.y + bounds.height).ceil());
            }
        }
    }
    let mut scene = Scene::new(
        width.clamp(1.0, 16384.0) as u32,
        height.clamp(1.0, 16384.0) as u32,
    );
    for command in &list.commands {
        match command {
            DrawCommand::FillRect {
                rect: bounds,
                color: tint,
                radius,
            } => scene.push(RenderCommand::RoundedRect {
                rect: rect(*bounds),
                radius: CornerRadius::uniform(*radius),
                color: color(*tint),
            }),
            DrawCommand::StrokeRect {
                rect: bounds,
                color: tint,
                width,
                radius,
            } => scene.push(RenderCommand::Border {
                rect: rect(*bounds),
                radius: CornerRadius::uniform(*radius),
                color: color(*tint),
                width: *width,
            }),
            DrawCommand::Shadow {
                rect: bounds,
                color: tint,
                blur,
                offset_x,
                offset_y,
            } => scene.push(RenderCommand::Shadow {
                rect: rect(*bounds),
                radius: CornerRadius::default(),
                color: color(*tint),
                blur: *blur,
                offset: RenderPoint::new(*offset_x, *offset_y),
            }),
            DrawCommand::Text {
                origin,
                text,
                color: tint,
                size,
            } => scene.push(RenderCommand::Text {
                position: RenderPoint::new(origin.x, origin.y),
                text: text.clone(),
                color: color(*tint),
                size: *size,
            }),
            DrawCommand::Icon {
                rect: bounds,
                name,
                color: tint,
            } => scene.push(RenderCommand::Glyph {
                rect: rect(*bounds),
                name: name.clone(),
                color: color(*tint),
            }),
            DrawCommand::Image {
                rect: bounds,
                source,
            } => {
                if let Some(texture) = kaze_render::load_icon_texture_async(
                    source,
                    bounds.width.max(1.0).round() as u32,
                    bounds.height.max(1.0).round() as u32,
                ) {
                    scene.push(RenderCommand::Image {
                        rect: rect(*bounds),
                        texture,
                    });
                }
            }
            DrawCommand::TintedImage {
                rect: bounds,
                source,
                tint,
            } => {
                if let Some(texture) = kaze_render::load_icon_texture_async(
                    source,
                    bounds.width.max(1.0).round() as u32,
                    bounds.height.max(1.0).round() as u32,
                ) {
                    let c = color(*tint);
                    let mut pixels = (*texture.pixels).clone();
                    for px in pixels.as_chunks_mut::<4>().0 {
                        px[0] = c.r;
                        px[1] = c.g;
                        px[2] = c.b;
                        px[3] = ((u16::from(px[3]) * u16::from(c.a) + 127) / 255) as u8;
                    }
                    if let Some(tinted) =
                        kaze_render::core::Texture::new(texture.width, texture.height, pixels)
                    {
                        scene.push(RenderCommand::Image {
                            rect: rect(*bounds),
                            texture: tinted,
                        });
                    }
                }
            }
            DrawCommand::ClipPush(bounds) => scene.push(RenderCommand::ClipPush(rect(*bounds))),
            DrawCommand::ClipPop => scene.push(RenderCommand::ClipPop),
            DrawCommand::OpacityPush(value) => scene.push(RenderCommand::OpacityPush(*value)),
            DrawCommand::OpacityPop => scene.push(RenderCommand::OpacityPop),
        }
    }
    scene
}
