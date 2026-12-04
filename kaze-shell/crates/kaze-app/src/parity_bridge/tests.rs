use kaze_render::core::styles::FillStyle;
use kaze_render::PaintOp;
use kaze_ui::kit_controls::ControlPalette;
use kaze_ui::Rect;

use super::*;

const BAR: BarGeometry = BarGeometry {
    bar_height: 38,
    bar_margin_edge: 8,
};

fn oracle_config() -> Config {
    let mut config = Config::default();
    config.shell.launcher.layout = ConfigLauncherLayout::Simple;
    config.shell.launcher.compact = true;
    config.shell.launcher.search_position = LauncherSearchPosition::Top;
    config.shell.launcher.show_session_button = false;
    config.shell.launcher.show_settings_button = false;
    config.shell.panel.shadow = false;
    config.shell.popup_shadows = false;
    config.control_center.sidebar_mode = ControlCenterSidebarMode::Compact;
    config.control_center.width = 580;
    config.shell.session.grid = true;
    config.shell.session.grid_columns = 5;
    config
}

fn assert_oracle_position(panel: RenderedPanel, xywh: (i32, i32, u32, u32)) {
    assert_eq!(panel.anchor, Anchor::TOP);
    assert_eq!(
        (panel.width, panel.height),
        (panel.scene.width, panel.scene.height)
    );
    assert_eq!(panel.margins, (xywh.1, 0, 0, 0));
    assert_eq!(
        (
            ((1920 - panel.width) / 2) as i32,
            panel.margins.0,
            panel.width,
            panel.height,
        ),
        xywh,
    );
    assert!(!panel.hits.is_empty());
    let paint = panel.scene.paint_scene.as_ref().expect("panel paint scene");
    assert_eq!((paint.width, paint.height), (panel.width, panel.height));
    assert!(!has_shadow(&panel));
}

fn has_shadow(panel: &RenderedPanel) -> bool {
    panel.scene.paint_scene.as_ref().is_some_and(|scene| {
        scene.ops.iter().any(|op| {
            matches!(op, PaintOp::Rect { style, .. } if style.cutout.is_some() && style.softness > 0.0)
        })
    })
}

#[test]
fn oracle_surface_geometry() {
    let config = oracle_config();
    let style = ThemeStyle::dark_default();
    assert_oracle_position(
        render_launcher_panel_parity(&config, &style, BAR, &LauncherRenderState::default(), &[]),
        (680, 54, 560, 500),
    );
    assert_oracle_position(
        render_control_center_panel_parity(
            &config,
            &style,
            BAR,
            &ControlCenterRenderState::default(),
            ControlCenterMetadata::default(),
        ),
        (660, 54, 600, 560),
    );
    assert_oracle_position(
        render_clipboard_panel_parity(&config, &style, 1080, &ClipboardState::default()),
        (600, 260, 720, 560),
    );
    assert_oracle_position(
        render_wallpaper_panel_parity(&config, &style, BAR, &WallpaperState::default()),
        (470, 54, 980, 700),
    );
    assert_oracle_position(
        render_session_panel_parity(&config, &style, BAR, &SessionPanelState::default()),
        (542, 54, 836, 140),
    );
    assert_oracle_position(
        render_settings_panel_parity(&config, &style, 1080, &SettingsParity::default()),
        (420, 104, 1080, 918),
    );
}

#[test]
fn detached_shadow_visibility_does_not_change_layout() {
    let mut config = oracle_config();
    let style = ThemeStyle::dark_default();
    let state = LauncherRenderState::default();
    let without_shadow = render_launcher_panel_parity(&config, &style, BAR, &state, &[]);
    assert!(!has_shadow(&without_shadow));
    config.shell.panel.shadow = true;
    let with_shadow = render_launcher_panel_parity(&config, &style, BAR, &state, &[]);
    assert!(!has_shadow(&with_shadow));
    assert_eq!(
        (
            without_shadow.width,
            without_shadow.height,
            without_shadow.margins
        ),
        (with_shadow.width, with_shadow.height, with_shadow.margins),
    );
    assert_eq!(without_shadow.hits, with_shadow.hits);
}

