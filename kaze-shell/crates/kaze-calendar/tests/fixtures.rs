#![deny(clippy::unwrap_used)]

use kaze_calendar::{
    caldav_client::parse_report,
    caldav_discovery::{CalDavCredentials, Discovery, DiscoveryStep},
    calendar_cache::{self, EventsByAccount},
    calendar_poll_source::CalendarPollSource,
    calendar_reminder_monitor::{CalendarReminderMonitor, ReminderEvent},
    calendar_service::{CalendarAccount, CalendarBackend, CalendarChange, CalendarService},
    event_merge::merge_events,
    google_calendar_list::parse_calendar_list,
    google_client,
    google_oauth::{self, GoogleEndpoints, PollStatus},
    ical_parser::{parse_ical_events, ParseControl, ParseError},
    sync_failure::SyncFailure,
    CalendarEvent, CalendarSnapshot, TimeWindow,
};
use kaze_core::{
    core::poll_source::{PollFd, PollSource},
    time::time_format::format_utc_time,
};
use kaze_net::{HttpClient, HttpResponse};
use kaze_security::{initialize_security_primitives, SecureBuffer, SecureKey};
use std::{
    collections::HashMap,
    error::Error,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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

struct MockHttpRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct MockHttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockHttpResponse {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

struct MockHttpServer {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockHttpServer {
    fn start(
        handler: impl Fn(MockHttpRequest) -> MockHttpResponse + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                if let Some(req) = read_http_request(&mut stream) {
                    let resp = handler(req);
                    let _ = write_http_response(&mut stream, resp);
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            handle: Some(handle),
        })
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

use std::io;

fn read_http_request(stream: &mut TcpStream) -> Option<MockHttpRequest> {
    let mut reader = BufReader::new(stream);
    let mut start = String::new();
    if reader.read_line(&mut start).ok()? == 0 {
        return None;
    }
    let mut parts = start.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_owned();
            if name == "content-length" {
                content_length = value.parse().unwrap_or(0);
            }
            headers.insert(name, value);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(MockHttpRequest {
        method,
        target,
        headers,
        body,
    })
}

fn write_http_response(stream: &mut TcpStream, resp: MockHttpResponse) -> io::Result<()> {
    let reason = match resp.status {
        200 => "OK",
        202 => "Accepted",
        207 => "Multi-Status",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        410 => "Gone",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        resp.body.len()
    )?;
    for (name, value) in resp.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&resp.body)?;
    stream.flush()
}

fn drive_service_until_change(
    service: &mut CalendarService,
) -> Result<CalendarChange, Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut fds: Vec<PollFd> = Vec::new();
    while Instant::now() < deadline {
        service.dispatch_work();
        if let Some(change) = service.take_changes().into_iter().next() {
            return Ok(change);
        }
        fds.clear();
        let mut source = CalendarPollSource(service);
        let start = source.add_poll_fds(&mut fds);
        let timeout = source.poll_timeout_ms();
        let timeout = if timeout < 0 { 50 } else { timeout.min(50) };
        unsafe {
            libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout);
        }
        source.dispatch(&fds, start);
        if let Some(change) = service.take_changes().into_iter().next() {
            return Ok(change);
        }
    }
    Err("calendar service timed out".into())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn drive_http_once(http: &mut HttpClient) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut fds: Vec<PollFd> = Vec::new();
    while Instant::now() < deadline {
        fds.clear();
        let start = fds.len();
        http.add_poll_fds(&mut fds);
        if fds.is_empty() && http.timeout_ms() < 0 {
            return Ok(());
        }
        let timeout = http.timeout_ms();
        let timeout = if timeout < 0 { 20 } else { timeout.min(20) };
        unsafe {
            libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout);
        }
        http.dispatch(&fds, start);
    }
    Err("http client timed out".into())
}

