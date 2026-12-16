mod lockscreen_polkit_dialogs;
mod session;
mod settings;

pub use self::lockscreen_polkit_dialogs::{
    click_file_picker_search, color_picker_opacity_for_x, format_color_for_mode, format_hex_color,
    hsl_to_rgb, hsv_to_rgba, lockscreen_can_cycle_layout, parse_hex_color,
    render_color_picker_parity, render_color_picker_parity_with_theme, render_color_picker_state,
    render_color_picker_state_with_theme, render_dialog_parity, render_dialog_parity_with_theme,
    render_greeter_parity, render_greeter_parity_with_theme, render_lockscreen_parity,
    render_lockscreen_parity_with_theme, render_polkit_parity, render_polkit_parity_with_theme,
    render_setup_wizard_measured, render_setup_wizard_parity,
    render_setup_wizard_parity_with_theme, rgb_to_hsl, rgba_to_hsv, ColorPickerDrag,
    ColorPickerField, ColorPickerFormat, ColorPickerOutcome, ColorPickerState, DialogParity,
    FileEntry, FilePickerMode, FilePickerQuery, GreeterParity, LockscreenParity, PolkitParity,
    SetupWizardBodyScroll, SetupWizardParity,
};
pub use self::session::{render_session_parity, Countdown, SessionEntry, SessionParity};
pub use self::settings::{
    render_settings_parity, render_settings_parity_sized, render_settings_parity_with_extras,
    render_settings_parity_with_vm, setting_action_id, setting_action_title, setting_choice_keys,
    setting_controls, setting_is_string_list, setting_is_text, setting_path, setting_resolved_path,
    setting_resolved_path_for_bar, setting_slider_bounds, setting_slider_value_for_x,
    setting_stepper_bounds, setting_stepper_step, settings_body_rect, settings_content_extent,
    settings_content_viewport, settings_focus_targets, settings_sidebar_extent,
    settings_sidebar_viewport, settings_tab_paths, settings_tab_paths_for_bar, settings_tab_rail_y,
    settings_window_size, widget_inspector_fields, widget_setting_int_bounds, MirrorGroupView,
    MirrorLeaderView, MirrorOptimizerView, MirrorRankedRowView, OptimizerView,
    PendingSettingsReset, SettingsParity, SettingsParityExtras, SettingsScrollbarDrag,
    SettingsSubview, TuneOptimizerView, APPEARANCE_GROUP_COUNT, SETTINGS_BAR_TAB,
    SETTINGS_HOOKS_TAB, SETTINGS_OPTIMIZER_TAB, SETTINGS_PLUGINS_TAB, SETTINGS_RAIL_WIDTH,
    SETTINGS_TABS, SETTINGS_VM_TAB, WALLPAPER_SCHEMES,
};

