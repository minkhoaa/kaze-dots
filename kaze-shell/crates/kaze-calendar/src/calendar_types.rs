use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    #[serde(rename = "calendar")]
    pub calendar_name: String,
    #[serde(rename = "color")]
    pub color_hex: String,
    #[serde(rename = "source")]
    pub source_id: String,
    pub location: String,
    pub url: String,
    pub web_url: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub declined: bool,
    #[serde(rename = "reminders", skip_serializing_if = "Option::is_none")]
    pub reminder_lead_seconds: Option<Vec<i32>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalendarSnapshot {
    pub valid: bool,
    pub events: Vec<CalendarEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarSource {
    pub id: String,
    pub name: String,
    #[serde(default = "default_selected")]
    pub default_selected: bool,
}

fn default_selected() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeWindow {
    pub start: i64,
    pub end: i64,
}

impl TimeWindow {
    pub(crate) fn valid_for_ical(self) -> bool {
        const YEAR_1_START: i64 = -62_135_596_800;
        const YEAR_10000_START: i64 = 253_402_300_800;
        self.start >= YEAR_1_START && self.start <= self.end && self.end < YEAR_10000_START
    }

    pub fn overlaps(self, event: &CalendarEvent) -> bool {
        event.start <= self.end && event.end >= self.start
    }
}

pub(crate) fn unix_now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}
