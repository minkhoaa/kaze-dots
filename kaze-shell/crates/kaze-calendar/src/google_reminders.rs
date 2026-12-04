use crate::calendar_reminders::{normalize_reminder_leads, MAX_LEAD_SECONDS};
use serde_json::Value;

pub fn google_reminder_list(list: &Value) -> Vec<i32> {
    let mut leads: Vec<_> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            if !matches!(r["method"].as_str().unwrap_or("popup"), "popup" | "display") {
                return None;
            }
            let minutes = r["minutes"].as_i64()?;
            (0..=i64::from(MAX_LEAD_SECONDS / 60))
                .contains(&minutes)
                .then(|| (minutes * 60) as i32)
        })
        .collect();
    normalize_reminder_leads(&mut leads);
    leads
}

pub fn google_event_reminders(event: &Value, defaults: &[i32]) -> Option<Vec<i32>> {
    let reminders = event.get("reminders")?;
    if reminders["overrides"].is_array() {
        let leads = google_reminder_list(&reminders["overrides"]);
        if !leads.is_empty() {
            return Some(leads);
        }
    }
    if reminders["useDefault"].as_bool()? {
        (!defaults.is_empty()).then(|| defaults.to_vec())
    } else {
        Some(Vec::new())
    }
}

pub fn declined_by_self(event: &Value) -> bool {
    event["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|a| {
            a["self"].as_bool() == Some(true) && a["responseStatus"].as_str() == Some("declined")
        })
}