#[test]
fn mock_caldav_server_discovers_syncs_and_fires_reminders() -> TestResult {
    let now = unix_now();
    let start_ts = now + 300;
    let end_ts = start_ts + 1800;
    let fmt = |ts: i64| {
        let time = UNIX_EPOCH + Duration::from_secs(ts.unsigned_abs());
        format_utc_time(time, "%Y%m%dT%H%M%SZ")
    };
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:caldav-1\r\nSUMMARY:Design Review\r\nDTSTART:{}\r\nDTEND:{}\r\nLOCATION:Room 42 (https://meet.example/caldav)\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        fmt(start_ts),
        fmt(end_ts)
    );
    let server = MockHttpServer::start(move |req| {
        let body_str = String::from_utf8_lossy(&req.body);
        match (req.method.as_str(), req.target.as_str()) {
            ("PROPFIND", "/dav/") => MockHttpResponse::new(
                207,
                r#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:current-user-principal><d:href>/principals/alice/</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>"#,
            ),
            ("PROPFIND", "/principals/alice/") => MockHttpResponse::new(
                207,
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-home-set><d:href>/calendars/alice/</d:href></c:calendar-home-set></d:prop></d:propstat></d:response></d:multistatus>"#,
            ),
            ("PROPFIND", "/calendars/alice/") => MockHttpResponse::new(
                207,
                r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:i="http://apple.com/ns/ical/"><d:response><d:href>/calendars/alice/work/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:displayname>Work</d:displayname><i:calendar-color>#336699</i:calendar-color></d:prop></d:propstat></d:response></d:multistatus>"##,
            ),
            ("REPORT", "/calendars/alice/work/") if body_str.contains("calendar-query") => {
                MockHttpResponse::new(
                    207,
                    format!(
                        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-data><![CDATA[{ics}]]></c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#
                    ),
                )
            }
            _ => MockHttpResponse::new(404, b"not found".to_vec()),
        }
    })?;
    let mut service = CalendarService::new("")?;
    service.set_accounts(vec![CalendarAccount {
        id: "caldav-acct".into(),
        selected: Vec::new(),
        backend: CalendarBackend::CalDav {
            credentials: kaze_calendar::caldav_discovery::CalDavCredentials {
                endpoint: format!("{}/dav/", server.base_url()),
                username: "alice".into(),
                password: Some(Arc::new(SecureBuffer::from_bytes(b"secret"))),
                allow_redirect_auth: false,
                tls: None,
            },
            direct: None,
        },
    }]);
    let change = drive_service_until_change(&mut service)?;
    assert_eq!(change, CalendarChange::Updated("caldav-acct".into()));
    let events = &service.snapshot().events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Design Review");
    assert_eq!(events[0].calendar_name, "Work");
    assert_eq!(events[0].color_hex, "#336699");
    assert_eq!(events[0].url, "https://meet.example/caldav");

    let mut monitor = CalendarReminderMonitor::default();
    monitor.set_snapshot(service.snapshot().clone(), now);
    let alerts = monitor.take_events();
    assert!(
        matches!(alerts.as_slice(), [ReminderEvent::Show { summary, .. }] if summary == "Design Review"),
        "expected Show reminder, got {alerts:?}"
    );
    Ok(())
}

