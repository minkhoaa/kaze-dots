#![deny(clippy::unwrap_used)]

use kaze_calendar::{
    caldav_client::parse_report,
    caldav_discovery::{CalDavCredentials, Discovery, DiscoveryStep},
    calendar_cache::{self, EventsByAccount},
    calendar_reminder_monitor::{CalendarReminderMonitor, ReminderEvent},
    calendar_service::{CalendarAccount, CalendarBackend, CalendarChange, CalendarService},
    event_merge::merge_events,
    google_calendar_list::parse_calendar_list,
    google_client,
    ical_parser::{parse_ical_events, ParseControl, ParseError},
    sync_failure::SyncFailure,
    CalendarEvent, CalendarSnapshot, TimeWindow,
};
use kaze_net::HttpResponse;
use kaze_security::{initialize_security_primitives, SecureKey};
use std::{
    error::Error,
    fs,
    time::{Duration, Instant},
};

type TestResult = Result<(), Box<dyn Error>>;
const WINDOW: TimeWindow = TimeWindow {
    start: 1709856000,
    end: 1710460800,
};
const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:weekly\r\nSUMMARY:Status\r\n update\r\nDTSTART;TZID=America/New_York:20240308T090000\r\nDTEND;TZID=America/New_York:20240308T100000\r\nRRULE:FREQ=DAILY;COUNT=5\r\nEXDATE;TZID=America/New_York:20240309T090000\r\nLOCATION:Join (https://meet.example/standup)\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:weekly\r\nRECURRENCE-ID;TZID=America/New_York:20240311T090000\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn recurring_ical_with_dst_exdates_override_alarm_and_folded_text() -> TestResult {
    let events = parse_ical_events(ICS, WINDOW, &mut ParseControl::default())?;
    assert_eq!(events.len(), 3, "{events:?}");
    assert_eq!(events[0].title, "Statusupdate");
    assert_eq!(events[0].start, 1709906400);
    assert_eq!(events[1].start - events[0].start, 2 * 86400 - 3600);
    assert_eq!(events[2].start - events[1].start, 2 * 86400);
    assert_eq!(events[0].reminder_lead_seconds.as_deref(), Some(&[900][..]));
    assert_eq!(events[0].url, "https://meet.example/standup");
    assert_eq!(
        parse_ical_events(
            ICS,
            WINDOW,
            &mut ParseControl {
                remaining_work: 2,
                ..Default::default()
            }
        ),
        Err(ParseError::WorkBudgetExceeded)
    );
    assert_eq!(
        parse_ical_events("<html>login</html>", WINDOW, &mut ParseControl::default()),
        Err(ParseError::InvalidCalendar)
    );
    Ok(())
}

fn dav(body: &str) -> HttpResponse {
    HttpResponse {
        status: 207,
        transport_ok: true,
        body: body.as_bytes().to_vec(),
        ..Default::default()
    }
}

#[test]
fn caldav_discovery_report_and_cross_origin_guard() -> TestResult {
    let credentials = CalDavCredentials {
        endpoint: "https://calendar.example/dav/".into(),
        username: "alice".into(),
        password: None,
        tls: None,
        allow_redirect_auth: false,
    };
    let mut discovery = Discovery::new(credentials.clone());
    assert_eq!(discovery.request()?.method, "PROPFIND");
    let principal = |href| {
        dav(&format!(
            r#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:current-user-principal><d:href>{href}</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>"#
        ))
    };
    assert!(matches!(
        discovery.advance(&principal("https://other.example/principal/")),
        Err(SyncFailure::AccessDenied)
    ));
    let mut discovery = Discovery::new(credentials);
    let DiscoveryStep::Request(request) = discovery.advance(&principal("/users/alice/"))? else {
        return Err("expected principal request".into());
    };
    assert_eq!(request.url, "https://calendar.example/users/alice/");
    let home = dav(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-home-set><d:href>/calendar/alice/</d:href></c:calendar-home-set></d:prop></d:propstat></d:response></d:multistatus>"#,
    );
    assert!(matches!(
        discovery.advance(&home)?,
        DiscoveryStep::Request(_)
    ));
    let collections = dav(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/calendar/alice/work/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:displayname>Office &amp; Work</d:displayname></d:prop></d:propstat></d:response></d:multistatus>"#,
    );
    let DiscoveryStep::Complete(collections) = discovery.advance(&collections)? else {
        return Err("expected collections".into());
    };
    assert_eq!(collections[0].source.name, "Office & Work");
    let report = dav(&format!(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-data><![CDATA[{ICS}]]></c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#
    ));
    assert_eq!(
        parse_report(
            &report,
            &collections[0],
            WINDOW,
            &mut ParseControl::default()
        )?
        .len(),
        3
    );
    let malicious = dav(
        r#"<!DOCTYPE x [<!ENTITY probe SYSTEM "file:///not-a-calendar">]><multistatus>&probe;</multistatus>"#,
    );
    assert_eq!(
        parse_report(
            &malicious,
            &collections[0],
            WINDOW,
            &mut ParseControl::default()
        ),
        Err(SyncFailure::InvalidResponse)
    );
    Ok(())
}

