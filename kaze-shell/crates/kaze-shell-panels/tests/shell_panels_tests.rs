use kaze_calendar::calendar_types::CalendarEvent;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_notification::notification::{Notification, Urgency};
use kaze_shell_panels::{
    calendar_panel::CalendarPanel,
    clipboard_panel::{ClipboardEntry, ClipboardPanel},
    control_center::{ControlCenter, ControlCenterAction, QuickToggle},
    launcher_panel::{LauncherAction, LauncherPanel},
    notification_toast::{NotificationAction, NotificationToast},
    osd::{Osd, OsdKind},
    overview::{Overview, OverviewWindow},
    panel_manager::{PanelId, PanelManager},
    switcher::{Switcher, SwitcherAction},
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::Rect,
    input::{InputEvent, Modifiers},
    style::ThemeStyle,
};
use std::time::Duration;

fn style() -> ThemeStyle {
    let neutral = RgbaColor::rgba(0.2, 0.2, 0.2, 1.0);
    ThemeStyle {
        surface: neutral,
        surface_variant: neutral,
        primary: neutral,
        on_primary: neutral,
        text: neutral,
        muted: neutral,
        outline: neutral,
        danger: neutral,
        radius: 8.0,
        spacing: 8.0,
        elevation: 4.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}
fn bounds() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 300.0,
    }
}

#[test]
fn panel_manager_excludes_and_escape_dismisses() {
    let mut manager = PanelManager::default();
    assert_eq!(manager.open(PanelId::Launcher), None);
    assert_eq!(manager.open(PanelId::Calendar), Some(PanelId::Launcher));
    assert!(manager.dispatch(&InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default()
    }));
    assert_eq!(manager.active(), None);
}

#[test]
fn launcher_search_navigation_and_activation() {
    let mut panel = LauncherPanel::default();
    panel.set_results(vec![
        LauncherResult {
            id: "a".into(),
            title: "Alpha".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "b".into(),
            title: "Beta".into(),
            ..LauncherResult::default()
        },
    ]);
    panel.search("bet");
    assert_eq!(panel.results().len(), 1);
    panel.search("");
    let down = InputEvent::KeyPress {
        key: "ArrowDown".into(),
        modifiers: Modifiers::default(),
    };
    let _ = panel.handle_input(&down);
    assert_eq!(panel.selected(), 1);
    assert_eq!(
        panel.handle_input(&InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default()
        }),
        Some(LauncherAction::Activate("b".into()))
    );
    assert!(!panel.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn launcher_extra_math_and_emoji_results_precede_desktop_results() {
    let mut panel = LauncherPanel::default();
    panel.set_results(vec![LauncherResult {
        id: "desktop".into(),
        title: "2 Desktop".into(),
        ..LauncherResult::default()
    }]);
    panel.set_extra_results(vec![
        LauncherResult {
            id: "math".into(),
            title: "2 + 2".into(),
            category: "math".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "emoji".into(),
            title: "2 smile".into(),
            category: "emoji".into(),
            ..LauncherResult::default()
        },
    ]);
    panel.search("2");
    assert_eq!(
        panel
            .results()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["math", "emoji", "desktop"]
    );
    let (_, draw) = panel.render(&style(), bounds());
    assert!(draw.commands.iter().any(|command| matches!(command, kaze_ui::paint::DrawCommand::Icon { name, .. } if name == "calculator")));
    assert!(draw.commands.iter().any(|command| matches!(command, kaze_ui::paint::DrawCommand::Icon { name, .. } if name == "mood-smile")));
}

#[test]
fn control_center_emits_values_and_draws() {
    let mut panel = ControlCenter::default();
    assert_eq!(
        panel.toggle(QuickToggle::Wifi),
        ControlCenterAction::Toggle(QuickToggle::Wifi, true)
    );
    assert_eq!(panel.set_volume(0.75), ControlCenterAction::Volume(0.75));
    assert_eq!(
        panel.set_brightness(1.5),
        ControlCenterAction::Brightness(1.0)
    );
    assert!(!panel.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn notifications_osd_and_calendar_render_and_act() {
    let mut notifications = NotificationToast::default();
    let notification = Notification {
        id: 7,
        data: kaze_notification::notification::NotificationRequest {
            urgency: Urgency::Critical,
            summary: "Alert".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    notifications.push(notification);
    assert_eq!(
        NotificationToast::urgency_color(Urgency::Critical, &style()),
        style().danger
    );
    assert!(!notifications
        .render_center(&style(), bounds())
        .1
        .commands
        .is_empty());
    assert_eq!(notifications.dismiss(7), NotificationAction::Dismiss(7));
    let osd = Osd::new(OsdKind::Volume, 0.5, Duration::from_secs(1));
    assert_eq!(osd.progress(), 0.5);
    assert!(!osd.render(&style(), bounds()).1.commands.is_empty());
    let mut calendar = CalendarPanel {
        year: 2025,
        month: 1,
        selected_day: 1,
        events: vec![CalendarEvent {
            title: "Event".into(),
            ..Default::default()
        }],
    };
    assert!(calendar.navigate("ArrowRight").is_some());
    assert!(!calendar.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn clipboard_switcher_and_overview_navigate_and_render() {
    let mut clipboard = ClipboardPanel {
        entries: vec![
            ClipboardEntry {
                text: "one".into(),
                pinned: false,
            },
            ClipboardEntry {
                text: "two".into(),
                pinned: false,
            },
        ],
        selected: 0,
    };
    assert!(clipboard.navigate("ArrowDown").is_some());
    assert!(!clipboard.render(&style(), bounds()).1.commands.is_empty());
    let mut switcher = Switcher {
        windows: vec![("1".into(), "One".into()), ("2".into(), "Two".into())],
        selected: 0,
    };
    switcher.cycle(true);
    assert_eq!(
        switcher.handle_key("Enter"),
        Some(SwitcherAction::Focus("2".into()))
    );
    assert!(!switcher.render(&style(), bounds()).1.commands.is_empty());
    let overview = Overview {
        windows: vec![OverviewWindow {
            id: "1".into(),
            title: "One".into(),
            workspace: 1,
        }],
        selected: 0,
        columns: 2,
    };
    assert_eq!(overview.grid_position(0), (0, 0));
    assert!(!overview.render(&style(), bounds()).1.commands.is_empty());
}
