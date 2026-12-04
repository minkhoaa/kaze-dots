use kaze_calendar::calendar_types::CalendarEvent;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_shell_panels::calendar_panel::CalendarPanel;
use kaze_shell_panels::control_center::{ControlCenter, ControlCenterTab};
use kaze_shell_panels::launcher_panel::LauncherPanel;
use kaze_shell_panels::switcher::{Switcher, SwitcherStyle};
use kaze_theme::color::RgbaColor;
use kaze_ui::{geometry::Rect, style::ThemeStyle};

fn style() -> ThemeStyle {
    let color = RgbaColor::rgb_hex(0x202020);
    ThemeStyle {
        surface: color,
        surface_variant: color,
        primary: color,
        on_primary: color,
        text: color,
        muted: color,
        outline: color,
        danger: color,
        radius: 4.0,
        spacing: 4.0,
        elevation: 0.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}

#[test]
fn tabs_styles_category_filter_and_membership_work() {
    let mut center = ControlCenter::default();
    center.select_tab(ControlCenterTab::Calendar);
    assert_eq!(center.active_tab, ControlCenterTab::Calendar);
    let mut launcher = LauncherPanel::default();
    launcher.set_results(vec![
        LauncherResult {
            id: "a".into(),
            title: "Alpha".into(),
            category: "Apps".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "b".into(),
            title: "Beta".into(),
            category: "Tools".into(),
            ..LauncherResult::default()
        },
    ]);
    launcher.set_category(Some("Tools".into()));
    assert_eq!(launcher.results().len(), 1);
    let mut switcher = Switcher {
        windows: vec![("a".into(), "Alpha".into()), ("b".into(), "Beta".into())],
        selected: 0,
    };
    switcher.filter_membership(&["b".into()]);
    assert_eq!(switcher.windows.len(), 1);
    assert!(!switcher
        .render_with_style(
            &style(),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 300.0,
                height: 200.0
            },
            SwitcherStyle::Grid
        )
        .1
        .commands
        .is_empty());
}

#[test]
fn calendar_marks_events_past_only_after_end() {
    let event = CalendarEvent {
        start: 10,
        end: 20,
        ..CalendarEvent::default()
    };
    assert!(!CalendarPanel::event_passed(&event, 19));
    assert!(CalendarPanel::event_passed(&event, 20));
}
