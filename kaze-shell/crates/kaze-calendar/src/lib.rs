#![deny(clippy::unwrap_used)]

pub mod caldav_client;
pub mod caldav_discovery;
pub mod calendar_cache;
pub mod calendar_credential_store;
pub mod calendar_discovery_state;
pub mod calendar_poll_source;
pub mod calendar_reminder_monitor;
pub mod calendar_reminder_poll_source;
pub mod calendar_reminders;
pub mod calendar_service;
pub mod calendar_types;
pub mod event_link;
pub mod event_merge;
pub mod google_calendar_list;
pub mod google_client;
pub mod google_oauth;
pub mod google_reminders;
pub mod ical_parser;
pub mod sync_failure;
pub mod vdir_reader;

pub use calendar_types::{CalendarEvent, CalendarSnapshot, CalendarSource, TimeWindow};
pub use google_client::GoogleEndpoints;
