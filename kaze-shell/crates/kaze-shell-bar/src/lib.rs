#![deny(clippy::unwrap_used)]

pub mod auto_hide;
pub mod backdrop;
pub mod bar;
pub mod bar_layout;
pub mod bridge;
pub mod corners;
pub mod dock;
pub mod keyboard_layout_label;
pub mod parity_bar;
pub mod screen_position;
pub mod tooltip;
pub mod tray_menu;
pub mod wallpaper;
pub mod wallpaper_scanner;
pub mod widget;
pub mod widget_action;
pub mod widget_factory;
pub mod widget_gesture;
pub mod widgets_rich;
pub mod widgets_shell;
pub mod widgets_system;

#[cfg(test)]
mod tests {
    use super::bar::{Bar, BarAction, BarPosition, BarState, Workspace};
    use super::dock::{Dock, DockApp, DockState};
    use super::tooltip::Tooltip;
    use super::tray_menu::{TrayMenu, TrayMenuItem, TrayMenuView};
    use super::wallpaper::{wallpaper_scene, WallpaperFillMode};
    use kaze_render::{Color, SoftwareRenderer};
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
    fn bar_dispatches_and_rasterizes() {
        let state = BarState {
            workspaces: vec![
                Workspace {
                    selector: String::new(),
                    coordinate: None,
                    occupied: false,
                    urgent: false,
                    id: 1,
                    name: "1".into(),
                    active: true,
                },
                Workspace {
                    selector: String::new(),
                    coordinate: None,
                    occupied: false,
                    urgent: false,
                    id: 2,
                    name: "2".into(),
                    active: false,
                },
            ],
            ..BarState::default()
        };
        let mut bar = Bar::new(1920, 44, BarPosition::Top, state, &style());
        assert_eq!(
            bar.dispatch_click(60.0, 20.0),
            Some(BarAction::SwitchWorkspace(1))
        );
        assert_eq!(
            bar.dispatch_click(1900.0, 20.0),
            Some(BarAction::OpenSession)
        );
        let scene = bar.scene(&style());
        let pixmap = SoftwareRenderer::new(1.0).render(&scene, None);
        assert!(pixmap.is_ok());
        assert!(pixmap
            .map(|image| image.data().iter().any(|pixel| *pixel != 0))
            .unwrap_or(false));
    }

    #[test]
    fn surfaces_render() {
        let state = DockState {
            apps: vec![DockApp {
                id: "app.test".into(),
                title: "App".into(),
                running: true,
                pinned: true,
            }],
            ..DockState::default()
        };
        let mut dock = Dock::new(400, 56, state, &style());
        assert_eq!(dock.scene(&style()).width, 400);
        assert_eq!(
            wallpaper_scene(64, 48, None, WallpaperFillMode::Fill, Color::BLACK).height,
            48
        );
        let view = TrayMenuView {
            items: vec![
                TrayMenuItem::Entry {
                    id: 1,
                    label: "Open".into(),
                    enabled: true,
                    checked: None,
                    children: Vec::new(),
                },
                TrayMenuItem::Separator,
            ],
        };
        let mut menu = TrayMenu::new(&view, 180, &style());
        assert!(menu.scene(&style()).height > 1);
        let mut tooltip = Tooltip::new("Example", 0.0, 0.0, &style());
        assert!(tooltip.scene(&style()).width > 0);
    }
}
