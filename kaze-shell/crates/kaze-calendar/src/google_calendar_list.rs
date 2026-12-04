use crate::{sync_failure::SyncFailure, CalendarSource};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleCalendar {
    pub source: CalendarSource,
    pub color: String,
}

pub fn parse_calendar_list(
    body: &[u8],
) -> Result<(Vec<GoogleCalendar>, Option<String>), SyncFailure> {
    let root: Value = serde_json::from_slice(body).map_err(|_| SyncFailure::InvalidResponse)?;
    if !root.is_object() {
        return Err(SyncFailure::InvalidResponse);
    }
    let calendars = root["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"].as_str()?.to_owned();
            if id.is_empty() {
                return None;
            }
            let name = item["summaryOverride"]
                .as_str()
                .or_else(|| item["summary"].as_str())
                .unwrap_or_default()
                .to_owned();
            Some(GoogleCalendar {
                source: CalendarSource {
                    id,
                    name,
                    default_selected: item["selected"].as_bool().unwrap_or(false),
                },
                color: item["backgroundColor"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect();
    let next = root["nextPageToken"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    Ok((calendars, next))
}
