mod lockscreen_polkit_dialogs;
mod session;
mod settings;

pub use self::lockscreen_polkit_dialogs::{
    render_dialog_parity, render_greeter_parity, render_lockscreen_parity, render_polkit_parity,
    DialogParity, FileEntry, FilePickerMode, GreeterParity, LockscreenParity, PolkitParity,
};
pub use self::session::{render_session_parity, Countdown, SessionEntry, SessionParity};
pub use self::settings::{
    render_settings_parity, render_settings_parity_sized, setting_path, setting_stepper_bounds,
    settings_window_size, SettingsParity, SETTINGS_TABS,
};

use kaze_render::core::styles::ColorF;
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{ControlCanvas, ControlTheme, Label};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

type Surface = (Scene, Vec<HitRegion>);
const ORACLE_FONT: &str = kaze_ui::DEFAULT_UI_FONT_FAMILY;

fn surface(
    (width, height): (u32, u32),
    palette: &Palette,
    ops: Vec<PaintOp>,
    draw: impl FnOnce(&mut ControlCanvas<'_>),
) -> Surface {
    let mut ops = ops;
    let mut hits = Vec::new();
    with_exact_text(|engine| {
        draw(&mut ControlCanvas::new(
            &mut ops,
            &mut hits,
            palette,
            ControlTheme::default(),
            engine,
        ));
    });
    let scene = PaintScene {
        width,
        height,
        scale: 1.0,
        ops,
    };
    (Scene::from_paint_scene(scene), hits)
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn render_rect(r: Rect) -> kaze_render::Rect {
    kaze_render::Rect::new(r.x, r.y, r.width, r.height)
}

fn centered(r: Rect, width: f32, height: f32) -> Rect {
    rect(
        r.x + ((r.width - width) * 0.5).round(),
        r.y + ((r.height - height) * 0.5).round(),
        width,
        height,
    )
}

fn label(text: &str, size: f32, color: ColorF, weight: u16, align: TextAlign) -> Label<'_> {
    Label {
        family: ORACLE_FONT,
        size,
        weight,
        color: Some(color),
        align,
        ..Label::new(text)
    }
}

fn frame(canvas: &mut ControlCanvas<'_>, bounds: Rect, radius: f32, role: ColorRole) {
    canvas.kds_surface_frame(bounds, radius, canvas.color(role), true);
}

#[cfg(test)]
mod tests;