#[test]
fn mock_google_oauth_sync_401_retry_and_encrypted_cache_reload() -> TestResult {
    assert!(initialize_security_primitives());
    let now = unix_now();
    let event_start = format_utc_time(
        UNIX_EPOCH + Duration::from_secs((now + 1200).unsigned_abs()),
        "%Y-%m-%dT%H:%M:%SZ",
    );
    let event_end = format_utc_time(
        UNIX_EPOCH + Duration::from_secs((now + 3000).unsigned_abs()),
        "%Y-%m-%dT%H:%M:%SZ",
    );
    let refresh_count = Arc::new(AtomicUsize::new(0));
    let poll_count = Arc::new(AtomicUsize::new(0));
    let rc = Arc::clone(&refresh_count);
    let pc = Arc::clone(&poll_count);
    let server = MockHttpServer::start(move |req| {
        let auth = req
            .headers
            .get("authorization")
            .map(String::as_str)
            .unwrap_or_default();
        match (req.method.as_str(), req.target.as_str()) {
            ("POST", "/oauth/start") => MockHttpResponse::new(
                200,
                r#"{"session_id":"sess-1","poll_token":"poll-tok","auth_url":"http://127.0.0.1/auth","expires_in":300}"#,
            ),
            ("GET", "/oauth/result") => {
                if auth != "Bearer poll-tok" {
                    return MockHttpResponse::new(401, b"bad poll token".to_vec());
                }
                let n = pc.fetch_add(1, Ordering::AcqRel);
                if n == 0 {
                    MockHttpResponse::new(202, b"{}".to_vec())
                } else {
                    MockHttpResponse::new(
                        200,
                        format!(
                            r#"{{"access_token":"tok-init","refresh_token":"ref-init","expires_at":{}}}"#,
                            now + 3600
                        ),
                    )
                }
            }
            ("POST", "/oauth/refresh") => {
                let n = rc.fetch_add(1, Ordering::AcqRel);
                if n == 0 {
                    MockHttpResponse::new(
                        200,
                        format!(
                            r#"{{"access_token":"stale-tok","refresh_token":"rot-1","expires_at":{}}}"#,
                            now + 3600
                        ),
                    )
                } else {
                    MockHttpResponse::new(
                        200,
                        format!(
                            r#"{{"access_token":"fresh-tok","expires_at":{}}}"#,
                            now + 3600
                        ),
                    )
                }
            }
            ("GET", "/cal/v3/users/me/calendarList") => {
                if auth == "Bearer stale-tok" {
                    return MockHttpResponse::new(401, b"expired".to_vec());
                }
                if auth != "Bearer fresh-tok" {
                    return MockHttpResponse::new(401, b"unauthorized".to_vec());
                }
                MockHttpResponse::new(
                    200,
                    r##"{"items":[{"id":"primary","summary":"Personal","backgroundColor":"#11aa44","selected":true}]}"##,
                )
            }
            ("GET", path) if path.starts_with("/cal/v3/calendars/primary/events") => {
                if auth != "Bearer fresh-tok" {
                    return MockHttpResponse::new(401, b"unauthorized".to_vec());
                }
                MockHttpResponse::new(
                    200,
                    format!(
                        r#"{{"items":[{{"id":"g-1","summary":"Team Sync","start":{{"dateTime":"{event_start}"}},"end":{{"dateTime":"{event_end}"}},"hangoutLink":"https://meet.example/team"}}]}}"#
                    ),
                )
            }
            _ => MockHttpResponse::new(404, b"not found".to_vec()),
        }
    })?;
    let endpoints = GoogleEndpoints {
        oauth_broker: format!("{}/oauth", server.base_url()),
        calendar_api: format!("{}/cal/v3", server.base_url()),
    };

    let mut http = HttpClient::new("");
    let started: Arc<std::sync::Mutex<Option<Result<google_oauth::OAuthStart, SyncFailure>>>> =
        Arc::default();
    let started_cb = Arc::clone(&started);
    google_oauth::start_with_endpoints(&mut http, &endpoints, move |res| {
        if let Ok(mut slot) = started_cb.lock() {
            *slot = Some(res);
        }
    });
    drive_http_once(&mut http)?;
    let start = started
        .lock()
        .map_err(|_| "lock")?
        .take()
        .ok_or("missing oauth start")??;
    assert_eq!(start.session_id, "sess-1");

    let mut poll_once = |token: &str| -> Result<PollStatus, Box<dyn Error>> {
        let polled: Arc<std::sync::Mutex<Option<Result<PollStatus, SyncFailure>>>> = Arc::default();
        let polled_cb = Arc::clone(&polled);
        google_oauth::poll_with_endpoints(&mut http, &endpoints, token, move |res| {
            if let Ok(mut slot) = polled_cb.lock() {
                *slot = Some(res);
            }
        });
        drive_http_once(&mut http)?;
        let result = polled
            .lock()
            .map_err(|_| "lock")?
            .take()
            .ok_or("missing poll")??;
        Ok(result)
    };
    assert!(matches!(poll_once(&start.poll_token)?, PollStatus::Pending));
    let PollStatus::Complete(initial_tokens) = poll_once(&start.poll_token)? else {
        return Err("expected complete oauth poll".into());
    };
    assert_eq!(initial_tokens.refresh_token.bytes(), b"ref-init");

    let mut service = CalendarService::with_endpoints("", endpoints.clone())?;
    let account = CalendarAccount {
        id: "google-acct".into(),
        selected: Vec::new(),
        backend: CalendarBackend::Google {
            refresh_token: initial_tokens.refresh_token,
            access: None,
        },
    };
    service.set_accounts(vec![account]);
    let change = drive_service_until_change(&mut service)?;
    assert_eq!(change, CalendarChange::Updated("google-acct".into()));
    assert_eq!(refresh_count.load(Ordering::Acquire), 2);
    let rotated = service.take_rotated_tokens();
    assert_eq!(
        rotated.get("google-acct").map(SecureBuffer::bytes),
        Some(b"rot-1".as_slice())
    );
    assert_eq!(service.snapshot().events.len(), 1);
    assert_eq!(service.snapshot().events[0].title, "Team Sync");
    assert_eq!(
        service.snapshot().events[0].url,
        "https://meet.example/team"
    );

    let dir = tempfile::tempdir()?;
    let cache_path = dir.path().join("google_cache.enc");
    let key = SecureKey::from_bytes(&[9; 32]).ok_or("cache key")?;
    service.save_cache(&cache_path, &key)?;

    let mut restarted = CalendarService::with_endpoints("", endpoints)?;
    restarted.set_offline(true);
    restarted.set_accounts(vec![CalendarAccount {
        id: "google-acct".into(),
        selected: Vec::new(),
        backend: CalendarBackend::Google {
            refresh_token: SecureBuffer::from_bytes(b"rot-1"),
            access: None,
        },
    }]);
    assert!(restarted.load_cache(&cache_path, &key)?);
    assert!(restarted.snapshot().valid);
    assert_eq!(restarted.snapshot().events.len(), 1);
    assert_eq!(restarted.snapshot().events[0].title, "Team Sync");
    Ok(())
}