use kaze_config::Config;
use kaze_render::core::styles::{ColorF, Radii, RectCutout, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{ControlCanvas, ControlTheme, Label};
use kaze_ui::kit_layout::{RuntimeStyle, UiPaintBuilder};
use kaze_ui::{ColorRole, HitRegion, Palette, Rect};

type Surface = (Scene, Vec<HitRegion>);
const ORACLE_FONT: &str = "";

pub fn control_theme_from_config(config: &Config) -> ControlTheme {
    let scale = if config.shell.corner_radius_scale.is_finite() {
        config.shell.corner_radius_scale.clamp(0.0, 2.0)
    } else {
        1.0
    };
    let font_scale =
        if config.accessibility.font_scale.is_finite() && config.accessibility.font_scale > 0.0 {
            config.accessibility.font_scale.clamp(0.5, 2.5)
        } else {
            1.0
        };
    ControlTheme {
        button_borders: config.shell.button_borders,
        card_borders: config.shell.card_borders,
        input_borders: config.shell.input_borders,
        popup_borders: config.shell.popup_borders && config.shell.panel.borders,
        corner_radius_scale: scale,
        content_scale: 1.0,
        font_scale,
    }
}

fn safe_radius_scale(theme: ControlTheme) -> f32 {
    if theme.corner_radius_scale.is_finite() {
        theme.corner_radius_scale.clamp(0.0, 2.0)
    } else {
        1.0
    }
}

pub fn is_m3_expressive(theme: ControlTheme) -> bool {
    safe_radius_scale(theme) > 1.0
        && !theme.card_borders
        && !theme.button_borders
        && !theme.popup_borders
}

fn scaled_radius(theme: ControlTheme, base: f32) -> f32 {
    (base * safe_radius_scale(theme)).max(0.0)
}

fn pill_radius(theme: ControlTheme, height: f32, fallback_base: f32) -> f32 {
    if is_m3_expressive(theme) {
        (height * 0.5).max(0.0)
    } else {
        scaled_radius(theme, fallback_base)
    }
}

fn runtime_style_from_theme(theme: ControlTheme) -> RuntimeStyle {
    let mut runtime = RuntimeStyle::default();
    runtime.button_borders = theme.button_borders;
    runtime.card_borders = theme.card_borders;
    runtime.input_borders = theme.input_borders;
    runtime.popup_borders = theme.popup_borders;
    runtime.set_corner_radius_scale(safe_radius_scale(theme));
    runtime
}

fn surface_with_theme(
    (width, height): (u32, u32),
    palette: &Palette,
    theme: ControlTheme,
    ops: Vec<PaintOp>,
    draw: impl FnOnce(&mut ControlCanvas<'_>),
) -> Surface {
    let mut ops = ops;
    let mut hits = Vec::new();
    let normalized = ControlTheme {
        corner_radius_scale: safe_radius_scale(theme),
        ..theme
    };
    with_exact_text(|engine| {
        draw(&mut ControlCanvas::new(
            &mut ops, &mut hits, palette, normalized, engine,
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

fn popup_frame(canvas: &mut ControlCanvas<'_>, bounds: Rect, radius: f32, role: ColorRole) {
    canvas.frame(
        bounds,
        Radii::uniform(radius.max(0.0)),
        canvas.color(role),
        canvas
            .theme
            .popup_borders
            .then(|| (canvas.color(ColorRole::OutlineVariant), 1.0)),
    );
}

fn card_frame(canvas: &mut ControlCanvas<'_>, bounds: Rect, radius: f32, role: ColorRole) {
    canvas.frame(
        bounds,
        Radii::uniform(radius.max(0.0)),
        canvas.color(role),
        canvas
            .theme
            .card_borders
            .then(|| (canvas.color(ColorRole::OutlineVariant), 1.0)),
    );
}

fn m3_input_frame(canvas: &mut ControlCanvas<'_>, bounds: Rect, focused: bool, invalid: bool) {
    let fill = canvas.color(if focused {
        ColorRole::SurfaceContainerHighest
    } else {
        ColorRole::SurfaceContainerHigh
    });
    let border = if invalid {
        Some((canvas.color(ColorRole::Error), 1.5))
    } else if focused && canvas.theme.input_borders {
        Some((canvas.color(ColorRole::Primary).multiply_alpha(0.75), 1.5))
    } else {
        None
    };
    canvas.frame(
        bounds,
        Radii::uniform((bounds.height * 0.5).max(0.0)),
        fill,
        border,
    );
}

fn m3_disabled_colors(canvas: &ControlCanvas<'_>) -> (ColorF, ColorF) {
    let on_surface = canvas.color(ColorRole::OnSurface);
    (
        on_surface.multiply_alpha(0.12),
        on_surface.multiply_alpha(0.54),
    )
}

fn m3_shadow_opacity(palette: &Palette) -> f32 {
    let lum = 0.2126 * palette.surface.r + 0.7152 * palette.surface.g + 0.0722 * palette.surface.b;
    if lum > 0.5 {
        0.22
    } else {
        0.72
    }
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
            radii: Radii::uniform(radius.max(0.0)).clamped_for(bounds.width, bounds.height),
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
