use kaze_render::core::{CornerRadius, Texture};
use kaze_render::{Color, Rect, RenderCommand, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotCornerEdge {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub fn corner_masks(width: u32, height: u32, radius: f32, color: Color) -> Scene {
    let mut scene = Scene::new(width.max(1), height.max(1));
    let r = radius.max(0.0);
    for rect in [
        Rect::new(0.0, 0.0, r, r),
        Rect::new(width as f32 - r, 0.0, r, r),
        Rect::new(0.0, height as f32 - r, r, r),
        Rect::new(width as f32 - r, height as f32 - r, r, r),
    ] {
        scene.push(RenderCommand::RoundedRect {
            rect,
            radius: CornerRadius::uniform(r),
            color,
        });
    }
    scene
}

pub fn concave_corner_scene(edge: HotCornerEdge, size: u32, color: Color) -> Scene {
    let dim = size.clamp(2, 128);
    let r = dim as f32;
    let (cx, cy) = match edge {
        HotCornerEdge::TopLeft => (r, r),
        HotCornerEdge::TopRight => (0.0, r),
        HotCornerEdge::BottomLeft => (r, 0.0),
        HotCornerEdge::BottomRight => (0.0, 0.0),
    };
    let mut pixels = vec![0u8; (dim * dim * 4) as usize];
    for py in 0..dim {
        let dy = py as f32 + 0.5 - cy;
        for px in 0..dim {
            let dx = px as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let coverage = (dist - (r - 0.5)).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let alpha = (coverage * f32::from(color.a)).round().clamp(0.0, 255.0) as u8;
                let off = ((py * dim + px) * 4) as usize;
                pixels[off] = color.r;
                pixels[off + 1] = color.g;
                pixels[off + 2] = color.b;
                pixels[off + 3] = alpha;
            }
        }
    }
    let mut scene = Scene::new(dim, dim);
    if let Some(texture) = Texture::new(dim, dim, pixels) {
        scene.push(RenderCommand::Image {
            rect: Rect::new(0.0, 0.0, r, r),
            texture,
        });
    }
    scene
}

pub fn solid_frame_strip_scene(width: u32, height: u32, color: Color) -> Scene {
    let w = width.max(1);
    let h = height.max(1);
    let mut scene = Scene::new(w, h);
    scene.push(RenderCommand::RoundedRect {
        rect: Rect::new(0.0, 0.0, w as f32, h as f32),
        radius: CornerRadius::uniform(0.0),
        color,
    });
    scene
}

pub fn hot_corner_hitbox(edge: HotCornerEdge, width: f32, height: f32, extent: f32) -> Rect {
    let size = extent.max(0.0);
    match edge {
        HotCornerEdge::TopLeft => Rect::new(0.0, 0.0, size, size),
        HotCornerEdge::TopRight => Rect::new((width - size).max(0.0), 0.0, size, size),
        HotCornerEdge::BottomLeft => Rect::new(0.0, (height - size).max(0.0), size, size),
        HotCornerEdge::BottomRight => Rect::new(
            (width - size).max(0.0),
            (height - size).max(0.0),
            size,
            size,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_corner_scene_is_opaque_at_corner_and_transparent_inside() {
        let scene = concave_corner_scene(HotCornerEdge::TopLeft, 16, Color::rgba(0, 0, 0, 255));
        assert_eq!(scene.width, 16);
        assert_eq!(scene.height, 16);
        assert_eq!(scene.commands.len(), 1);
        if let RenderCommand::Image { texture, .. } = &scene.commands[0] {
            assert_eq!(texture.pixels[3], 255);
            let inner = ((15 * 16 + 15) * 4 + 3) as usize;
            assert_eq!(texture.pixels[inner], 0);
        } else {
            panic!("expected image command");
        }
    }

    #[test]
    fn solid_frame_strip_scene_fills_requested_bounds_with_surface_color() {
        let color = Color::rgba(20, 18, 24, 255);
        let scene = solid_frame_strip_scene(1872, 10, color);
        assert_eq!(scene.width, 1872);
        assert_eq!(scene.height, 10);
        assert_eq!(scene.commands.len(), 1);
        match scene.commands[0] {
            RenderCommand::RoundedRect {
                rect,
                radius,
                color: actual,
            } => {
                assert_eq!(rect, Rect::new(0.0, 0.0, 1872.0, 10.0));
                assert_eq!(radius, CornerRadius::uniform(0.0));
                assert_eq!(actual, color);
            }
            _ => panic!("expected rounded rect command"),
        }
    }
}