#[test]
fn mock_servers_reject_cross_origin_redirects_and_recover_from_malformed_payloads() -> TestResult {
    let server = MockHttpServer::start(|req| match req.target.as_str() {
        "/redirect" => MockHttpResponse::new(302, b"".to_vec())
            .with_header("Location", "http://other.example/evil/"),
        "/oauth/refresh" => {
            MockHttpResponse::new(200, r#"{"access_token":"ok-tok","expires_at":4102444800}"#)
        }
        "/cal/v3/users/me/calendarList" => MockHttpResponse::new(200, b"not-json".to_vec()),
        "/oauth/start-bad" => MockHttpResponse::new(
            200,
            r#"{"session_id":"s","poll_token":"p","auth_url":"javascript:alert(1)"}"#,
        ),
        _ => MockHttpResponse::new(404, b"".to_vec()),
    })?;

    let bad_resp = HttpResponse {
        transport_ok: true,
        status: 200,
        body: br#"{"session_id":"s","poll_token":"p","auth_url":"javascript:alert(1)"}"#.to_vec(),
        ..Default::default()
    };
    let endpoints = GoogleEndpoints {
        oauth_broker: format!("{}/oauth", server.base_url()),
        calendar_api: format!("{}/cal/v3", server.base_url()),
    };
    assert_eq!(
        google_oauth::parse_start_with_endpoints(&bad_resp, &endpoints).err(),
        Some(SyncFailure::InvalidResponse)
    );

    let mut caldav_service = CalendarService::new("")?;
    caldav_service.set_accounts(vec![CalendarAccount {
        id: "caldav-redir".into(),
        selected: Vec::new(),
        backend: CalendarBackend::CalDav {
            credentials: kaze_calendar::caldav_discovery::CalDavCredentials {
                endpoint: format!("{}/redirect", server.base_url()),
                username: "alice".into(),
                password: None,
                allow_redirect_auth: false,
                tls: None,
            },
            direct: None,
        },
    }]);
    let change = drive_service_until_change(&mut caldav_service)?;
    assert_eq!(
        change,
        CalendarChange::Failed("caldav-redir".into(), SyncFailure::AccessDenied)
    );

    let mut google_service = CalendarService::with_endpoints("", endpoints)?;
    google_service.set_accounts(vec![CalendarAccount {
        id: "google-bad".into(),
        selected: Vec::new(),
        backend: CalendarBackend::Google {
            refresh_token: SecureBuffer::from_bytes(b"ref-tok"),
            access: None,
        },
    }]);
    let change = drive_service_until_change(&mut google_service)?;
    assert_eq!(
        change,
        CalendarChange::Failed("google-bad".into(), SyncFailure::InvalidResponse)
    );
    Ok(())
}

#[test]
fn mock_caldav_auth_header_empty_calendar_report_redirect_and_recovery() -> TestResult {
    let now = unix_now();
    let start_ts = now + 600;
    let end_ts = start_ts + 900;
    let fmt = |ts: i64| {
        let time = UNIX_EPOCH + Duration::from_secs(ts.unsigned_abs());
        format_utc_time(time, "%Y%m%dT%H%M%SZ")
    };
    let good_ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:good-1\r\nSUMMARY:Initial Event\r\nDTSTART:{}\r\nDTEND:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        fmt(start_ts),
        fmt(end_ts)
    );
    let phase = Arc::new(AtomicUsize::new(0));
    let phase_srv = Arc::clone(&phase);
    let saw_basic_auth = Arc::new(AtomicBool::new(false));
    let auth_srv = Arc::clone(&saw_basic_auth);
    let server = MockHttpServer::start(move |req| {
        let auth = req.headers.get("authorization").map(String::as_str);
        if auth != Some("Basic YWxpY2U6c2VjcmV0") {
            return MockHttpResponse::new(401, b"missing basic auth".to_vec());
        }
        auth_srv.store(true, Ordering::Release);
        match (req.method.as_str(), req.target.as_str()) {
            ("PROPFIND", "/dav/") => MockHttpResponse::new(
                207,
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><d:current-user-principal><d:href>/p/</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>"#,
            ),
            ("PROPFIND", "/p/") => MockHttpResponse::new(
                207,
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-home-set><d:href>/h/</d:href></c:calendar-home-set></d:prop></d:propstat></d:response></d:multistatus>"#,
            ),
            ("PROPFIND", "/h/") => MockHttpResponse::new(
                207,
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/h/cal/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:displayname>Cal</d:displayname></d:prop></d:propstat></d:response></d:multistatus>"#,
            ),
            ("REPORT", "/h/cal/") => match phase_srv.load(Ordering::Acquire) {
                0 => MockHttpResponse::new(
                    207,
                    format!(
                        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-data><![CDATA[{good_ics}]]></c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#
                    ),
                ),
                1 => MockHttpResponse::new(207, b"<d:multistatus><broken".to_vec()),
                2 => MockHttpResponse::new(
                    207,
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:propstat><d:prop><c:calendar-data>NOT-ICAL</c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#.as_bytes().to_vec(),
                ),
                3 => MockHttpResponse::new(302, b"".to_vec())
                    .with_header("Location", "http://other.example/evil-cal/"),
                _ => MockHttpResponse::new(
                    207,
                    r#"<d:multistatus xmlns:d="DAV:"/>"#.as_bytes().to_vec(),
                ),
            },
            _ => MockHttpResponse::new(404, b"".to_vec()),
        }
    })?;

    let mut unauth_service = CalendarService::new("")?;
    unauth_service.set_accounts(vec![CalendarAccount {
        id: "no-auth".into(),
        selected: Vec::new(),
        backend: CalendarBackend::CalDav {
            credentials: CalDavCredentials {
                endpoint: format!("{}/dav/", server.base_url()),
                username: String::new(),
                password: None,
                allow_redirect_auth: false,
                tls: None,
            },
            direct: None,
        },
    }]);
    assert_eq!(
        drive_service_until_change(&mut unauth_service)?,
        CalendarChange::Failed("no-auth".into(), SyncFailure::Authentication)
    );

    let mut service = CalendarService::new("")?;
    service.set_accounts(vec![CalendarAccount {
        id: "caldav-rec".into(),
        selected: Vec::new(),
        backend: CalendarBackend::CalDav {
            credentials: CalDavCredentials {
                endpoint: format!("{}/dav/", server.base_url()),
                username: "alice".into(),
                password: Some(Arc::new(SecureBuffer::from_bytes(b"secret"))),
                allow_redirect_auth: false,
                tls: None,
            },
            direct: None,
        },
    }]);
    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Updated("caldav-rec".into())
    );
    assert!(saw_basic_auth.load(Ordering::Acquire));
    assert_eq!(service.snapshot().events.len(), 1);
    assert_eq!(service.snapshot().events[0].title, "Initial Event");

    for next_phase in [1, 2] {
        phase.store(next_phase, Ordering::Release);
        service.refresh();
        assert_eq!(
            drive_service_until_change(&mut service)?,
            CalendarChange::Failed("caldav-rec".into(), SyncFailure::InvalidResponse)
        );
        assert_eq!(service.snapshot().events.len(), 1);
        assert_eq!(service.snapshot().events[0].title, "Initial Event");
    }

    phase.store(3, Ordering::Release);
    service.refresh();
    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Failed("caldav-rec".into(), SyncFailure::AccessDenied)
    );
    assert_eq!(service.snapshot().events.len(), 1);

    phase.store(4, Ordering::Release);
    service.refresh();
    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Updated("caldav-rec".into())
    );
    assert!(service.snapshot().valid);
    assert!(service.snapshot().events.is_empty());
    Ok(())
}

