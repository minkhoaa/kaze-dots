#![deny(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use kaze_config::color_spec::{ColorRole as CfgColorRole, ColorSpec};
use kaze_config::config_types::{
    detached_panel_background_opacity_for_transparency_mode,
    panel_card_opacity_for_transparency_mode, ControlCenterSidebarMode,
    LauncherLayout as ConfigLauncherLayout, LauncherSearchPosition,
    ShadowDirection as ConfigShadowDirection,
};
use kaze_config::schema::ranges::CONTROL_CENTER_WIDTH;
use kaze_config::Config;
use kaze_render::core::styles::{ColorF, Mat3, ShadowDirection, ShadowStyle, SurfaceShadowBleed};
use kaze_render::{PaintOp, Scene};
use kaze_shell_bar::screen_position::screen_position_anchor;
use kaze_shell_panels::control_center::ControlCenterTab;
use kaze_shell_panels::parity_extras::{
    self, CalendarState, ClipboardState, ExtraStyle, KeybindsState, OsdConfig as ParityOsdConfig,
    OsdState, ParitySurface, SwitcherState, ThemeHubState, ToastState, VmHubState, WallpaperState,
};
use kaze_shell_panels::parity_panels::{
    launcher_layout_metrics, render_control_center_with_metrics,
    render_launcher as render_launcher_parity, ControlCenterMetrics, ControlCenterRenderConfig,
    ControlCenterRenderState, LauncherLayout, LauncherLayoutMetrics, LauncherRenderConfig,
    LauncherRenderState, PanelRenderStyle, SearchPosition, SidebarMode,
};
use kaze_shell_session::parity_session::{
    self, Countdown, DialogParity, LockscreenParity, PolkitParity, SessionParity, SettingsParity,
};
use kaze_shell_wayland::Anchor;
use kaze_ui::kit_controls::ControlPalette;
use kaze_ui::kit_layout::{ColorRole as UiColorRole, RuntimeStyle, Style};
use kaze_ui::{HitRegion, Palette, ThemeStyle};

pub struct RenderedPanel {
    pub width: u32,
    pub height: u32,
    pub anchor: Anchor,
    pub margins: (i32, i32, i32, i32),
    pub input_rect: Option<(i32, i32, i32, i32)>,
    pub scene: Scene,
    pub hits: Vec<HitRegion>,
}

impl RenderedPanel {
    fn new((scene, hits): ParitySurface, anchor: Anchor, margins: (i32, i32, i32, i32)) -> Self {
        Self {
            width: scene.width,
            height: scene.height,
            anchor,
            margins,
            input_rect: None,
            scene,
            hits,
        }
    }