#[test]
fn google_pages_selection_declines_and_reminders() -> TestResult {
    let (list,next) = parse_calendar_list(br#"{"items":[{"id":"a/b","summary":"Work","summaryOverride":"W","selected":true}],"nextPageToken":"abc"}"#)?;
    assert_eq!(next.as_deref(), Some("abc"));
    assert!(list[0].source.default_selected);
    let url = google_client::events_request("token", &list[0].source.id, WINDOW, Some("+&"))?.url;
    assert!(url.contains("/a%2Fb/events"), "{url}");
    assert!(url.ends_with("pageToken=%2B%26"));
    let (events,_) = google_client::parse_events(br#"{"defaultReminders":[{"method":"popup","minutes":5},{"method":"email","minutes":30}],"items":[{"id":"event","start":{"dateTime":"2024-03-08T09:00:00.0-05:00"},"reminders":{"useDefault":true},"attendees":[{"self":true,"responseStatus":"declined"}]}]}"#,&list[0])?;
    assert_eq!(events[0].start, 1709906400);
    assert!(events[0].declined);
    assert_eq!(events[0].reminder_lead_seconds, Some(vec![300]));
    Ok(())
}

#[test]
fn cache_round_trip_and_dedupe() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("cache.enc");
    assert!(initialize_security_primitives());
    let key = SecureKey::from_bytes(&[5; 32]).ok_or("fixture key")?;
    let different_key = SecureKey::from_bytes(&[6; 32]).ok_or("fixture key")?;
    let base = CalendarEvent {
        id: "one".into(),
        title: "Private meeting".into(),
        start: 2000,
        end: 4000,
        reminder_lead_seconds: Some(Vec::new()),
        ..Default::default()
    };
    let rich = CalendarEvent {
        id: "two".into(),
        title: "Private meeting [external]".into(),
        declined: true,
        color_hex: "#ff0000".into(),
        ..base.clone()
    };
    let accounts = EventsByAccount::from([("a".into(), vec![base]), ("b".into(), vec![rich])]);
    calendar_cache::save(&path, &key, &accounts)?;
    assert_eq!(calendar_cache::load(&path, &key)?, Some(accounts.clone()));
    assert!(calendar_cache::load(&path, &different_key).is_err());
    assert!(!fs::read(&path)?
        .windows(15)
        .any(|b| b == b"Private meeting"));
    let merged = merge_events(&accounts, true, &[r"\[external\]".into()]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].id, "two");
    assert!(!merged[0].declined);
    Ok(())
}

#[test]
fn reminders_collapse_and_update_at_countdown_boundary() {
    let mut monitor = CalendarReminderMonitor::default();
    let event = CalendarEvent {
        id: "event".into(),
        title: "Meeting".into(),
        start: 160,
        end: 260,
        reminder_lead_seconds: Some(vec![60, 120]),
        ..Default::default()
    };
    monitor.set_snapshot(
        CalendarSnapshot {
            valid: true,
            events: vec![event],
        },
        100,
    );
    assert!(matches!(
        monitor.take_events().as_slice(),
        [ReminderEvent::Show { .. }]
    ));
    assert_eq!(monitor.next_wake(), Some(160));
    monitor.evaluate(160);
    assert!(matches!(
        monitor.take_events().as_slice(),
        [ReminderEvent::Update { .. }]
    ));
    monitor.evaluate(161);
    assert!(monitor.take_events().is_empty());
}

#[test]
fn offline_service_discovers_vdir_and_retains_last_good_snapshot() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let work = tmp.path().join("work");
    fs::create_dir(&work)?;
    fs::write(work.join("displayname"), "Office")?;
    fs::write(work.join("event.ics"),"BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:local\nDTSTART:20240308T140000Z\nEND:VEVENT\nEND:VCALENDAR\n")?;
    let mut service = CalendarService::new("")?;
    service.set_offline(true);
    service.set_accounts(vec![CalendarAccount {
        id: "local".into(),
        selected: Vec::new(),
        backend: CalendarBackend::Vdir(tmp.path().into()),
    }]);
    let wait = |service: &mut CalendarService| -> TestResult {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            service.dispatch_work();
            if !service.take_changes().is_empty() {
                return Ok(());
            }
            std::thread::yield_now();
        }
        Err("vdir worker timed out".into())
    };
    wait(&mut service)?;
    assert!(service.snapshot().valid);
    assert_eq!(service.snapshot().events[0].calendar_name, "Office");
    fs::remove_dir_all(tmp.path())?;
    service.refresh();
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        service.dispatch_work();
        if let Some(change) = service.take_changes().pop() {
            assert_eq!(
                change,
                CalendarChange::Failed("local".into(), SyncFailure::NotFound)
            );
            break;
        }
        if Instant::now() >= end {
            return Err("vdir failure timed out".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(service.snapshot().events[0].id, "local");
    Ok(())
}
