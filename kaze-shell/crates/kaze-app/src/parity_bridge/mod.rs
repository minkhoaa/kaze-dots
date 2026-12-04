#![deny(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

use kaze_config::config_types::{
    detached_panel_background_opacity_for_transparency_mode,
    panel_card_opacity_for_transparency_mode, ControlCenterSidebarMode,
    LauncherLayout as ConfigLauncherLayout, LauncherSearchPosition,
    ShadowDirection as ConfigShadowDirection,
};
use kaze_config::schema::ranges::CONTROL_CENTER_WIDTH;
use kaze_config::Config;
use kaze_render::core::styles::{ShadowDirection, ShadowStyle};
use kaze_render::Scene;
use kaze_shell_panels::control_center::ControlCenterTab;
use kaze_shell_panels::parity_extras::{
    self, CalendarState, ClipboardState, ExtraStyle, OsdState, ParitySurface, SwitcherState,
    ToastState, WallpaperState,
};
use kaze_shell_panels::parity_panels::{
    render_control_center as render_control_center_parity,
    render_launcher as render_launcher_parity, ControlCenterRenderConfig, ControlCenterRenderState,
    LauncherLayout, LauncherRenderConfig, LauncherRenderState, PanelRenderStyle, SearchPosition,
    SidebarMode,
};
use kaze_shell_session::parity_session::{
    self, Countdown, DialogParity, LockscreenParity, PolkitParity, SessionParity, SettingsParity,
};
use kaze_shell_wayland::Anchor;
use kaze_ui::kit_layout::RuntimeStyle;
use kaze_ui::{HitRegion, LayoutPreset, Palette, ThemeStyle, DEFAULT_UI_FONT_FAMILY};

static ACTIVE_PRESET: AtomicU8 = AtomicU8::new(0);

pub fn set_active_preset(preset: LayoutPreset) {
    let code = match preset {
        LayoutPreset::Island => 0,
        LayoutPreset::Zentui => 1,
        LayoutPreset::Swiss => 2,
        LayoutPreset::Ghost => 3,
    };
    ACTIVE_PRESET.store(code, Ordering::Relaxed);
}

pub fn active_preset() -> LayoutPreset {
    match ACTIVE_PRESET.load(Ordering::Relaxed) {
        1 => LayoutPreset::Zentui,
        2 => LayoutPreset::Swiss,
        3 => LayoutPreset::Ghost,
        _ => LayoutPreset::Island,
    }
}