    fn top(surface: ParitySurface, top_y: i32) -> Self {
        Self::new(surface, Anchor::TOP, (top_y, 0, 0, 0))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BarGeometry {
    pub bar_height: u32,
    pub bar_margin_edge: i32,
}

impl BarGeometry {
    pub(crate) fn body_top_y(self, config: &Config) -> i32 {
        self.bar_margin_edge + self.bar_height as i32 + config.shell.panel.floating_offset
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ControlCenterMetadata<'a> {
    pub wallpaper_path: Option<&'a Path>,
    pub hostname: &'a str,
    pub uptime: &'a str,
    pub version: &'a str,
    pub compositor_label: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionPanelState {
    pub hovered: Option<usize>,
    pub selected: Option<usize>,
    pub confirming: Option<Countdown>,
}

fn panel_style(config: &Config) -> PanelRenderStyle {
    let shell = &config.shell;
    let mut runtime = RuntimeStyle::default();
    runtime.set_corner_radius_scale(shell.corner_radius_scale);
    runtime.button_borders = shell.button_borders;
    runtime.input_borders = shell.input_borders;
    runtime.card_borders = shell.card_borders;
    runtime.popup_borders = shell.popup_borders && shell.panel.borders;
    runtime.popup_shadows = shell.popup_shadows && shell.panel.shadow;
    runtime.close_buttons = shell.show_close_buttons;
    let direction = match shell.shadow.direction {
        ConfigShadowDirection::Center => ShadowDirection::Center,
        ConfigShadowDirection::Down => ShadowDirection::Down,
        ConfigShadowDirection::Up => ShadowDirection::Up,
        ConfigShadowDirection::Left => ShadowDirection::Left,
        ConfigShadowDirection::Right => ShadowDirection::Right,
        ConfigShadowDirection::DownLeft => ShadowDirection::DownLeft,
        ConfigShadowDirection::DownRight => ShadowDirection::DownRight,
        ConfigShadowDirection::UpLeft => ShadowDirection::UpLeft,
        ConfigShadowDirection::UpRight => ShadowDirection::UpRight,
    };
    let mode = shell.panel.transparency_mode;
    let background_opacity = detached_panel_background_opacity_for_transparency_mode(mode);
    PanelRenderStyle {
        runtime,
        font_family: shell.font_family.clone(),
        content_scale: config.accessibility.ui_scale,
        font_scale: config.accessibility.font_scale,
        background_opacity,
        card_opacity: panel_card_opacity_for_transparency_mode(mode, background_opacity),
        shadow: ShadowStyle {
            direction,
            alpha: shell.shadow.alpha,
        },
        ..PanelRenderStyle::default()
    }
}

pub(crate) fn detached_panel_style(config: &Config) -> PanelRenderStyle {
    let mut style = panel_style(config);
    style.runtime.popup_shadows = config.shell.panel.shadow;
    style
}

fn reserve_transparent_bleed(
    (mut scene, mut hits): ParitySurface,
    bleed: SurfaceShadowBleed,
) -> ParitySurface {
    let x = bleed.left as f32;
    let y = bleed.top as f32;
    let offset = Mat3::translate(x, y);
    scene.width += (bleed.left + bleed.right) as u32;
    scene.height += (bleed.top + bleed.bottom) as u32;
    if let Some(paint) = &mut scene.paint_scene {
        paint.width = scene.width;
        paint.height = scene.height;
        for op in &mut paint.ops {
            match op {
                PaintOp::PushClip { rect, .. } | PaintOp::BlurRegion { rect, .. } => {
                    rect.x += x;
                    rect.y += y;
                }
                PaintOp::Rect { transform, .. }
                | PaintOp::Text { transform, .. }
                | PaintOp::Glyph { transform, .. }
                | PaintOp::Image { transform, .. }
                | PaintOp::Ring { transform, .. }
                | PaintOp::Spinner { transform, .. } => *transform = offset.mul(*transform),
                PaintOp::PopClip
                | PaintOp::PushOpacity(_)
                | PaintOp::PopOpacity
                | PaintOp::SetBlend(_) => {}
            }
        }
    }
    for hit in &mut hits {
        hit.rect.x += x;
        hit.rect.y += y;
    }
    (scene, hits)
}

fn detached_panel(
    surface: ParitySurface,
    config: &Config,
    shadow: ShadowStyle,
    body_top: impl FnOnce(u32) -> i32,
) -> RenderedPanel {
    let bleed = SurfaceShadowBleed::compute(shadow, true, Style::POPUP_SHADOW_SAFETY_PAD);
    let surface = if config.shell.panel.shadow {
        surface
    } else {
        reserve_transparent_bleed(surface, bleed)
    };
    let body_width = surface.0.width - (bleed.left + bleed.right) as u32;
    let body_height = surface.0.height - (bleed.top + bleed.bottom) as u32;
    let mut panel = RenderedPanel::top(surface, body_top(body_height) - bleed.top);
    panel.input_rect = Some((bleed.left, bleed.top, body_width as i32, body_height as i32));
    panel
}

pub(crate) fn extra_style(style: PanelRenderStyle) -> ExtraStyle {
    ExtraStyle {
        runtime: style.runtime,
        font_family: style.font_family,
        ui_scale: style.content_scale,
        font_scale: style.font_scale,
        buffer_scale: style.buffer_scale,
        panel_opacity: style.background_opacity,
        card_opacity: style.card_opacity,
        shadow: style.shadow,
    }
}

fn avatar_path(config: &Config) -> Option<PathBuf> {
    let path = config.shell.avatar_path.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(test)]
fn launcher_render_config(config: &Config, categories: &[String]) -> LauncherRenderConfig {
    launcher_render_config_sized(config, categories, None)
}

fn launcher_render_config_sized(
    config: &Config,
    categories: &[String],
    max_body_size: Option<(f32, f32)>,
) -> LauncherRenderConfig {
    let launcher = &config.shell.launcher;
    let (layout, mut width, mut height): (LauncherLayout, f32, f32) = match launcher.layout {
        ConfigLauncherLayout::Simple => {
            let simple_w =
                if launcher.width == kaze_config::config_types::LauncherConfig::DEFAULT_WIDTH {
                    560.0
                } else {
                    launcher.width.max(1) as f32
                };
            (LauncherLayout::Simple, simple_w, 500.0)
        }
        ConfigLauncherLayout::Full => (
            if launcher.app_grid {
                LauncherLayout::Grid
            } else {
                LauncherLayout::Rich
            },
            launcher.width.max(1) as f32,
            620.0,
        ),
    };
    let panel_style = detached_panel_style(config);
    if let Some((max_w, max_h)) = max_body_size {
        let scale = panel_style.content_scale.max(0.25);
        width = width.min((max_w / scale).max(280.0));
        height = height.min((max_h / scale).max(240.0));
    }
    LauncherRenderConfig {
        compact: launcher.compact,
        search_position: match launcher.search_position {
            LauncherSearchPosition::Top => SearchPosition::Top,
            LauncherSearchPosition::Bottom => SearchPosition::Bottom,
        },
        layout,
        width,
        height,
        shadow_enabled: config.shell.panel.shadow,
        border_width: config.shell.panel.border_width,
        show_session_button: launcher.show_session_button,
        show_settings_button: launcher.show_settings_button,
        show_sort_button: launcher.track_usage,
        show_icons: launcher.show_icons,
        show_navigation_labels: launcher.show_navigation_labels,
        categories: if launcher.categories {
            categories.to_vec()
        } else {
            Vec::new()
        },
        avatar_path: avatar_path(config),
        app_icon_colorization: None,
        style: panel_style,
    }
}

fn resolve_launcher_app_icon_colorization(
    config: &Config,
    palette: &Palette,
) -> Option<kaze_ui::kit_controls::AppIconColorization> {
    if !config.shell.launcher.colorize_icons {
        return None;
    }
    let spec = config
        .shell
        .app_icon_color
        .unwrap_or(ColorSpec::Role(CfgColorRole::Primary));
    let tint = palette_color_spec(&spec, palette);
    Some(kaze_ui::kit_controls::AppIconColorization {
        tint,
        monochrome: true,
    })
}

pub fn launcher_metrics_for(
    config: &Config,
    categories: &[String],
    section: usize,
    result_count: usize,
) -> LauncherLayoutMetrics {
    launcher_metrics_for_sized(config, categories, section, result_count, None)
}

pub fn launcher_metrics_for_sized(
    config: &Config,
    categories: &[String],
    section: usize,
    result_count: usize,
    max_body_size: Option<(f32, f32)>,
) -> LauncherLayoutMetrics {
    let render_config = launcher_render_config_sized(config, categories, max_body_size);
    launcher_layout_metrics(&render_config, section, result_count)
}

pub fn render_launcher_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &LauncherRenderState<'_>,
    categories: &[String],
) -> RenderedPanel {
    render_launcher_panel_parity_sized(config, style, bar, state, categories, None)
}

pub fn render_launcher_panel_parity_sized(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &LauncherRenderState<'_>,
    categories: &[String],
    max_body_size: Option<(f32, f32)>,
) -> RenderedPanel {
    let mut render_config = launcher_render_config_sized(config, categories, max_body_size);
    let palette = Palette::from_theme_style(style);
    render_config.app_icon_colorization = resolve_launcher_app_icon_colorization(config, &palette);
    let surface = render_launcher_parity(&render_config, state, &palette);
    detached_panel(surface, config, render_config.style.shadow, |_| {
        bar.body_top_y(config)
    })
}

pub fn render_control_center_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &ControlCenterRenderState<'_>,
    metadata: ControlCenterMetadata<'_>,
) -> RenderedPanel {
    render_control_center_panel_parity_sized(config, style, bar, state, metadata, None)
}

pub fn render_control_center_panel_parity_sized(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &ControlCenterRenderState<'_>,
    metadata: ControlCenterMetadata<'_>,
    max_body_size: Option<(f32, f32)>,
) -> RenderedPanel {
    render_control_center_panel_measured(config, style, bar, state, metadata, max_body_size).0
}

pub(crate) fn render_control_center_panel_measured(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &ControlCenterRenderState<'_>,
    metadata: ControlCenterMetadata<'_>,
    max_body_size: Option<(f32, f32)>,
) -> (RenderedPanel, ControlCenterMetrics) {
    let control_center = &config.control_center;
    let (sidebar, width_factor) = match control_center.sidebar_mode {
        ControlCenterSidebarMode::Compact => (SidebarMode::Compact, 0.85),
        ControlCenterSidebarMode::Full => (SidebarMode::Full, 1.0),
        ControlCenterSidebarMode::None => (SidebarMode::None, 0.75),
    };
    let panel_style = detached_panel_style(config);
    let mut width = (f64::from(control_center.width).clamp(
        CONTROL_CENTER_WIDTH.min.unwrap_or(f64::MIN),
        CONTROL_CENTER_WIDTH.max.unwrap_or(f64::MAX),
    ) as f32)
        * width_factor;
    let mut height = ControlCenterRenderConfig::default().height;
    if let Some((max_w, max_h)) = max_body_size {
        let scale = panel_style.content_scale.max(0.25);
        width = width.min((max_w / scale).max(320.0));
        height = height.min((max_h / scale).max(240.0));
    }
    let sidebar_section_mode = match control_center.sidebar_section_mode {
        ControlCenterSidebarMode::Compact => SidebarMode::Compact,
        ControlCenterSidebarMode::Full => SidebarMode::Full,
        ControlCenterSidebarMode::None => SidebarMode::None,
    };
    let render_config = ControlCenterRenderConfig {
        width,
        height,
        sidebar,
        sidebar_section_mode: Some(sidebar_section_mode),
        hidden_tabs: control_center
            .hidden_tabs
            .iter()
            .filter_map(|tab| ControlCenterTab::parse(tab.trim()))
            .collect(),
        sidebar_order: control_center
            .sidebar_order
            .iter()
            .filter_map(|tab| ControlCenterTab::parse(tab.trim()))
            .collect(),
        shadow_enabled: config.shell.panel.shadow,
        border_width: config.shell.panel.border_width,
        show_shortcut_labels: control_center.show_shortcut_labels,
        show_session_button: control_center.show_session_button,
        show_avatar_border: control_center.show_avatar_border,
        calendar_show_week_numbers: control_center.calendar_tab.show_week_numbers,
        calendar_show_events_card: control_center.calendar_tab.show_events_card,
        media_show_visualizer: control_center.media_tab.show_visualizer,
        wallpaper_path: metadata.wallpaper_path.map(Path::to_path_buf),
        avatar_path: avatar_path(config),
        username: std::env::var("USER").unwrap_or_default(),
        host: metadata.hostname.to_owned(),
        uptime: metadata.uptime.to_owned(),
        version: metadata.version.to_owned(),
        compositor_label: metadata.compositor_label.to_owned(),
        style: panel_style,
        ..ControlCenterRenderConfig::default()
    };
    let (scene, hits, metrics) = render_control_center_with_metrics(
        &render_config,
        state,
        &Palette::from_theme_style(style),
    );
    let panel = detached_panel((scene, hits), config, render_config.style.shadow, |_| {
        bar.body_top_y(config)
    });
    (panel, metrics)
}

pub fn render_clipboard_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &ClipboardState<'_>,
) -> (RenderedPanel, parity_extras::ClipboardMetrics) {
    let render_style = extra_style(detached_panel_style(config));
    let state = ClipboardState {
        row_backgrounds: config.shell.panel.list_item_background,
        ..state.clone()
    };
    let (surface, mut metrics) = parity_extras::render_clipboard_measured(
        &Palette::from_theme_style(style),
        &render_style,
        &state,
    );
    let panel = detached_panel(surface, config, render_style.shadow, |body_height| {
        (monitor_h.saturating_sub(body_height) / 2) as i32
    });
    if !config.shell.panel.shadow {
        if let Some((x, y, _, _)) = panel.input_rect {
            for pane in [&mut metrics.history, &mut metrics.preview] {
                pane.viewport.x += x as f32;
                pane.viewport.y += y as f32;
            }
        }
    }
    (panel, metrics)
}

pub fn render_theme_hub_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &ThemeHubState<'_>,
) -> RenderedPanel {
    let render_style = extra_style(detached_panel_style(config));
    let surface = parity_extras::render_theme_hub_parity(
        &Palette::from_theme_style(style),
        &render_style,
        state,
    );
    detached_panel(surface, config, render_style.shadow, |body_height| {
        (monitor_h.saturating_sub(body_height) / 2) as i32
    })
}

