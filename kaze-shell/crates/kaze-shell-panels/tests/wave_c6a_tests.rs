use kaze_notification::notification::{Notification, Urgency};
use kaze_shell_panels::{
    calendar_panel::CalendarPanel,
    control_center::{ControlCenter, ControlCenterAction},
    notification_toast::NotificationToast,
};
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
};

fn bounds() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 400.0,
    }
}

fn press(x: f32, y: f32) -> InputEvent {
    InputEvent::Press {
        position: Point { x, y },
        button: 1,
    }
}

#[test]
fn control_center_header_and_slider_drag() {
    let mut center = ControlCenter::default();
    assert_eq!(
        center.handle_pointer(press(340.0, 15.0), bounds()),
        Some(ControlCenterAction::OpenSettings)
    );
    assert_eq!(
        center.handle_pointer(press(370.0, 15.0), bounds()),
        Some(ControlCenterAction::OpenSession)
    );
    assert!(
        matches!(center.handle_pointer(press(100.0, 280.0), bounds()), Some(ControlCenterAction::Volume(value)) if (value - 0.175).abs() < 0.001)
    );
    assert_eq!(center.dragging_slider, Some("volume"));
    assert!(
        matches!(center.handle_pointer(InputEvent::Move(Point { x: 300.0, y: 10.0 }), bounds()), Some(ControlCenterAction::Volume(value)) if (value - 0.825).abs() < 0.001)
    );
    assert!(
        matches!(center.handle_pointer(InputEvent::Release { position: Point { x: 300.0, y: 10.0 }, button: 1 }, bounds()), Some(ControlCenterAction::Volume(value)) if (value - 0.825).abs() < 0.001)
    );
    assert_eq!(center.dragging_slider, None);
}

#[test]
fn calendar_arrows_navigate_months() {
    let mut calendar = CalendarPanel {
        year: 2025,
        month: 1,
        ..CalendarPanel::default()
    };
    assert!(calendar.handle_pointer(press(20.0, 20.0), bounds()));
    assert_eq!((calendar.year, calendar.month), (2024, 12));
    assert!(calendar.handle_pointer(press(380.0, 20.0), bounds()));
    assert_eq!((calendar.year, calendar.month), (2025, 1));
}

#[test]
fn notification_dismiss_and_clear_all() {
    let notification = |id| Notification {
        id,
        data: kaze_notification::notification::NotificationRequest {
            urgency: Urgency::Normal,
            summary: "Alert".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut center = NotificationToast::default();
    center.push(notification(1));
    center.push(notification(2));
    assert!(center.handle_pointer(press(380.0, 60.0), bounds()));
    assert_eq!(center.items.len(), 1);
    assert_eq!(center.items[0].id, 2);
    assert!(center.handle_pointer(press(330.0, 20.0), bounds()));
    assert!(center.items.is_empty());
}
