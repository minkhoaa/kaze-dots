use image::ImageEncoder;
use kaze_render::{Color, SoftwareRenderer};
use kaze_shell_bar::bar::{Bar, BarPosition, BarState, Workspace};
use kaze_shell_bar::dock::{Dock, DockApp, DockState};
use kaze_shell_bar::tooltip::Tooltip;
use kaze_shell_bar::tray_menu::{TrayMenu, TrayMenuItem, TrayMenuView};
use kaze_shell_bar::wallpaper::{wallpaper_scene, WallpaperFillMode};
use kaze_theme::color::RgbaColor;
use kaze_ui::ThemeStyle;

fn style() -> ThemeStyle {
    ThemeStyle {
        surface: RgbaColor::rgb_hex(0x202020),
        surface_variant: RgbaColor::rgb_hex(0x303030),
        primary: RgbaColor::rgb_hex(0x6080ff),
        on_primary: RgbaColor::rgb_hex(0xffffff),
        text: RgbaColor::rgb_hex(0xffffff),
        muted: RgbaColor::rgb_hex(0xaaaaaa),
        outline: RgbaColor::rgb_hex(0x666666),
        danger: RgbaColor::rgb_hex(0xff0000),
        radius: 6.0,
        spacing: 6.0,
        elevation: 2.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}

#[test]
fn bar_clicks_and_scene_render() {
    let state = BarState {
        workspaces: vec![Workspace {
            id: 1,
            name: "1".into(),
            active: true,
        }],
        ..BarState::default()
    };
    let mut bar = Bar::new(1920, 44, BarPosition::Top, state, &style());
    assert!(bar.dispatch_click(15.0, 20.0).is_some());
    assert!(bar.dispatch_click(1900.0, 20.0).is_some());
    let scene = bar.scene(&style());
    assert_eq!((scene.width, scene.height), (1920, 44));
    if let Ok(pixmap) = SoftwareRenderer::new(1.0).render(&scene, None) {
        assert!(pixmap.data().iter().any(|pixel| *pixel != 0));
    } else {
        panic!("bar rasterization failed");
    }
}

#[test]
fn other_surfaces_are_valid() {
    let mut dock = Dock::new(
        400,
        56,
        DockState {
            apps: vec![DockApp {
                id: "app.test".into(),
                title: "App".into(),
                running: true,
                pinned: true,
            }],
            ..DockState::default()
        },
        &style(),
    );
    assert_eq!(
        (dock.scene(&style()).width, dock.scene(&style()).height),
        (400, 56)
    );
    assert_eq!(
        (
            wallpaper_scene(64, 48, None, WallpaperFillMode::Fill, Color::BLACK).width,
            wallpaper_scene(64, 48, None, WallpaperFillMode::Fill, Color::BLACK).height
        ),
        (64, 48)
    );
    let temp = std::env::temp_dir().join(format!("kaze-shell-bar-{}", std::process::id()));
    if std::fs::create_dir_all(&temp).is_ok() {
        let path = temp.join("pixel.png");
        let mut bytes = Vec::new();
        let encoded = image::codecs::png::PngEncoder::new(&mut bytes).write_image(
            &[255, 0, 0, 255],
            1,
            1,
            image::ExtendedColorType::Rgba8,
        );
        if encoded.is_ok() && std::fs::write(&path, bytes).is_ok() {
            let path = path.to_string_lossy().into_owned();
            let image_scene =
                wallpaper_scene(64, 48, Some(&path), WallpaperFillMode::Fill, Color::BLACK);
            assert_eq!((image_scene.width, image_scene.height), (64, 48));
            assert!(SoftwareRenderer::new(1.0)
                .render(&image_scene, None)
                .is_ok());
        } else {
            panic!("png fixture creation failed");
        }
        let _ = std::fs::remove_dir_all(temp);
    } else {
        panic!("temporary directory creation failed");
    }
    let view = TrayMenuView {
        items: vec![TrayMenuItem::Entry {
            id: 1,
            label: "Open".into(),
            enabled: true,
            checked: Some(true),
            children: vec![TrayMenuItem::Separator],
        }],
    };
    let mut menu = TrayMenu::new(&view, 180, &style());
    assert!(menu.scene(&style()).height > 0);
    let mut tooltip = Tooltip::new("Example", 0.0, 0.0, &style());
    assert!(tooltip.scene(&style()).width > 0);
}