pub fn render_keybinds_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &KeybindsState<'_>,
) -> RenderedPanel {
    let render_style = extra_style(detached_panel_style(config));
    let surface = parity_extras::render_keybinds_parity(
        &Palette::from_theme_style(style),
        &render_style,
        state,
    );
    detached_panel(surface, config, render_style.shadow, |body_height| {
        (monitor_h.saturating_sub(body_height) / 2) as i32
    })
}

pub fn render_vm_hub_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &VmHubState<'_>,
) -> RenderedPanel {
    let render_style = extra_style(detached_panel_style(config));
    let surface = parity_extras::render_vm_hub_parity(
        &Palette::from_theme_style(style),
        &render_style,
        state,
    );
    detached_panel(surface, config, render_style.shadow, |body_height| {
        (monitor_h.saturating_sub(body_height) / 2) as i32
    })
}

pub fn render_wallpaper_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &WallpaperState<'_>,
) -> RenderedPanel {
    let state = WallpaperState {
        show_names: config.shell.panel.wallpaper_show_names,
        ..state.clone()
    };
    let render_style = extra_style(detached_panel_style(config));
    let surface = parity_extras::render_wallpaper_parity(
        &Palette::from_theme_style(style),
        &render_style,
        &state,
    );
    detached_panel(surface, config, render_style.shadow, |_| {
        bar.body_top_y(config)
    })
}

