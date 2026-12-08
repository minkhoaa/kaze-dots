use crate::{
    event_link::resolve_event_link,
    google_calendar_list::GoogleCalendar,
    google_reminders::{declined_by_self, google_event_reminders, google_reminder_list},
    ical_parser::{normalize_color, parse_iso},
    sync_failure::SyncFailure,
    CalendarEvent, TimeWindow,
};
use kaze_core::time::time_format::format_utc_time;
use kaze_net::{http_client::HttpRequest, uri::encode_component};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_GOOGLE_API: &str = "https://www.googleapis.com/calendar/v3";
pub const DEFAULT_OAUTH_BROKER: &str = "https://api.kaze-shell.dev/v1/calendar/oauth/google";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleEndpoints {
    pub oauth_broker: String,
    pub calendar_api: String,
}

impl Default for GoogleEndpoints {
    fn default() -> Self {
        Self {
            oauth_broker: DEFAULT_OAUTH_BROKER.into(),
            calendar_api: DEFAULT_GOOGLE_API.into(),
        }
    }
}

pub(crate) fn timestamp(time: i64) -> SystemTime {
    let duration = Duration::from_secs(time.unsigned_abs());
    if time < 0 {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    }
    .unwrap_or(UNIX_EPOCH)
}

pub(crate) fn bearer(token: &str) -> Result<String, SyncFailure> {
    if token.is_empty()
        || token
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(SyncFailure::Credentials);
    }
    Ok(format!("Authorization: Bearer {token}"))
}

fn with_page(mut url: String, page: Option<&str>) -> String {
    if let Some(page) = page {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str("pageToken=");
        url.push_str(&encode_component(page));
    }
    url
}

pub fn calendar_list_request_with_endpoints(
    endpoints: &GoogleEndpoints,
    token: &str,
    page: Option<&str>,
) -> Result<HttpRequest, SyncFailure> {
    let base = endpoints.calendar_api.trim_end_matches('/');
    Ok(HttpRequest {
        headers: vec![bearer(token)?],
        ..HttpRequest::get(with_page(format!("{base}/users/me/calendarList"), page))
    })
}

pub fn calendar_list_request(token: &str, page: Option<&str>) -> Result<HttpRequest, SyncFailure> {
    calendar_list_request_with_endpoints(&GoogleEndpoints::default(), token, page)
}

pub fn events_request_with_endpoints(
    endpoints: &GoogleEndpoints,
    token: &str,
    calendar: &str,
    window: TimeWindow,
    page: Option<&str>,
) -> Result<HttpRequest, SyncFailure> {
    let start = encode_component(format_utc_time(
        timestamp(window.start),
        "%Y-%m-%dT%H:%M:%SZ",
    ));
    let end = encode_component(format_utc_time(timestamp(window.end), "%Y-%m-%dT%H:%M:%SZ"));
    let calendar = encode_component(calendar);
    let base = endpoints.calendar_api.trim_end_matches('/');
    let url = format!("{base}/calendars/{calendar}/events?singleEvents=true&orderBy=startTime&maxResults=2500&timeMin={start}&timeMax={end}");
    Ok(HttpRequest {
        headers: vec![bearer(token)?],
        ..HttpRequest::get(with_page(url, page))
    })
}

pub fn events_request(
    token: &str,
    calendar: &str,
    window: TimeWindow,
    page: Option<&str>,
) -> Result<HttpRequest, SyncFailure> {
    events_request_with_endpoints(&GoogleEndpoints::default(), token, calendar, window, page)
}

pub fn parse_events(
    body: &[u8],
    calendar: &GoogleCalendar,
) -> Result<(Vec<CalendarEvent>, Option<String>), SyncFailure> {
    const COLORS: [&str; 11] = [
        "#7986cb", "#33b679", "#8e24aa", "#e67c73", "#f6bf26", "#f4511e", "#039be5", "#616161",
        "#3f51b5", "#0b8043", "#d50000",
    ];
    let root: Value = serde_json::from_slice(body).map_err(|_| SyncFailure::InvalidResponse)?;
    if !root.is_object() {
        return Err(SyncFailure::InvalidResponse);
    }
    let defaults = google_reminder_list(&root["defaultReminders"]);
    let events = root["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let text = |key| item[key].as_str().unwrap_or_default();
            if text("status") == "cancelled" {
                return None;
            }
            let endpoint = |node: &Value| {
                node["date"]
                    .as_str()
                    .and_then(|d| parse_iso(d, None))
                    .or_else(|| parse_iso(node["dateTime"].as_str()?, node["timeZone"].as_str()))
            };
            let (start, all_day) = endpoint(&item["start"])?;
            let end = endpoint(&item["end"]).map_or(start, |(end, _)| end);
            let location = text("location").to_owned();
            let mut url = resolve_event_link(&location, text("hangoutLink"), "");
            if url.is_empty() {
                url = resolve_event_link("", text("description"), "");
            }
            let color_hex = text("colorId")
                .parse::<usize>()
                .ok()
                .and_then(|n| COLORS.get(n.checked_sub(1)?))
                .map_or_else(|| normalize_color(&calendar.color), |s| (*s).into());
            Some(CalendarEvent {
                id: text("id").into(),
                title: text("summary").into(),
                calendar_name: calendar.source.name.clone(),
                source_id: calendar.source.id.clone(),
                color_hex,
                location,
                url,
                web_url: resolve_event_link("", "", text("htmlLink")),
                start,
                end,
                all_day,
                declined: declined_by_self(item),
                reminder_lead_seconds: google_event_reminders(item, &defaults),
            })
        })
        .collect();
    let next = root["nextPageToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok((events, next))
}
