use kaze_render::{scene::RenderCommand, SoftwareRenderer};
use kaze_shell_wayland::{
    draw_bridge::ui_draw_list_to_scene, reset_lost_capability_state, resolve_configure_size,
    scaled_buffer_size, Anchor, LayerRole, SurfaceSpec, WaylandPresenter,
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{DrawCommand, DrawList, Rect};
use std::{env, sync::Mutex};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn spec() -> SurfaceSpec {
    SurfaceSpec {
        id: "bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: kaze_shell_wayland::KeyboardMode::None,
    }
}

#[test]
fn validates_stretch_anchor_and_clamps_geometry() {
    let value = spec();
    assert!(value.validate().is_ok());
    assert_eq!(value.clamped_geometry(40000, 36), (16384, 36));
    let mut invalid = value;
    invalid.anchor = Anchor::TOP;
    assert!(invalid.validate().is_err());
    invalid.anchor = Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT;
    assert!(invalid.validate().is_err());
    invalid.anchor = Anchor::TOP | Anchor::LEFT | Anchor::RIGHT;
    invalid.exclusive_zone = -2;
    assert!(invalid.validate().is_err());
}

#[test]
fn draw_bridge_rasterizes_draw_list_into_memfd_storage() {
    let mut list = DrawList::default();
    list.push(DrawCommand::FillRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 12.0,
            height: 8.0,
        },
        color: RgbaColor::rgba(1.0, 0.2, 0.1, 1.0),
        radius: 0.0,
    });
    let scene = ui_draw_list_to_scene(&list, 12, 8);
    assert_eq!(scene.commands.len(), 1);
    let pixels = SoftwareRenderer::new(1.0).render_argb8888(&scene, None);
    assert!(pixels.is_ok());
    assert!(pixels.is_ok_and(|value| value.iter().any(|pixel| *pixel != 0)));
    let buffer = kaze_shell_wayland::shm_pool::ShmSlot::new(12, 8);
    assert!(buffer.is_ok());
    let mut buffer = match buffer {
        Ok(value) => value,
        Err(_) => return,
    };
    assert!(buffer.render(&scene, 1.0).is_ok());
    assert!(buffer.bytes().iter().any(|pixel| *pixel != 0));
}

#[test]
fn draw_bridge_translates_icons_and_images() {
    let mut list = DrawList::default();
    let bounds = Rect {
        x: 2.0,
        y: 3.0,
        width: 16.0,
        height: 16.0,
    };
    list.push(DrawCommand::Icon {
        rect: bounds,
        name: "search".to_owned(),
        color: RgbaColor::rgba(1.0, 1.0, 1.0, 1.0),
    });
    list.push(DrawCommand::Image {
        rect: bounds,
        source: "kaze-shell.svg".to_owned(),
    });
    let scene = ui_draw_list_to_scene(&list, 24, 24);
    assert!(matches!(
        scene.commands.first(),
        Some(RenderCommand::Glyph { name, .. }) if name == "search"
    ));
    assert!(matches!(
        scene.commands.get(1),
        Some(RenderCommand::Image { .. })
    ));
}

#[test]
fn configure_zero_uses_requested_defaults_and_nonzero_dimensions() {
    assert_eq!(resolve_configure_size(0, 0, 800, 40), (800, 40));
    assert_eq!(resolve_configure_size(0, 20, 0, 40), (1, 20));
}

#[test]
fn output_scale_scales_buffer_pixels_without_changing_logical_size() {
    assert_eq!(scaled_buffer_size(800, 40, 2), Some((1600, 80)));
    assert_eq!(scaled_buffer_size(u32::MAX, 2, 2), None);
}

#[test]
fn shm_rejects_allocations_over_byte_limit() {
    assert!(kaze_shell_wayland::shm_pool::ShmSlot::new(4097, 4096).is_err());
}

#[test]
fn capability_loss_clears_matching_input_state() {
    let mut pointer_focus = Some("bar".to_owned());
    let mut keyboard_focus = Some("panel".to_owned());
    let mut repeat_rate = 25;
    let mut repeat_delay = 600;
    reset_lost_capability_state(
        &mut pointer_focus,
        &mut keyboard_focus,
        &mut repeat_rate,
        &mut repeat_delay,
        false,
        true,
    );
    assert_eq!(pointer_focus, None);
    assert_eq!(keyboard_focus.as_deref(), Some("panel"));
    assert_eq!((repeat_rate, repeat_delay), (25, 600));
    reset_lost_capability_state(
        &mut pointer_focus,
        &mut keyboard_focus,
        &mut repeat_rate,
        &mut repeat_delay,
        true,
        false,
    );
    assert_eq!(keyboard_focus, None);
    assert_eq!((repeat_rate, repeat_delay), (0, 0));
}

#[test]
fn connect_fails_cleanly_for_missing_display() {
    let _guard = ENV_LOCK.lock();
    if let Ok(_guard) = _guard {
        let prior = env::var_os("WAYLAND_DISPLAY");
        env::set_var("WAYLAND_DISPLAY", "/tmp/kaze-no-such-wayland-display");
        assert!(WaylandPresenter::connect().is_err());
        if let Some(value) = prior {
            env::set_var("WAYLAND_DISPLAY", value);
        } else {
            env::remove_var("WAYLAND_DISPLAY");
        }
    }
}
