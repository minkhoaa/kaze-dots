use kaze_render::animation::{AnimationManager, Easing, SpringAnimation};
use kaze_render::codecs::{load_icon_texture, rasterize_svg};
use kaze_render::core::{Color, CornerRadius, Rect, ShmBufferPool};
use kaze_render::scene::{RenderCommand, Scene};
use kaze_render::text::TextEngine;
use kaze_render::SoftwareRenderer;

#[test]
fn shapes_render_expected_pixels() {
    let mut scene = Scene::new(32, 32);
    scene.push(RenderCommand::RoundedRect {
        rect: Rect::new(2.0, 2.0, 14.0, 14.0),
        radius: CornerRadius::uniform(3.0),
        color: Color::rgba(255, 0, 0, 255),
    });
    scene.push(RenderCommand::Border {
        rect: Rect::new(18.0, 2.0, 12.0, 12.0),
        radius: CornerRadius::uniform(2.0),
        color: Color::WHITE,
        width: 2.0,
    });
    let rendered = SoftwareRenderer::new(1.0).render(&scene, None);
    assert!(rendered.is_ok());
    if let Ok(pixmap) = rendered {
        assert!(pixmap.pixel(8, 8).is_some_and(|pixel| pixel.alpha() > 0));
        assert!(pixmap.pixel(18, 7).is_some_and(|pixel| pixel.alpha() > 0));
    }
}

#[test]
fn clip_and_damage_limit_rasterization() {
    let mut scene = Scene::new(20, 20);
    scene.push(RenderCommand::ClipPush(Rect::new(0.0, 0.0, 5.0, 5.0)));
    scene.push(RenderCommand::Rect {
        rect: Rect::new(0.0, 0.0, 20.0, 20.0),
        color: Color::WHITE,
    });
    scene.push(RenderCommand::ClipPop);
    let rendered = SoftwareRenderer::new(1.0).render(&scene, None);
    assert!(rendered.is_ok());
    if let Ok(pixmap) = rendered {
        assert!(pixmap.pixel(2, 2).is_some_and(|pixel| pixel.alpha() > 0));
        assert!(pixmap.pixel(10, 10).is_some_and(|pixel| pixel.alpha() == 0));
    }
}

#[test]
fn material_icon_lookup_and_glyph_rendering_work() {
    assert!(kaze_render::has_icon_glyph("search"));
    assert!(kaze_render::has_icon_glyph("kaze-shell"));
    let mut scene = Scene::new(32, 32);
    scene.push(RenderCommand::Glyph {
        rect: Rect::new(4.0, 4.0, 24.0, 24.0),
        name: "search".to_owned(),
        color: Color::WHITE,
    });
    let rendered = SoftwareRenderer::new(1.0).render(&scene, None);
    assert!(rendered.is_ok());
    if let Ok(pixmap) = rendered {
        assert!(pixmap.data().iter().any(|pixel| *pixel != 0));
    }
}

#[test]
fn cached_svg_icon_loading_works() {
    let texture = load_icon_texture("kaze-shell.svg", 32, 32);
    assert!(texture.is_some_and(|texture| texture.width == 32
        && texture.height == 32
        && texture.pixels.iter().any(|pixel| *pixel != 0)));
}

#[test]
fn text_measurement_and_svg_rasterization_work() {
    let mut engine = TextEngine::new();
    let metrics = engine.measure("Render", 16.0, 200.0);
    assert!(metrics.width > 0.0);
    assert!(metrics.height > 0.0);
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\" fill=\"#ff0000\"/></svg>";
    let image = rasterize_svg(svg, 2.0);
    assert!(image.is_ok());
    if let Ok(image) = image {
        assert_eq!((image.width, image.height), (16, 16));
        assert!(image.pixels.iter().any(|value| *value != 0));
    }
}

