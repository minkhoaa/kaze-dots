mod lockscreen_polkit_dialogs;
mod session;
mod settings;

pub use self::lockscreen_polkit_dialogs::{
    color_picker_opacity_for_x, format_color_for_mode, format_hex_color, hsl_to_rgb, hsv_to_rgba,
    lockscreen_can_cycle_layout, parse_hex_color, render_color_picker_parity,
    render_color_picker_state, render_dialog_parity, render_greeter_parity,
    render_lockscreen_parity, render_polkit_parity, render_setup_wizard_parity, rgb_to_hsl,
    rgba_to_hsv, ColorPickerDrag, ColorPickerField, ColorPickerFormat, ColorPickerOutcome,
    ColorPickerState, DialogParity, FileEntry, FilePickerMode, GreeterParity, LockscreenParity,
    PolkitParity, SetupWizardParity,
};
pub use self::session::{render_session_parity, Countdown, SessionEntry, SessionParity};
pub use self::settings::{
    render_settings_parity, render_settings_parity_sized, render_settings_parity_with_extras,
    setting_action_id, setting_action_title, setting_choice_keys, setting_is_text, setting_path,
    setting_resolved_path, setting_slider_bounds, setting_slider_value_for_x,
    setting_stepper_bounds, settings_content_extent, settings_sidebar_extent, settings_tab_paths,
    settings_tab_rail_y, settings_window_size, widget_inspector_fields, SettingsParity,
    SettingsParityExtras, SettingsScrollbarDrag, SettingsSubview, APPEARANCE_GROUP_COUNT,
    SETTINGS_BAR_TAB, SETTINGS_HOOKS_TAB, SETTINGS_PLUGINS_TAB, SETTINGS_RAIL_WIDTH, SETTINGS_TABS,
};

use kaze_render::core::styles::{ColorF, Radii, RectCutout, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{ControlCanvas, ControlTheme, Label};
use kaze_ui::kit_layout::{RuntimeStyle, UiPaintBuilder};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

type Surface = (Scene, Vec<HitRegion>);
const ORACLE_FONT: &str = "";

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
    let boosted_weight = match weight {
        0..=550 => 600,
        551..=650 => 700,
        _ => 800,
    };
    Label {
        family: ORACLE_FONT,
        size,
        weight: boosted_weight,
        color: Some(color),
        align,
        ..Label::new(text)
    }
}

fn frame(canvas: &mut ControlCanvas<'_>, bounds: Rect, radius: f32, role: ColorRole) {
    canvas.frame(
        bounds,
        Radii::uniform(radius),
        canvas.color(role),
        Some((canvas.color(ColorRole::OutlineVariant), 1.0)),
    );
}

fn shadow(
    palette: &Palette,
    bounds: Rect,
    radius: f32,
    style: ShadowStyle,
    opacity: f32,
) -> Vec<PaintOp> {
    let runtime = RuntimeStyle::default();
    let mut builder = UiPaintBuilder::new(palette, &runtime);
    builder.surface_shadow(
        RectCutout {
            rect: render_rect(bounds),
            radii: Radii::uniform(radius),
            ..RectCutout::default()
        },
        style,
        opacity,
        None,
    );
    builder.finish().0
}

#[cfg(test)]
mod tests;