#[test]
fn launcher_config_controls_geometry_and_categories() {
    let mut config = oracle_config();
    let categories = [String::from("Utility")];
    config.shell.launcher.layout = ConfigLauncherLayout::Full;
    config.shell.launcher.app_grid = true;
    config.shell.launcher.width = 680;
    config.shell.launcher.search_position = LauncherSearchPosition::Bottom;
    config.shell.launcher.show_session_button = true;
    let launcher = launcher_render_config(&config, &categories);
    assert_eq!(launcher.layout, LauncherLayout::Grid);
    assert_eq!(launcher.search_position, SearchPosition::Bottom);
    assert_eq!(launcher.width, 680.0);
    assert!(launcher.show_session_button);
    assert_eq!(launcher.categories, categories);
    config.shell.launcher.categories = false;
    assert!(launcher_render_config(&config, &categories)
        .categories
        .is_empty());
}

#[test]
fn control_center_preserves_live_tab_and_hidden_tabs() {
    let mut config = oracle_config();
    config.control_center.hidden_tabs.push(" Bluetooth ".into());
    let mut state = ControlCenterRenderState {
        output_device: Some("Speakers"),
        ..ControlCenterRenderState::default()
    };
    state.model.active_tab = ControlCenterTab::Audio;
    state.model.volume = 0.34;
    let panel = render_control_center_panel_parity(
        &config,
        &ThemeStyle::light_default(),
        BAR,
        &state,
        ControlCenterMetadata::default(),
    );
    assert!(panel.hits.iter().any(|hit| hit.id == "tab:audio"));
    assert!(!panel.hits.iter().any(|hit| hit.id == "tab:bluetooth"));
    let volume = panel
        .hits
        .iter()
        .find(|hit| hit.id == "slider:volume")
        .expect("Audio output volume slider hit");
    assert_eq!(
        volume.rect,
        Rect {
            x: 100.0,
            y: 114.0,
            width: 142.0,
            height: 36.0,
        },
    );
}

#[test]
fn live_theme_surface_color_reaches_scene() {
    let config = oracle_config();
    for style in [ThemeStyle::dark_default(), ThemeStyle::light_default()] {
        let panel = render_launcher_panel_parity(
            &config,
            &style,
            BAR,
            &LauncherRenderState::default(),
            &[],
        );
        let surface = ControlPalette::convert(style.surface);
        assert!(panel.scene.paint_scene.as_ref().is_some_and(|scene| scene
            .ops
            .iter()
            .any(|op| matches!(op, PaintOp::Rect { style, .. } if style.fill == FillStyle::Solid(surface)))));
    }
}

#[test]
fn remaining_adapters_preserve_scene_extents() {
    let config = oracle_config();
    let style = ThemeStyle::dark_default();
    let calendar = render_calendar_panel_parity(&config, &style, BAR, &CalendarState::default());
    assert_eq!(calendar.margins, (54, 0, 0, 0));
    assert!(!calendar.hits.is_empty());
    let switcher = render_switcher_panel_parity(&config, &style, &SwitcherState::default());
    assert_eq!((switcher.width, switcher.height), (1920, 1080));
    let polkit = render_polkit_panel_parity(&style, &PolkitParity::default());
    assert_eq!(polkit.anchor, Anchor::empty());
    assert!(!polkit.hits.is_empty());
    let lock = render_lockscreen_scene_parity(&style, &LockscreenParity::default());
    assert_eq!((lock.width, lock.height), (1920, 1080));
    for (width, height, scene) in [
        render_osd_scene_parity(&config, &style, &OsdState::default()),
        render_toast_scene_parity(&config, &style, &ToastState::default()),
    ] {
        assert_eq!((width, height), (scene.width, scene.height));
        assert!(width > 0 && height > 0);
        assert!(scene.paint_scene.is_some());
    }
}
