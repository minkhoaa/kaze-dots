use super::*;
use kaze_render::SoftwareRenderer;
use kaze_ui::Palette;

#[test]
fn clipboard_and_wallpaper_match_oracle_surface_dimensions_and_rasterize() {
    let palette = Palette::dark_default();
    let style = ExtraStyle::default();
    let renderer = SoftwareRenderer::new(1.0);

    let (clip_scene, _) = render_clipboard_parity(&palette, &style, &ClipboardState::default());
    assert_eq!(clip_scene.width, 720);
    assert_eq!(clip_scene.height, 560);
    assert!(renderer.render(&clip_scene, None).is_ok());

    let (wp_scene, _) = render_wallpaper_parity(&palette, &style, &WallpaperState::default());
    assert_eq!(wp_scene.width, 980);
    assert_eq!(wp_scene.height, 700);
    assert!(renderer.render(&wp_scene, None).is_ok());
}

#[test]
fn osd_toast_calendar_and_switcher_rasterize() {
    let palette = Palette::dark_default();
    let style = ExtraStyle::default();
    let renderer = SoftwareRenderer::new(1.0);

    let (osd_scene, _) = render_osd_parity(&palette, &style, &OsdState::default());
    assert!(renderer.render(&osd_scene, None).is_ok());

    let (toast_scene, _) = render_toast_parity(&palette, &style, &ToastState::default());
    assert!(renderer.render(&toast_scene, None).is_ok());

    let (cal_scene, _) = render_calendar_parity(&palette, &style, &CalendarState::default());
    assert!(renderer.render(&cal_scene, None).is_ok());

    let (sw_scene, _) = render_switcher_parity(&palette, &style, &SwitcherState::default());
    assert!(renderer.render(&sw_scene, None).is_ok());
}
