use crate::{ical_parser::parse_iso, CalendarEvent, CalendarSnapshot};
use kaze_core::time::time_format::format_local_unix_time;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const MAX_LEAD_SECONDS: i32 = 30 * 24 * 3600;
pub const LATE_GRACE: i64 = 300;
pub const MAX_CATCHUP: usize = 3;

#[derive(Clone, Debug)]
pub struct ReminderSettings {
    pub enabled: bool,
    pub default_lead_minutes: i32,
    pub use_event_reminders: bool,
    pub all_day_digest_time: String,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            default_lead_minutes: 10,
            use_event_reminders: true,
            all_day_digest_time: "09:00".into(),
        }
    }
}

#[derive(Debug)]
pub struct DueReminder<'a> {
    pub event: &'a CalendarEvent,
    pub due: i64,
    pub lead_seconds: i32,
    pub from_default: bool,
    pub key: String,
    pub notify: bool,
}

#[derive(Default, Debug)]
pub struct ReminderPlan<'a> {
    pub due: Vec<DueReminder<'a>>,
    pub digest: Vec<&'a CalendarEvent>,
    pub next_wake: Option<i64>,
}

pub fn normalize_reminder_leads(leads: &mut Vec<i32>) {
    leads.retain(|lead| (0..=MAX_LEAD_SECONDS).contains(lead));
    leads.sort_unstable();
    leads.dedup();
    leads.truncate(5);
}

pub fn reminder_key(event: &CalendarEvent, lead: i32) -> String {
    let id = if event.id.is_empty() {
        format!("h{:x}", Sha256::digest(event.title.as_bytes()))
    } else {
        event.id.clone()
    };
    format!("{id}|{}|{lead}", event.start)
}

pub fn reminder_key_start(key: &str) -> Option<i64> {
    key.rsplit('|').nth(1)?.parse().ok()
}

pub fn prune_fired_keys(fired: &mut HashSet<String>, now: i64) {
    fired.retain(|key| {
        reminder_key_start(key).is_some_and(|time| time > now.saturating_sub(LATE_GRACE))
    });
}

pub fn local_date_key(time: i64) -> String {
    format_local_unix_time(time, "%Y-%m-%d")
}

pub fn digest_instant_for(time: i64, hhmm: &str) -> Option<i64> {
    let (hour, min) = hhmm.trim().split_once(':')?;
    let (hour, min): (u8, u8) = (hour.parse().ok()?, min.parse().ok()?);
    parse_iso(
        &format!("{}T{hour:02}:{min:02}:00", local_date_key(time)),
        None,
    )
    .map(|(time, _)| time)
}

pub fn all_day_event_covers_date(event: &CalendarEvent, now: i64) -> bool {
    if !event.all_day {
        return false;
    }
    let today = local_date_key(now);
    let start = local_date_key(event.start);
    let end = local_date_key(event.end);
    today >= start && (today == start || today < end)
}

pub fn countdown_minutes(start: i64, now: i64) -> i64 {
    start.saturating_sub(now).max(0).saturating_add(59) / 60
}

pub fn countdown_next_change(start: i64, now: i64) -> Option<i64> {
    let minutes = countdown_minutes(start, now);
    (minutes > 0).then(|| {
        start.saturating_sub(if minutes > 60 {
            3600
        } else {
            (minutes - 1) * 60
        })
    })
}

pub fn plan_reminders<'a>(
    snapshot: &'a CalendarSnapshot,
    config: &ReminderSettings,
    fired: &HashSet<String>,
    last_digest: Option<&str>,
    now: i64,
) -> ReminderPlan<'a> {
    let mut plan = ReminderPlan::default();
    if !config.enabled || !snapshot.valid {
        return plan;
    }
    let wake = |next: &mut Option<i64>, time| {
        if time > now && next.is_none_or(|n| time < n) {
            *next = Some(time);
        }
    };
    let default_lead = config
        .default_lead_minutes
        .saturating_mul(60)
        .clamp(0, MAX_LEAD_SECONDS);
    for event in &snapshot.events {
        if event.all_day || event.declined || event.start < now.saturating_sub(LATE_GRACE) {
            continue;
        }
        let leads = event
            .reminder_lead_seconds
            .as_deref()
            .filter(|_| config.use_event_reminders);
        for &lead in leads.unwrap_or(&[default_lead]) {
            if !(0..=MAX_LEAD_SECONDS).contains(&lead) {
                continue;
            }
            let due = event.start.saturating_sub(i64::from(lead));
            let key = reminder_key(event, if leads.is_none() { -1 } else { lead });
            if fired.contains(&key) {
                continue;
            }
            if due > now {
                wake(&mut plan.next_wake, due);
            } else if event.start > now || now.saturating_sub(due) <= LATE_GRACE {
                plan.due.push(DueReminder {
                    event,
                    due,
                    lead_seconds: lead,
                    from_default: leads.is_none(),
                    key,
                    notify: true,
                });
            }
        }
    }
    plan.due.sort_by(|a, b| {
        (a.event.start, &a.event.title, a.lead_seconds).cmp(&(
            b.event.start,
            &b.event.title,
            b.lead_seconds,
        ))
    });
    let mut last = None;
    for due in &mut plan.due {
        let group = (due.event.start, due.event.title.as_str());
        due.notify = last != Some(group);
        last = Some(group);
    }
    if let Some(at) = digest_instant_for(now, &config.all_day_digest_time) {
        if now < at {
            wake(&mut plan.next_wake, at);
        } else {
            if last_digest != Some(local_date_key(now).as_str()) {
                plan.digest = snapshot
                    .events
                    .iter()
                    .filter(|e| !e.declined && all_day_event_covers_date(e, now))
                    .collect();
            }
            if let Some(midnight) = digest_instant_for(now, "00:00") {
                if let Some(tomorrow) = digest_instant_for(
                    midnight.saturating_add(36 * 3600),
                    &config.all_day_digest_time,
                ) {
                    wake(&mut plan.next_wake, tomorrow);
                }
            }
        }
    }
    plan
}