#[test]
fn blur_radii_gradient_and_empty_damage_are_distinct() {
    let mut scene = Scene::new(24, 20);
    scene.push(RenderCommand::Rect {
        rect: Rect::new(0.0, 0.0, 12.0, 20.0),
        color: Color::rgba(255, 0, 0, 255),
    });
    scene.push(RenderCommand::Rect {
        rect: Rect::new(12.0, 0.0, 12.0, 20.0),
        color: Color::rgba(0, 0, 255, 255),
    });
    scene.push(RenderCommand::BlurRegion {
        rect: Rect::new(2.0, 2.0, 20.0, 16.0),
        radius: 3,
    });
    let blurred = SoftwareRenderer::new(1.0).render(&scene, None);
    assert!(blurred.is_ok());
    if let Ok(pixmap) = blurred {
        let sample = pixmap
            .pixel(11, 10)
            .map(|pixel| (pixel.red(), pixel.green(), pixel.blue()));
        assert!(sample.is_some_and(|pixel| pixel.0 > 0 && pixel.2 > 0 && pixel.1 != 128));
    }

    let mut rounded = Scene::new(20, 20);
    rounded.push(RenderCommand::RoundedRect {
        rect: Rect::new(2.0, 2.0, 16.0, 16.0),
        radius: CornerRadius {
            top_left: 6.0,
            top_right: 6.0,
            bottom_right: 0.0,
            bottom_left: 0.0,
        },
        color: Color::WHITE,
    });
    let rendered = SoftwareRenderer::new(1.0).render(&rounded, None);
    assert!(rendered.is_ok());
    if let Ok(pixmap) = rendered {
        assert!(pixmap.pixel(2, 2).is_some_and(|pixel| pixel.alpha() == 0));
        assert!(pixmap.pixel(17, 2).is_some_and(|pixel| pixel.alpha() == 0));
        assert!(pixmap.pixel(2, 17).is_some_and(|pixel| pixel.alpha() > 0));
        assert!(pixmap.pixel(17, 17).is_some_and(|pixel| pixel.alpha() > 0));
    }

    let mut gradient = Scene::new(20, 20);
    gradient.push(RenderCommand::LinearGradient {
        rect: Rect::new(0.0, 0.0, 20.0, 20.0),
        start: Color::rgba(255, 0, 0, 255),
        end: Color::rgba(0, 0, 255, 255),
        angle: std::f32::consts::FRAC_PI_4,
    });
    let rendered = SoftwareRenderer::new(1.0).render(&gradient, None);
    assert!(rendered.is_ok());
    if let Ok(pixmap) = rendered {
        let a = pixmap.pixel(2, 2).map(|pixel| pixel.red());
        let b = pixmap.pixel(17, 2).map(|pixel| pixel.red());
        let c = pixmap.pixel(2, 17).map(|pixel| pixel.red());
        assert!(a.zip(b).zip(c).is_some_and(|((a, b), c)| a != b && a != c));
    }

    let mut damage = kaze_render::DamageRegion::new();
    damage.add(Rect::new(1.0, 1.0, 2.0, 2.0));
    damage.clear();
    let skipped = SoftwareRenderer::new(1.0).render(&scene, Some(&damage));
    assert!(skipped.is_ok());
    if let Ok(pixmap) = skipped {
        assert!(pixmap.data().iter().all(|value| *value == 0));
    }
}

#[test]
fn animation_manager_honors_reduced_motion() {
    let mut manager = AnimationManager::new();
    manager.set_reduced_motion(true);
    let value = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let completed = std::rc::Rc::new(std::cell::Cell::new(false));
    let value_setter = value.clone();
    let completed_callback = completed.clone();
    let id = manager.animate(
        0.0,
        8.0,
        500.0,
        Easing::Linear,
        move |next| value_setter.set(next),
        Some(Box::new(move || completed_callback.set(true))),
        None,
    );
    assert_ne!(id, 0);
    assert_eq!(value.get(), 8.0);
    manager.tick(0.0);
    assert!(completed.get());
    assert!(!manager.has_active());

    manager.set_reduced_motion(false);
    let timer_value = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let timer_setter = timer_value.clone();
    let timer_id = manager.animate_timer(
        0.0,
        10.0,
        1000.0,
        Easing::Linear,
        move |next| timer_setter.set(next),
        None,
        None,
    );
    assert_ne!(timer_id, 0);
    manager.set_reduced_motion(true);
    assert_eq!(timer_value.get(), 0.0);
    manager.cancel(timer_id);

    let changed_value = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let setter_value = changed_value.clone();
    manager.set_reduced_motion(false);
    manager.animate(
        0.0,
        4.0,
        1000.0,
        Easing::Linear,
        move |next| setter_value.set(next),
        None,
        None,
    );
    manager.set_reduced_motion(true);
    assert_eq!(changed_value.get(), 4.0);
    manager.tick(0.0);
    assert!(!manager.has_active());
}

#[test]
fn spring_converges_and_shm_reuses_converted_buffers() {
    let mut spring = SpringAnimation::new(0.0, 180.0, 24.0);
    spring.set_target(1.0);
    for _ in 0..400 {
        spring.advance(1.0 / 60.0);
    }
    assert!(spring.is_idle());
    assert!((spring.value() - 1.0).abs() < 0.01);

    let mut pool = ShmBufferPool::new(1);
    let buffer = pool.acquire(1, 1);
    assert!(buffer.is_ok());
    if let Ok(mut buffer) = buffer {
        assert!(buffer.copy_rgba(&[200, 100, 50, 128]).is_ok());
        assert_eq!(buffer.bytes(), &[25, 50, 100, 128]);
        pool.release(buffer);
    }
    assert_eq!(pool.len(), 1);
    let reused = pool.acquire(1, 1);
    assert!(reused.is_ok());
}