pub fn render_session_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &SessionPanelState,
) -> RenderedPanel {
    let render_style = detached_panel_style(config);
    let session = SessionParity {
        hovered: state.hovered,
        selected: state.selected,
        confirming: state.confirming,
        shadow: render_style
            .runtime
            .popup_shadows
            .then_some(render_style.shadow),
        ..SessionParity::from_config(config)
    };
    let surface =
        parity_session::render_session_parity(&session, &Palette::from_theme_style(style));
    detached_panel(surface, config, render_style.shadow, |_| {
        bar.body_top_y(config)
    })
}

const SETTINGS_TOP_MARGIN_OFFSET: u32 = 23;

pub fn render_settings_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &SettingsParity<'_>,
) -> RenderedPanel {
    render_settings_panel_parity_sized(config, style, 1920, monitor_h, None, state)
}

pub fn render_settings_panel_parity_sized(
    config: &Config,
    style: &ThemeStyle,
    monitor_w: u32,
    monitor_h: u32,
    window_size: Option<(u32, u32)>,
    state: &SettingsParity<'_>,
) -> RenderedPanel {
    let (w, h) =
        window_size.unwrap_or_else(|| parity_session::settings_window_size(monitor_w, monitor_h));
    let surface = parity_session::render_settings_parity_sized(
        config,
        state,
        &Palette::from_theme_style(style),
        w,
        h,
    );
    let top_y =
        ((monitor_h.saturating_sub(surface.0.height)) / 2 + SETTINGS_TOP_MARGIN_OFFSET) as i32;
    RenderedPanel::top(surface, top_y)
}

