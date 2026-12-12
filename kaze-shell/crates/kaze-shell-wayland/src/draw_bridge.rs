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

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn nonneg_finite(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn rect(value: kaze_ui::Rect) -> Rect {
    Rect::new(
        finite_or_zero(value.x),
        finite_or_zero(value.y),
        nonneg_finite(value.width),
        nonneg_finite(value.height),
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
                let r = nonneg_finite(*radius);
                if r > 0.0 {
                    scene.push(RenderCommand::RoundedRect {
                        rect: rect(*bounds),
                        radius: CornerRadius::uniform(r),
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
                radius: CornerRadius::uniform(nonneg_finite(*radius)),
                color: color(*value),
                width: nonneg_finite(*width),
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
                        radius: CornerRadius::uniform(nonneg_finite(matched_radius)),
                        color: color(*value),
                        blur: nonneg_finite(*blur),
                        offset: Point::new(finite_or_zero(*offset_x), finite_or_zero(*offset_y)),
                    });
                }
            }
            DrawCommand::Text {
                origin,
                text,
                color: value,
                size,
            } => scene.push(RenderCommand::Text {
                position: Point::new(finite_or_zero(origin.x), finite_or_zero(origin.y)),
                text: text.clone(),
                color: color(*value),
                size: nonneg_finite(*size),
            }),
            DrawCommand::ClipPush(bounds) => scene.push(RenderCommand::ClipPush(rect(*bounds))),
            DrawCommand::ClipPop => scene.push(RenderCommand::ClipPop),
            DrawCommand::OpacityPush(value) => {
                let opacity = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                scene.push(RenderCommand::OpacityPush(opacity));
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
                let w = nonneg_finite(bounds.width).round().clamp(1.0, 4096.0) as u32;
                let h = nonneg_finite(bounds.height).round().clamp(1.0, 4096.0) as u32;
                if let Some(texture) = kaze_render::load_icon_texture(source, w, h) {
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
                let w = nonneg_finite(bounds.width).round().clamp(1.0, 4096.0) as u32;
                let h = nonneg_finite(bounds.height).round().clamp(1.0, 4096.0) as u32;
                if let Some(texture) = kaze_render::load_icon_texture(source, w, h) {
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
        }
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_render::SoftwareRenderer;
    use kaze_theme::color::RgbaColor;

    #[test]
    fn draw_bridge_sanitizes_negative_and_non_finite_ui_commands() {
        let mut list = DrawList::default();
        list.commands.push(DrawCommand::StrokeRect {
            rect: kaze_ui::Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 20.0,
            },
            color: RgbaColor::rgba(1.0, 1.0, 1.0, 1.0),
            width: -2.0,
            radius: -5.0,
        });
        list.commands.push(DrawCommand::OpacityPush(f32::NAN));
        list.commands.push(DrawCommand::FillRect {
            rect: kaze_ui::Rect {
                x: f32::NAN,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            color: RgbaColor::rgba(1.0, 0.0, 0.0, 1.0),
            radius: f32::NAN,
        });
        list.commands.push(DrawCommand::OpacityPop);
        let scene = ui_draw_list_to_scene(&list, 32, 32);
        assert!(SoftwareRenderer::new(1.0).render(&scene, None).is_ok());
    }
}
