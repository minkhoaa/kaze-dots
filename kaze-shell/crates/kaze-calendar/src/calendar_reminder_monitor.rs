use crate::{
    calendar_reminders::{self, ReminderSettings, MAX_CATCHUP},
    CalendarEvent, CalendarSnapshot,
};
use kaze_core::time::time_format::format_local_unix_time;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Default, Serialize, Deserialize)]
pub struct ReminderState {
    pub fired: HashSet<String>,
    pub digest_date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReminderEvent {
    Show {
        key: String,
        summary: String,
        body: String,
        url: Option<String>,
    },
    Update {
        key: String,
        body: String,
    },
    CatchUp(usize),
    Digest {
        titles: Vec<String>,
        additional: usize,
    },
}

struct Countdown {
    key: String,
    event: CalendarEvent,
    minutes: i64,
}

#[derive(Default)]
pub struct CalendarReminderMonitor {
    pub settings: ReminderSettings,
    pub state: ReminderState,
    snapshot: CalendarSnapshot,
    countdowns: Vec<Countdown>,
    events: Vec<ReminderEvent>,
    next_wake: Option<i64>,
    dirty: bool,
}

fn body(event: &CalendarEvent, minutes: i64) -> String {
    let time = format_local_unix_time(event.start, "%H:%M");
    let mut text = if minutes == 0 {
        format!("Starting now ({time})")
    } else {
        format!("Starts in {minutes} min ({time})")
    };
    if !event.location.is_empty() {
        text.push('\n');
        text.push_str(&event.location);
    }
    text
}

impl CalendarReminderMonitor {
    pub fn set_snapshot(&mut self, snapshot: CalendarSnapshot, now: i64) {
        self.snapshot = snapshot;
        self.evaluate(now);
    }
    pub fn next_wake(&self) -> Option<i64> {
        self.next_wake
    }
    pub fn take_events(&mut self) -> Vec<ReminderEvent> {
        std::mem::take(&mut self.events)
    }
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    pub fn dismiss(&mut self, key: &str) {
        self.countdowns.retain(|c| c.key != key);
    }

    pub fn evaluate(&mut self, now: i64) {
        self.next_wake = None;
        if !self.settings.enabled || !self.snapshot.valid {
            self.countdowns.clear();
            return;
        }
        let before = self.state.fired.len();
        calendar_reminders::prune_fired_keys(&mut self.state.fired, now);
        self.dirty |= before != self.state.fired.len();
        let plan = calendar_reminders::plan_reminders(
            &self.snapshot,
            &self.settings,
            &self.state.fired,
            self.state.digest_date.as_deref(),
            now,
        );
        self.next_wake = plan.next_wake;
        let mut shown = 0;
        let mut skipped = 0;
        for due in plan.due {
            self.dirty |= self.state.fired.insert(due.key.clone());
            if !due.notify {
                continue;
            }
            if shown == MAX_CATCHUP {
                skipped += 1;
                continue;
            }
            let minutes = calendar_reminders::countdown_minutes(due.event.start, now);
            self.events.push(ReminderEvent::Show {
                key: due.key.clone(),
                summary: if due.event.title.is_empty() {
                    "Untitled event".into()
                } else {
                    due.event.title.clone()
                },
                body: body(due.event, minutes),
                url: (!due.event.url.is_empty()).then(|| due.event.url.clone()),
            });
            if minutes > 0 {
                if self.countdowns.len() == 16 {
                    self.countdowns.remove(0);
                }
                self.countdowns.push(Countdown {
                    key: due.key,
                    event: due.event.clone(),
                    minutes,
                });
            }
            shown += 1;
        }
        if skipped > 0 {
            self.events.push(ReminderEvent::CatchUp(skipped));
        }
        if !plan.digest.is_empty() {
            self.state.digest_date = Some(calendar_reminders::local_date_key(now));
            self.dirty = true;
            self.events.push(ReminderEvent::Digest {
                titles: plan
                    .digest
                    .iter()
                    .take(5)
                    .map(|e| e.title.clone())
                    .collect(),
                additional: plan.digest.len().saturating_sub(5),
            });
        }
        self.countdowns.retain_mut(|countdown| {
            let minutes = calendar_reminders::countdown_minutes(countdown.event.start, now);
            if minutes != countdown.minutes {
                countdown.minutes = minutes;
                self.events.push(ReminderEvent::Update {
                    key: countdown.key.clone(),
                    body: body(&countdown.event, minutes),
                });
            }
            if let Some(at) = calendar_reminders::countdown_next_change(countdown.event.start, now)
            {
                if self.next_wake.is_none_or(|wake| at < wake) {
                    self.next_wake = Some(at);
                }
                true
            } else {
                false
            }
        });
    }
}