pub fn render_calendar_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &CalendarState<'_>,
) -> RenderedPanel {
    render_calendar_panel_measured(config, style, bar, state).0
}

pub(crate) fn render_calendar_panel_measured(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &CalendarState<'_>,
) -> (RenderedPanel, f32) {
    let render_style = detached_panel_style(config);
    let (surface, agenda_max) = parity_extras::render_calendar_measured(
        &Palette::from_theme_style(style),
        &extra_style(render_style.clone()),
        state,
    );
    let panel = detached_panel(surface, config, render_style.shadow, |_| {
        bar.body_top_y(config)
    });
    (panel, agenda_max)
}

pub fn render_switcher_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &SwitcherState<'_>,
) -> RenderedPanel {
    let surface = parity_extras::render_switcher_parity(
        &Palette::from_theme_style(style),
        &extra_style(panel_style(config)),
        state,
    );
    RenderedPanel::new(surface, Anchor::TOP | Anchor::LEFT, (0, 0, 0, 0))
}

pub fn render_polkit_panel_parity(style: &ThemeStyle, state: &PolkitParity<'_>) -> RenderedPanel {
    let surface = parity_session::render_polkit_parity(state, &Palette::from_theme_style(style));
    RenderedPanel::new(surface, Anchor::empty(), (0, 0, 0, 0))
}

pub fn render_dialog_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &DialogParity<'_>,
) -> RenderedPanel {
    let theme = parity_session::control_theme_from_config(config);
    let surface = parity_session::render_dialog_parity_with_theme(
        state,
        &Palette::from_theme_style(style),
        theme,
    );
    RenderedPanel::new(surface, Anchor::empty(), (0, 0, 0, 0))
}

#[allow(clippy::too_many_arguments)]
pub fn render_color_picker_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    color: kaze_render::core::styles::ColorF,
    hue: f32,
    saturation: f32,
    value: f32,
    hex_text: Option<&str>,
    hex_focused: bool,
) -> RenderedPanel {
    let theme = parity_session::control_theme_from_config(config);
    let surface = parity_session::render_color_picker_parity_with_theme(
        color,
        hue,
        saturation,
        value,
        hex_text,
        hex_focused,
        &Palette::from_theme_style(style),
        theme,
    );
    RenderedPanel::new(surface, Anchor::empty(), (0, 0, 0, 0))
}

pub fn render_lockscreen_scene_parity(style: &ThemeStyle, state: &LockscreenParity<'_>) -> Scene {
    parity_session::render_lockscreen_parity(state, &Palette::from_theme_style(style)).0
}