pub struct RenderedPanel {
    pub width: u32,
    pub height: u32,
    pub anchor: Anchor,
    pub margins: (i32, i32, i32, i32),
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
    fn body_top_y(self, config: &Config) -> i32 {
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
    let preset = active_preset();
    let mut runtime = RuntimeStyle::default();
    runtime.preset = preset;
    runtime.set_corner_radius_scale(shell.corner_radius_scale);
    runtime.button_borders = shell.button_borders;
    runtime.input_borders = shell.input_borders;
    runtime.card_borders = shell.card_borders;
    runtime.popup_borders = shell.popup_borders && shell.panel.borders;
    runtime.popup_shadows = false;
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
    let font_family = if shell.font_family.trim().is_empty() {
        DEFAULT_UI_FONT_FAMILY.to_owned()
    } else {
        shell.font_family.clone()
    };
    PanelRenderStyle {
        runtime,
        font_family,
        content_scale: config.accessibility.ui_scale,
        background_opacity,
        card_opacity: panel_card_opacity_for_transparency_mode(mode, background_opacity),
        shadow: ShadowStyle {
            direction,
            alpha: 0.0,
        },
        ..PanelRenderStyle::default()
    }
}

fn detached_panel_style(config: &Config) -> PanelRenderStyle {
    panel_style(config)
}

fn detached_panel(
    surface: ParitySurface,
    _config: &Config,
    _shadow: ShadowStyle,
    body_top: impl FnOnce(u32) -> i32,
) -> RenderedPanel {
    let body_height = surface.0.height;
    RenderedPanel::top(surface, body_top(body_height))
}

fn extra_style(style: PanelRenderStyle) -> ExtraStyle {
    ExtraStyle {
        runtime: style.runtime,
        font_family: style.font_family,
        ui_scale: style.content_scale,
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

fn launcher_render_config(config: &Config, categories: &[String]) -> LauncherRenderConfig {
    let launcher = &config.shell.launcher;
    let (layout, width, height) = match launcher.layout {
        ConfigLauncherLayout::Simple => (LauncherLayout::Simple, 560.0, 500.0),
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
        categories: if launcher.categories {
            categories.to_vec()
        } else {
            Vec::new()
        },
        avatar_path: avatar_path(config),
        style: detached_panel_style(config),
    }
}

pub fn render_launcher_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    bar: BarGeometry,
    state: &LauncherRenderState<'_>,
    categories: &[String],
) -> RenderedPanel {
    let render_config = launcher_render_config(config, categories);
    let surface = render_launcher_parity(&render_config, state, &Palette::from_theme_style(style));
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
    let control_center = &config.control_center;
    let (sidebar, default_w) = match control_center.sidebar_mode {
        ControlCenterSidebarMode::Compact => (SidebarMode::Compact, 504.0f32),
        ControlCenterSidebarMode::Full => (SidebarMode::Full, 600.0f32),
        ControlCenterSidebarMode::None => (SidebarMode::None, 456.0f32),
    };
    let width = if control_center.width == 480 || control_center.width == 600 {
        default_w
    } else {
        f64::from(control_center.width).clamp(
            CONTROL_CENTER_WIDTH.min.unwrap_or(f64::MIN),
            CONTROL_CENTER_WIDTH.max.unwrap_or(f64::MAX),
        ) as f32
    };
    let render_config = ControlCenterRenderConfig {
        width,
        height: 560.0,
        sidebar,
        hidden_tabs: control_center
            .hidden_tabs
            .iter()
            .filter_map(|tab| ControlCenterTab::parse(tab.trim()))
            .collect(),
        shadow_enabled: false,
        border_width: 1.0,
        wallpaper_path: metadata.wallpaper_path.map(Path::to_path_buf),
        avatar_path: avatar_path(config),
        username: std::env::var("USER").unwrap_or_default(),
        host: metadata.hostname.to_owned(),
        uptime: metadata.uptime.to_owned(),
        version: metadata.version.to_owned(),
        compositor_label: metadata.compositor_label.to_owned(),
        style: detached_panel_style(config),
        ..ControlCenterRenderConfig::default()
    };
    let surface =
        render_control_center_parity(&render_config, state, &Palette::from_theme_style(style));
    detached_panel(surface, config, render_config.style.shadow, |_| {
        bar.body_top_y(config)
    })
}

pub fn render_clipboard_panel_parity(
    config: &Config,
    style: &ThemeStyle,
    monitor_h: u32,
    state: &ClipboardState<'_>,
) -> RenderedPanel {
    let render_style = extra_style(detached_panel_style(config));
    let state = ClipboardState {
        row_backgrounds: config.shell.panel.list_item_background,
        ..state.clone()
    };
    let surface = parity_extras::render_clipboard_parity(
        &Palette::from_theme_style(style),
        &render_style,
        &state,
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
    let render_style = panel_style(config);
    let surface = parity_extras::render_calendar_parity(
        &Palette::from_theme_style(style),
        &extra_style(render_style.clone()),
        state,
    );
    detached_panel(surface, config, render_style.shadow, |_| {
        bar.body_top_y(config)
    })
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

pub fn render_dialog_panel_parity(style: &ThemeStyle, state: &DialogParity<'_>) -> RenderedPanel {
    let surface = parity_session::render_dialog_parity(state, &Palette::from_theme_style(style));
    RenderedPanel::new(surface, Anchor::empty(), (0, 0, 0, 0))
}

pub fn render_lockscreen_scene_parity(style: &ThemeStyle, state: &LockscreenParity<'_>) -> Scene {
    parity_session::render_lockscreen_parity(state, &Palette::from_theme_style(style)).0
}

pub fn render_osd_scene_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &OsdState<'_>,
) -> (u32, u32, Scene) {
    let (scene, _) = parity_extras::render_osd_parity(
        &Palette::from_theme_style(style),
        &extra_style(panel_style(config)),
        state,
    );
    (scene.width, scene.height, scene)
}

pub fn render_toast_scene_parity(
    config: &Config,
    style: &ThemeStyle,
    state: &ToastState<'_>,
) -> (u32, u32, Scene) {
    let (scene, _) = parity_extras::render_toast_parity(
        &Palette::from_theme_style(style),
        &extra_style(panel_style(config)),
        state,
    );
    (scene.width, scene.height, scene)
}

#[cfg(test)]
mod tests;
