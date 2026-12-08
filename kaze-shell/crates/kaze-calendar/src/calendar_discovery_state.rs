use crate::CalendarSource;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Deserialize)]
struct StoredSources {
    calendars: Vec<CalendarSource>,
}
#[derive(Serialize)]
struct SourceRefs<'a> {
    calendars: Vec<&'a CalendarSource>,
}

pub fn serialize_sources(sources: &[CalendarSource]) -> Result<String, serde_json::Error> {
    serde_json::to_string(&SourceRefs {
        calendars: sources.iter().filter(|s| !s.id.is_empty()).collect(),
    })
}

pub fn parse_sources(text: &str) -> Vec<CalendarSource> {
    serde_json::from_str::<StoredSources>(text)
        .map(|s| {
            s.calendars
                .into_iter()
                .filter(|s| !s.id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn selected_source_ids(sources: &[CalendarSource], selected: &[String]) -> Vec<String> {
    let ids: HashSet<_> = selected.iter().collect();
    sources
        .iter()
        .filter(|s| {
            !s.id.is_empty()
                && if ids.is_empty() {
                    s.default_selected
                } else {
                    ids.contains(&s.id)
                }
        })
        .map(|s| s.id.clone())
        .collect()
}

pub fn set_source_checked(
    sources: &[CalendarSource],
    selected: &[String],
    id: &str,
    checked: bool,
) -> Vec<String> {
    if !sources.iter().any(|s| s.id == id) {
        return selected.to_vec();
    }
    let mut next = selected_source_ids(sources, selected);
    if checked {
        if !next.iter().any(|s| s == id) {
            next.push(id.into());
        }
    } else {
        next.retain(|s| s != id);
        if next.is_empty() {
            next.push(id.into());
        }
    }
    if sources
        .iter()
        .all(|s| next.contains(&s.id) == s.default_selected)
    {
        next.clear();
    }
    next
}
