#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
}

impl Range {
    pub const fn bounds(min: f64, max: f64) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
            step: None,
        }
    }

    pub const fn slider(min: f64, max: f64, step: f64) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
            step: Some(step),
        }
    }

    pub const fn minimum(min: f64) -> Self {
        Self {
            min: Some(min),
            max: None,
            step: None,
        }
    }

    pub(super) fn limit(self, value: f64) -> Option<f64> {
        self.min
            .filter(|&min| value < min)
            .or_else(|| self.max.filter(|&max| value > max))
    }
}

pub const UNIT: Range = Range::slider(0.0, 1.0, 0.01);
pub const SCALE: Range = Range::slider(0.5, 2.5, 0.05);
pub const REFRESH_MINUTES: Range = Range::slider(5.0, 240.0, 5.0);
pub const REMINDER_LEAD_MINUTES: Range = Range::slider(0.0, 1440.0, 5.0);
pub const PAST_EVENTS_THRESHOLD_MINUTES: Range = Range::slider(0.0, 1440.0, 5.0);
pub const BAR_THICKNESS: Range = Range::slider(10.0, 120.0, 1.0);

pub fn bar_thickness(value: i32) -> i32 {
    value.clamp(
        BAR_THICKNESS.min.unwrap_or_default() as i32,
        BAR_THICKNESS.max.unwrap_or_default() as i32,
    )
}

pub const ANIMATION_SPEED: Range = Range::slider(0.1, 4.0, 0.05);
pub const CORNER_RADIUS_SCALE: Range = Range::slider(0.0, 2.0, 0.05);
pub const CONTROL_CENTER_WIDTH: Range = Range::slider(600.0, 1200.0, 10.0);
pub const LAUNCHER_WIDTH: Range = Range::slider(560.0, 1100.0, 10.0);
pub const NOTIFICATION_WIDTH: Range = Range::slider(240.0, 500.0, 10.0);
pub const SCREEN_CORNERS_SIZE: Range = Range::slider(1.0, 100.0, 1.0);
pub const SCREEN_FRAME_THICKNESS: Range = Range::slider(0.0, 64.0, 1.0);
pub const HOT_CORNERS_DELAY_MS: Range = Range::slider(0.0, 2000.0, 50.0);
pub const CLIPBOARD_HISTORY_MAX_ENTRIES: Range = Range::slider(10.0, 10000.0, 10.0);
pub const SESSION_GRID_COLUMNS: Range = Range::slider(1.0, 5.0, 1.0);
pub const OSD_HIDE_DELAY_MS: Range = Range::slider(250.0, 10000.0, 50.0);
pub const LOCKSCREEN_TRANSITION_DURATION: Range = Range::slider(100.0, 30000.0, 100.0);
pub const BAR_AUTO_HIDE_DELAY_MS: Range = Range::slider(0.0, 600000.0, 1000.0);
pub const BAR_FONT_SCALE: Range = Range::slider(0.2, 2.5, 0.01);
pub const BAR_CAPSULE_BORDER_WIDTH: Range = Range::slider(0.0, 8.0, 0.5);
pub const BAR_CAPSULE_ACCORDION_MS: Range = Range::slider(0.0, 2000.0, 25.0);
pub const BAR_MARGIN_ENDS_PERCENT: Range = Range::slider(0.0, 49.0, 1.0);
pub const SCREENSHOT_REGION_BORDER_WIDTH: Range = Range::slider(0.0, 20.0, 0.5);
pub const SCREENSHOT_QUALITY: Range = Range::slider(1.0, 100.0, 1.0);
pub const BATTERY_WARNING_THRESHOLD: Range = Range::slider(0.0, 100.0, 1.0);
pub const WALLPAPER_TRANSITION_DURATION: Range = Range::slider(100.0, 30000.0, 100.0);
pub const WALLPAPER_AUTOMATION_INTERVAL: Range = Range::slider(1.0, 86400.0, 1.0);
pub const SPECTRUM_FRAME_RATE: Range = Range::slider(30.0, 240.0, 1.0);
pub const DOCK_ICON_SIZE: Range = Range::slider(16.0, 128.0, 1.0);
pub const DOCK_PADDING: Range = Range::slider(0.0, 100.0, 1.0);
pub const DOCK_ITEM_SPACING: Range = Range::slider(0.0, 100.0, 1.0);
pub const DOCK_MARGIN_ENDS: Range = Range::slider(0.0, 500.0, 1.0);
pub const DOCK_MARGIN_EDGE: Range = Range::slider(0.0, 100.0, 1.0);
pub const DOCK_RADIUS: Range = Range::slider(0.0, 80.0, 1.0);
pub const DOCK_AUTO_HIDE_REVEAL_DELAY_MS: Range = Range::slider(0.0, 2000.0, 50.0);
pub const DOCK_BORDER_WIDTH: Range = Range::slider(0.0, 20.0, 0.5);
pub const PANEL_BORDER_WIDTH: Range = Range::slider(0.0, 20.0, 0.5);
pub const OSD_BORDER_WIDTH: Range = Range::slider(0.0, 6.0, 0.5);
pub const NOTIFICATION_TOAST_BORDER_WIDTH: Range = Range::slider(0.0, 6.0, 0.5);
pub const DOCK_ACTIVE_SCALE: Range = Range::slider(0.1, 1.75, 0.05);
pub const DOCK_INACTIVE_SCALE: Range = Range::slider(0.1, 1.0, 0.05);
pub const DOCK_MAGNIFICATION_SCALE: Range = Range::slider(1.0, 2.0, 0.05);

#[test]
fn wave2b_bar_thickness_clamps_to_schema_endpoints() {
    for (raw, expected) in [
        (0, 10),
        (10, 10),
        (12, 12),
        (119, 119),
        (120, 120),
        (150, 120),
    ] {
        assert_eq!(bar_thickness(raw), expected);
    }
}