pub fn resolve_color_spec_f(spec: &ColorSpec, style: &ThemeStyle) -> ColorF {
    palette_color_spec(spec, &Palette::from_theme_style(style))
}

fn palette_color_spec(spec: &ColorSpec, palette: &Palette) -> ColorF {
    match *spec {
        ColorSpec::Fixed([r, g, b, a]) => ColorF::rgba(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            f32::from(a) / 255.0,
        ),
        ColorSpec::Role(role) => {
            let ui_role = match role {
                CfgColorRole::Primary => UiColorRole::Primary,
                CfgColorRole::OnPrimary => UiColorRole::OnPrimary,
                CfgColorRole::PrimaryContainer => UiColorRole::PrimaryContainer,
                CfgColorRole::OnPrimaryContainer => UiColorRole::OnPrimaryContainer,
                CfgColorRole::Secondary => UiColorRole::Secondary,
                CfgColorRole::OnSecondary => UiColorRole::OnSecondary,
                CfgColorRole::SecondaryContainer => UiColorRole::SecondaryContainer,
                CfgColorRole::OnSecondaryContainer => UiColorRole::OnSecondaryContainer,
                CfgColorRole::Tertiary => UiColorRole::Tertiary,
                CfgColorRole::OnTertiary => UiColorRole::OnTertiary,
                CfgColorRole::TertiaryContainer => UiColorRole::TertiaryContainer,
                CfgColorRole::OnTertiaryContainer => UiColorRole::OnTertiaryContainer,
                CfgColorRole::Error => UiColorRole::Error,
                CfgColorRole::OnError => UiColorRole::OnError,
                CfgColorRole::ErrorContainer => UiColorRole::ErrorContainer,
                CfgColorRole::OnErrorContainer => UiColorRole::OnErrorContainer,
                CfgColorRole::Surface => UiColorRole::Surface,
                CfgColorRole::OnSurface => UiColorRole::OnSurface,
                CfgColorRole::OnSurfaceVariant => UiColorRole::OnSurfaceVariant,
                CfgColorRole::SurfaceContainerLow => UiColorRole::SurfaceContainerLow,
                CfgColorRole::SurfaceContainer => UiColorRole::SurfaceContainer,
                CfgColorRole::SurfaceContainerHigh => UiColorRole::SurfaceContainerHigh,
                CfgColorRole::SurfaceContainerHighest => UiColorRole::SurfaceContainerHighest,
                CfgColorRole::OutlineVariant => UiColorRole::OutlineVariant,
                CfgColorRole::Shadow => UiColorRole::Shadow,
                CfgColorRole::Scrim => UiColorRole::Scrim,
                CfgColorRole::Hover => UiColorRole::Hover,
                CfgColorRole::OnHover => UiColorRole::OnHover,
            };
            ControlPalette(palette).color(ui_role)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_panel_anchor_and_margins(
    panel_size: (u32, u32),
    input_rect: Option<(i32, i32, i32, i32)>,
    default_anchor: Anchor,
    default_margins: (i32, i32, i32, i32),
    monitor_size: (u32, u32),
    bar_pos: &str,
    bar_strip: i32,
    frame_insets: (i32, i32, i32, i32),
    anchor_xy: (Option<f32>, Option<f32>),
    screen_position: &str,
    open_near_click: bool,
    is_dropdown: bool,
) -> (Anchor, (i32, i32, i32, i32)) {
    let (pw, ph) = (panel_size.0 as i32, panel_size.1 as i32);
    let (mw, mh) = (monitor_size.0 as i32, monitor_size.1 as i32);
    let (bleed_l, bleed_t, body_w, body_h) = input_rect.unwrap_or((0, 0, pw, ph));
    let bleed_r = (pw - bleed_l - body_w).max(0);
    let bleed_b = (ph - bleed_t - body_h).max(0);
    let body_cx = bleed_l + body_w / 2;
    let body_cy = bleed_t + body_h / 2;
    let pinned = !is_dropdown && !matches!(screen_position.trim(), "" | "auto");
    let (anchor_x, anchor_y) = if open_near_click && !pinned {
        anchor_xy
    } else {
        (None, None)
    };
    let (anchor_x, anchor_y) = if is_dropdown {
        let pos = screen_position_anchor(screen_position.trim(), 0);
        let flags = Anchor::from_bits_truncate(pos.anchor);
        let along = |start, end, extent: i32| {
            if flags.contains(start) {
                Some(0.)
            } else if flags.contains(end) {
                Some(extent as f32)
            } else {
                None
            }
        };
        match bar_pos {
            "left" | "right"
                if flags.contains(if bar_pos == "left" {
                    Anchor::LEFT
                } else {
                    Anchor::RIGHT
                }) =>
            {
                (
                    anchor_x,
                    anchor_y.or_else(|| along(Anchor::TOP, Anchor::BOTTOM, mh)),
                )
            }
            "top" | "bottom"
                if flags.contains(if bar_pos == "top" {
                    Anchor::TOP
                } else {
                    Anchor::BOTTOM
                }) =>
            {
                (
                    anchor_x.or_else(|| along(Anchor::LEFT, Anchor::RIGHT, mw)),
                    anchor_y,
                )
            }
            _ => (anchor_x, anchor_y),
        }
    } else {
        (anchor_x, anchor_y)
    };
    if pinned && screen_position.trim() == "center" {
        return (Anchor::empty(), (0, 0, 0, 0));
    }
    let (f_top, f_right, f_bottom, f_left) = (
        frame_insets.0.max(0),
        frame_insets.1.max(0),
        frame_insets.2.max(0),
        frame_insets.3.max(0),
    );
    let bar_edge = (bar_strip
        - match bar_pos {
            "left" => bleed_l,
            "right" => bleed_r,
            "bottom" => bleed_b,
            _ => bleed_t,
        })
    .max(0);
    let edge_top = f_top.max(bar_strip_for(bar_pos, "top", bar_edge));
    let edge_right = f_right.max(bar_strip_for(bar_pos, "right", bar_edge));
    let edge_bottom = f_bottom.max(bar_strip_for(bar_pos, "bottom", bar_edge));
    let edge_left = f_left.max(bar_strip_for(bar_pos, "left", bar_edge));

    if pinned || !is_dropdown && (!open_near_click || anchor_x.is_none() || anchor_y.is_none()) {
        let pos = screen_position.trim();
        if !pos.is_empty() && pos != "auto" && pos != "center" {
            let sp = screen_position_anchor(pos, 12);
            let mut anchor = Anchor::from_bits_truncate(sp.anchor);
            if anchor.is_empty() {
                anchor = default_anchor;
            }
            let top = if sp.margin_top > 0 {
                ((sp.margin_top + f_top).max(bar_strip_for(bar_pos, "top", bar_strip)) - bleed_t)
                    .max(edge_top)
            } else {
                0
            };
            let right = if sp.margin_right > 0 {
                ((sp.margin_right + f_right).max(bar_strip_for(bar_pos, "right", bar_strip))
                    - bleed_r)
                    .max(edge_right)
            } else {
                0
            };
            let bottom = if sp.margin_bottom > 0 {
                ((sp.margin_bottom + f_bottom).max(bar_strip_for(bar_pos, "bottom", bar_strip))
                    - bleed_b)
                    .max(edge_bottom)
            } else {
                0
            };
            let left = if sp.margin_left > 0 {
                ((sp.margin_left + f_left).max(bar_strip_for(bar_pos, "left", bar_strip)) - bleed_l)
                    .max(edge_left)
            } else {
                0
            };
            return (anchor, (top, right, bottom, left));
        }
        return (default_anchor, default_margins);
    }

    if !is_dropdown && open_near_click {
        if let (Some(ax), Some(ay)) = (anchor_x, anchor_y) {
            let min_left = (bar_strip_for(bar_pos, "left", bar_strip).max(f_left + 8) - bleed_l)
                .max(edge_left);
            let right_edge = bar_strip_for(bar_pos, "right", bar_strip).max(f_right + 8);
            let max_left = (mw - pw - right_edge + bleed_r)
                .min(mw - pw - edge_right)
                .max(min_left);
            let min_top =
                (bar_strip_for(bar_pos, "top", bar_strip).max(f_top + 8) - bleed_t).max(edge_top);
            let bottom_edge = bar_strip_for(bar_pos, "bottom", bar_strip).max(f_bottom + 8);
            let max_top = (mh - ph - bottom_edge + bleed_b)
                .min(mh - ph - edge_bottom)
                .max(min_top);
            let left = (ax.round() as i32 - body_cx).clamp(min_left, max_left);
            let top = (ay.round() as i32 - body_cy).clamp(min_top, max_top);
            if bar_pos == "left" && ax <= bar_strip as f32 + 12.0 {
                return (
                    Anchor::TOP | Anchor::LEFT,
                    (top, 0, 0, (bar_strip - bleed_l).max(edge_left)),
                );
            }
            if bar_pos == "right" && ax >= (mw - bar_strip - 12) as f32 {
                return (
                    Anchor::TOP | Anchor::RIGHT,
                    (top, (bar_strip - bleed_r).max(edge_right), 0, 0),
                );
            }
            if bar_pos == "bottom" && ay >= (mh - bar_strip - 12) as f32 {
                return (
                    Anchor::BOTTOM | Anchor::LEFT,
                    (0, 0, (bar_strip - bleed_b).max(edge_bottom), left),
                );
            }
            if bar_pos == "top" && ay <= bar_strip as f32 + 12.0 {
                return (
                    Anchor::TOP | Anchor::LEFT,
                    ((bar_strip - bleed_t).max(edge_top), 0, 0, left),
                );
            }
            return (Anchor::TOP | Anchor::LEFT, (top, 0, 0, left));
        }
    }

    match bar_pos {
        "bottom" => {
            let bottom_margin = (bar_strip - bleed_b).max(edge_bottom);
            if let Some(ax) = anchor_x {
                let min_left = (f_left + 8 - bleed_l).max(edge_left);
                let max_left = (mw - pw - (f_right + 8) + bleed_r)
                    .min(mw - pw - edge_right)
                    .max(min_left);
                let left = (ax.round() as i32 - body_cx).clamp(min_left, max_left);
                (Anchor::BOTTOM | Anchor::LEFT, (0, 0, bottom_margin, left))
            } else {
                (Anchor::BOTTOM, (0, 0, bottom_margin, 0))
            }
        }
        "left" => {
            let left_margin = (bar_strip - bleed_l).max(edge_left);
            let min_top = (f_top + 8 - bleed_t).max(edge_top);
            let max_top = (mh - ph - (f_bottom + 8) + bleed_b)
                .min(mh - ph - edge_bottom)
                .max(min_top);
            let top = anchor_y
                .map(|ay| (ay.round() as i32 - body_cy).clamp(min_top, max_top))
                .unwrap_or_else(|| ((mh - ph) / 2).clamp(min_top, max_top));
            (Anchor::TOP | Anchor::LEFT, (top, 0, 0, left_margin))
        }
        "right" => {
            let right_margin = (bar_strip - bleed_r).max(edge_right);
            let min_top = (f_top + 8 - bleed_t).max(edge_top);
            let max_top = (mh - ph - (f_bottom + 8) + bleed_b)
                .min(mh - ph - edge_bottom)
                .max(min_top);
            let top = anchor_y
                .map(|ay| (ay.round() as i32 - body_cy).clamp(min_top, max_top))
                .unwrap_or_else(|| ((mh - ph) / 2).clamp(min_top, max_top));
            (Anchor::TOP | Anchor::RIGHT, (top, right_margin, 0, 0))
        }
        _ => {
            let top_margin = (bar_strip - bleed_t).max(edge_top);
            if let Some(ax) = anchor_x {
                let min_left = (f_left + 8 - bleed_l).max(edge_left);
                let max_left = (mw - pw - (f_right + 8) + bleed_r)
                    .min(mw - pw - edge_right)
                    .max(min_left);
                let left = (ax.round() as i32 - body_cx).clamp(min_left, max_left);
                (Anchor::TOP | Anchor::LEFT, (top_margin, 0, 0, left))
            } else {
                (Anchor::TOP, (top_margin, 0, 0, 0))
            }
        }
    }
}

fn bar_strip_for(bar_pos: &str, edge: &str, strip: i32) -> i32 {
    if bar_pos == edge {
        strip
    } else {
        0
    }
}

pub fn render_osd_scene_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &OsdState<'_>,
) -> (u32, u32, Scene) {
    let osd_cfg = ParityOsdConfig {
        scale: config.osd.scale,
        border: config.osd.border,
        border_color: Some(resolve_color_spec_f(&config.osd.border_color, style)),
        border_width: Some(config.osd.border_width),
    };
    let (scene, _) = parity_extras::render_osd_parity_configured(
        &Palette::from_theme_style(style),
        &extra_style(panel_style(config)),
        state,
        &osd_cfg,
    );
    (scene.width, scene.height, scene)
}

pub fn render_toast_scene_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &ToastState<'_>,
) -> (u32, u32, Scene) {
    let (w, h, scene, _) = render_toast_scene_parity_with_hits(config, style, state);
    (w, h, scene)
}

pub fn render_toast_scene_parity_with_hits(
    config: &Config,
    style: &ThemeStyle,
    state: &ToastState<'_>,
) -> (u32, u32, Scene, Vec<HitRegion>) {
    let (scene, hits) = parity_extras::render_toast_parity(
        &Palette::from_theme_style(style),
        &extra_style(panel_style(config)),
        state,
    );
    (scene.width, scene.height, scene, hits)
}

#[cfg(test)]
mod tests;