#[test]
fn mock_google_events_401_terminal_failure_and_empty_calendar_list() -> TestResult {
    let now = unix_now();
    let mode = Arc::new(AtomicUsize::new(0));
    let mode_srv = Arc::clone(&mode);
    let refresh_calls = Arc::new(AtomicUsize::new(0));
    let rc = Arc::clone(&refresh_calls);
    let server = MockHttpServer::start(move |req| {
        let auth = req
            .headers
            .get("authorization")
            .map(String::as_str)
            .unwrap_or_default();
        match (req.method.as_str(), req.target.as_str()) {
            ("POST", "/oauth/refresh") => {
                let n = rc.fetch_add(1, Ordering::AcqRel);
                let tok = if n == 0 { "tok-1" } else { "tok-2" };
                MockHttpResponse::new(
                    200,
                    format!(r#"{{"access_token":"{tok}","expires_at":{}}}"#, now + 3600),
                )
            }
            ("GET", "/cal/v3/users/me/calendarList") => {
                if mode_srv.load(Ordering::Acquire) == 2 {
                    MockHttpResponse::new(200, r#"{"items":[]}"#.as_bytes().to_vec())
                } else {
                    MockHttpResponse::new(
                        200,
                        r#"{"items":[{"id":"primary","summary":"Main","selected":true}]}"#
                            .as_bytes()
                            .to_vec(),
                    )
                }
            }
            ("GET", path) if path.starts_with("/cal/v3/calendars/primary/events") => {
                if mode_srv.load(Ordering::Acquire) == 0 && auth == "Bearer tok-2" {
                    MockHttpResponse::new(200, r#"{"items":[]}"#.as_bytes().to_vec())
                } else {
                    MockHttpResponse::new(401, b"unauthorized".to_vec())
                }
            }
            _ => MockHttpResponse::new(404, b"".to_vec()),
        }
    })?;

    let endpoints = GoogleEndpoints {
        oauth_broker: format!("{}/oauth", server.base_url()),
        calendar_api: format!("{}/cal/v3", server.base_url()),
    };
    let mut service = CalendarService::with_endpoints("", endpoints)?;
    service.set_accounts(vec![CalendarAccount {
        id: "g-edge".into(),
        selected: Vec::new(),
        backend: CalendarBackend::Google {
            refresh_token: SecureBuffer::from_bytes(b"ref"),
            access: None,
        },
    }]);

    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Updated("g-edge".into())
    );
    assert_eq!(refresh_calls.load(Ordering::Acquire), 2);
    assert!(service.snapshot().valid);
    assert!(service.snapshot().events.is_empty());

    mode.store(1, Ordering::Release);
    service.refresh();
    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Failed("g-edge".into(), SyncFailure::Authentication)
    );

    mode.store(2, Ordering::Release);
    service.refresh();
    assert_eq!(
        drive_service_until_change(&mut service)?,
        CalendarChange::Updated("g-edge".into())
    );
    assert!(service.snapshot().events.is_empty());
    Ok(())
}

#[test]
fn ical_rrule_exdate_and_rescheduled_recurrence_id_edge_cases() -> TestResult {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:series-1\r\nSUMMARY:Daily Standup\r\nDTSTART:20240308T100000Z\r\nDTEND:20240308T103000Z\r\nRRULE:FREQ=DAILY;COUNT=4\r\nEXDATE:20240309T100000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:series-1\r\nRECURRENCE-ID:20240310T100000Z\r\nDTSTART:20240310T110000Z\r\nDTEND:20240310T114500Z\r\nSUMMARY:Moved Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let mut events = parse_ical_events(ics, WINDOW, &mut ParseControl::default())?;
    events.sort_by_key(|e| e.start);
    assert_eq!(events.len(), 3, "{events:?}");
    assert_eq!(events[0].title, "Daily Standup");
    assert_eq!(events[0].start, 1709892000);
    assert_eq!(events[1].title, "Moved Standup");
    assert_eq!(events[1].start, 1710068400);
    assert_eq!(events[1].end - events[1].start, 2700);
    assert_eq!(events[2].title, "Daily Standup");
    assert_eq!(events[2].start, 1710151200);
    Ok(())
}

#[test]
fn custom_vtimezone_and_pathological_rrules_and_vdir_fifo_safety() -> TestResult {
    let custom_tz_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Custom/Plus0530\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:tz-custom\r\nSUMMARY:Custom Zone\r\nDTSTART;TZID=Custom/Plus0530:20240308T100000\r\nDTEND;TZID=Custom/Plus0530:20240308T110000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let tz_events = parse_ical_events(custom_tz_ics, WINDOW, &mut ParseControl::default())?;
    assert_eq!(tz_events.len(), 1);
    assert_eq!(tz_events[0].start, 1709872200);
    assert_eq!(tz_events[0].end, 1709875800);

    let secondly_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:sec\r\nSUMMARY:Too Fast\r\nDTSTART:19700101T000000Z\r\nRRULE:FREQ=SECONDLY;BYMONTH=2;BYMONTHDAY=30\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let t0 = Instant::now();
    let sec_events = parse_ical_events(secondly_ics, WINDOW, &mut ParseControl::default())?;
    assert!(sec_events.is_empty());
    assert!(t0.elapsed() < Duration::from_millis(250));

    let zero_interval_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:zero\r\nDTSTART:20240308T100000Z\r\nRRULE:FREQ=DAILY;INTERVAL=0\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let zero_res = parse_ical_events(zero_interval_ics, WINDOW, &mut ParseControl::default());
    assert!(matches!(zero_res, Ok(_) | Err(ParseError::InvalidCalendar)));

    let impossible_minutely_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:imp\r\nDTSTART:19700101T000000Z\r\nRRULE:FREQ=MINUTELY;BYMONTH=2;BYMONTHDAY=30;COUNT=100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let t1 = Instant::now();
    let imp_res = parse_ical_events(
        impossible_minutely_ics,
        WINDOW,
        &mut ParseControl::default(),
    );
    assert_eq!(imp_res, Err(ParseError::WorkBudgetExceeded));
    assert!(t1.elapsed() < Duration::from_secs(2));

    let dir = tempfile::tempdir()?;
    let col = dir.path().join("fifo_cal");
    fs::create_dir(&col)?;
    let fifo_display = col.join("displayname");
    let c_display = std::ffi::CString::new(fifo_display.to_string_lossy().as_bytes())?;
    assert_eq!(unsafe { libc::mkfifo(c_display.as_ptr(), 0o600) }, 0);
    let fifo_ics = col.join("trap.ics");
    let c_ics = std::ffi::CString::new(fifo_ics.to_string_lossy().as_bytes())?;
    assert_eq!(unsafe { libc::mkfifo(c_ics.as_ptr(), 0o600) }, 0);
    fs::write(
        col.join("real.ics"),
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:ok\r\nDTSTART:20240308T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )?;
    let collections = kaze_calendar::vdir_reader::discover(dir.path(), 2)?;
    assert_eq!(collections.len(), 1);
    let mut rem = 100;
    let loaded = kaze_calendar::vdir_reader::load_events(&collections[0], WINDOW, &mut rem, None)?;
    assert_eq!(loaded.len(), 1);
    Ok(())
}

#[test]
fn ical_custom_vtimezone_exdate_and_cumulative_rrule_init_dos_budget() -> TestResult {
    let tz_exdate_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Custom/Plus0530\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:tz-exdate\r\nSUMMARY:Custom Recurring\r\nDTSTART;TZID=Custom/Plus0530:20240308T100000\r\nDTEND;TZID=Custom/Plus0530:20240308T110000\r\nRRULE:FREQ=DAILY;COUNT=3\r\nEXDATE;TZID=Custom/Plus0530:20240309T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let mut events = parse_ical_events(tz_exdate_ics, WINDOW, &mut ParseControl::default())?;
    events.sort_by_key(|e| e.start);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0].start, 1709872200);
    assert_eq!(events[1].start, 1710045000);

    let negative_rdate_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:neg-rdate\r\nSUMMARY:Period\r\nDTSTART:20240308T100000Z\r\nRDATE;VALUE=PERIOD:20240309T100000Z/-PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let rdate_events = parse_ical_events(negative_rdate_ics, WINDOW, &mut ParseControl::default())?;
    assert!(rdate_events.iter().all(|e| e.end >= e.start));

    let mut flood = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    for idx in 0..2000 {
        flood.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:f{idx}\r\nSUMMARY:Flood\r\nDTSTART:20200101T000000Z\r\nRRULE:FREQ=MINUTELY;BYMONTH=2;BYMONTHDAY=30;UNTIL=20240310T000000Z\r\nEND:VEVENT\r\n"
        ));
    }
    flood.push_str("END:VCALENDAR\r\n");
    let start = Instant::now();
    let res = parse_ical_events(&flood, WINDOW, &mut ParseControl::default());
    assert_eq!(res, Err(ParseError::WorkBudgetExceeded));
    assert!(start.elapsed() < Duration::from_secs(2));
    Ok(())
}
