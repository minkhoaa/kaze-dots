use calloop::channel::Sender as CalloopSender;
use futures_util::{stream, StreamExt};
use kaze_core::crypto::{
    default_master_key_path, load_or_create_keyfile, EncryptedRecordStore, MasterKey,
};
use kaze_core::layout::xdg_state_home;
use kaze_core::{CalendarConfig, CalendarEvent, CalendarSourceStatus, CalendarState, SystemEvent};
use std::collections::HashSet;
use std::fs;
use std::future::pending;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep_until, Instant};

#[derive(Debug, Clone)]
pub enum CalendarCmd {
    Configure {
        cfg: Box<CalendarConfig>,
        offline_mode: bool,
    },
    SyncNow,
    LocalChanged,
}

pub type ReminderKey = (String, String, u64); // source, UID/instance, fire time

#[derive(Debug, Clone)]
pub struct ReminderTarget {
    pub key: ReminderKey,
    pub fire_epoch_secs: u64,
    pub start_epoch_secs: i64,
    pub title: String,
}

pub fn default_calendar_cache_path() -> Result<PathBuf, String> {
    Ok(xdg_state_home()?.join("kaze").join("calendar.enc"))
}

pub fn load_cached_calendar(path: &Path, key: &MasterKey) -> Option<CalendarState> {
    let (records, _) = EncryptedRecordStore::load_records(path, key);
    let first = records.first()?;
    serde_json::from_slice(first).ok()
}

pub fn save_cached_calendar(path: &Path, key: &MasterKey, state: &CalendarState) {
    if let Ok(bytes) = serde_json::to_vec(state) {
        let _ = EncryptedRecordStore::save_records(path, key, &[bytes.as_slice()]);
    }
}

/// Computes the earliest upcoming reminder timestamp so `daemon.rs` schedules ONE single `calloop` timer.
pub fn next_reminder_fire(
    state: &CalendarState,
    now_epoch_secs: u64,
    default_lead_mins: u32,
    fired: &HashSet<ReminderKey>,
) -> Option<ReminderTarget> {
    state
        .events
        .iter()
        .filter_map(|event| {
            let lead_mins = event.reminder_mins.unwrap_or(default_lead_mins);
            let fire_at = event.alarm_epoch_secs.unwrap_or_else(|| {
                event
                    .start_epoch_secs
                    .saturating_sub(i64::from(lead_mins) * 60)
            });
            let fire_epoch_secs = u64::try_from(fire_at).ok()?;
            if fire_epoch_secs.saturating_add(30) < now_epoch_secs
                || (event.alarm_epoch_secs.is_none()
                    && event.start_epoch_secs < now_epoch_secs as i64)
            {
                return None;
            }
            let key = (event.source_id.clone(), event.uid.clone(), fire_epoch_secs);
            (!fired.contains(&key)).then(|| ReminderTarget {
                key,
                fire_epoch_secs,
                start_epoch_secs: event.start_epoch_secs,
                title: event.title.clone(),
            })
        })
        .min_by_key(|target| target.fire_epoch_secs)
}

/// Pure-Rust RFC 5545 `.ics` parser handling `VEVENT`, `UID`, `SUMMARY`, `LOCATION`,
/// `DTSTART`, `DTEND`, basic `RRULE` (`DAILY`/`WEEKLY`/`MONTHLY` + `COUNT`/`UNTIL`),
/// and the earliest display `VALARM` per event (relative durations or UTC timestamps).
pub fn parse_ics_events(raw: &str, source_id: &str, default_lead_mins: u32) -> Vec<CalendarEvent> {
    let mut unfolded: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").lines() {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = unfolded.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        unfolded.push(line.to_string());
    }

    let mut out = Vec::new();
    let mut in_event = false;
    let mut in_alarm = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut location = String::new();
    let mut dtstart: Option<(i64, bool)> = None;
    let mut dtend: Option<(i64, bool)> = None;
    let mut rrule = String::new();
    let mut alarms = Vec::new();
    let mut alarm_trigger = None;
    let mut display_alarm = true;

    for line in unfolded {
        let t = line.trim();
        if t.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            in_alarm = false;
            uid.clear();
            summary.clear();
            location.clear();
            dtstart = None;
            dtend = None;
            rrule.clear();
            alarms.clear();
            continue;
        }
        if t.eq_ignore_ascii_case("END:VEVENT") {
            if in_event {
                if let Some((start_secs, all_day)) = dtstart {
                    let end_secs = dtend.map_or(start_secs + 3600, |(e, _)| e);
                    let dur = (end_secs - start_secs).max(0);
                    let mut instances = expand_rrule(start_secs, &rrule);
                    if instances.is_empty() {
                        instances.push(start_secs);
                    }
                    for (idx, inst_start) in instances.into_iter().enumerate() {
                        let inst_uid = if idx == 0 {
                            uid.clone()
                        } else {
                            format!("{uid}#{idx}")
                        };
                        let alarm_epoch_secs =
                            alarms
                                .iter()
                                .filter_map(|trigger| match trigger {
                                    Alarm::Absolute(epoch) if idx == 0 => Some(*epoch),
                                    Alarm::Absolute(_) => None,
                                    Alarm::Relative(secs, to_end) => Some(
                                        inst_start
                                            .saturating_add(*secs)
                                            .saturating_add(if *to_end { dur } else { 0 }),
                                    ),
                                })
                                .min();
                        let reminder_mins = alarm_epoch_secs
                            .map(|alarm| {
                                u32::try_from((inst_start.saturating_sub(alarm).max(0)) / 60)
                                    .unwrap_or(u32::MAX)
                            })
                            .unwrap_or(default_lead_mins);
                        out.push(CalendarEvent {
                            uid: if inst_uid.is_empty() {
                                format!("{source_id}:{inst_start}")
                            } else {
                                inst_uid
                            },
                            source_id: source_id.to_string(),
                            title: if summary.is_empty() {
                                "(Untitled)".to_string()
                            } else {
                                summary.clone()
                            },
                            location: location.clone(),
                            start_epoch_secs: inst_start,
                            end_epoch_secs: inst_start + dur,
                            all_day,
                            reminder_mins: Some(reminder_mins),
                            alarm_epoch_secs,
                        });
                    }
                }
            }
            in_event = false;
            in_alarm = false;
            continue;
        }
        if !in_event {
            continue;
        }
        if t.eq_ignore_ascii_case("BEGIN:VALARM") {
            in_alarm = true;
            alarm_trigger = None;
            display_alarm = true; // Keep accepting older feeds that omit ACTION.
            continue;
        }
        if t.eq_ignore_ascii_case("END:VALARM") && in_alarm {
            if display_alarm {
                alarms.extend(alarm_trigger.take());
            }
            in_alarm = false;
            continue;
        }
        let Some((lhs, val)) = t.split_once(':') else {
            continue;
        };
        let prop_name = lhs.split(';').next().unwrap_or(lhs).to_ascii_uppercase();
        if in_alarm {
            match prop_name.as_str() {
                "ACTION" => display_alarm = val.trim().eq_ignore_ascii_case("DISPLAY"),
                "TRIGGER" => alarm_trigger = parse_trigger(lhs, val),
                _ => {}
            }
            continue;
        }
        match prop_name.as_str() {
            "UID" => uid = val.trim().to_string(),
            "SUMMARY" => summary = unescape_ics_text(val.trim()),
            "LOCATION" => location = unescape_ics_text(val.trim()),
            "DTSTART" => dtstart = parse_ics_datetime(val.trim()),
            "DTEND" => dtend = parse_ics_datetime(val.trim()),
            "RRULE" => rrule = val.trim().to_string(),
            _ => {}
        }
    }
    out
}

fn unescape_ics_text(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

enum Alarm {
    Absolute(i64),
    Relative(i64, bool),
}

fn parse_trigger(property: &str, raw: &str) -> Option<Alarm> {
    let start = raw.trim().to_ascii_uppercase();
    if start.ends_with('Z') {
        return parse_ics_datetime(&start).map(|(epoch, _)| Alarm::Absolute(epoch));
    }
    let sign = if start.starts_with('-') { -1 } else { 1 };
    let mut rest = start.trim_start_matches(['-', '+']).strip_prefix('P')?;
    let mut time = false;
    let mut has_component = false;
    let mut seconds = 0i64;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('T').filter(|_| !time) {
            time = true;
            rest = after;
            continue;
        }
        let end = rest.find(|c: char| !c.is_ascii_digit())?;
        let count = rest[..end].parse::<i64>().ok()?;
        let multiplier = match (time, rest.as_bytes()[end]) {
            (false, b'W') => 604800,
            (false, b'D') => 86400,
            (true, b'H') => 3600,
            (true, b'M') => 60,
            (true, b'S') => 1,
            _ => return None,
        };
        seconds = seconds.checked_add(count.checked_mul(multiplier)?)?;
        has_component = true;
        rest = &rest[end + 1..];
    }
    let to_end = property
        .split(';')
        .any(|param| param.eq_ignore_ascii_case("RELATED=END"));
    has_component.then_some(Alarm::Relative(sign * seconds, to_end))
}

fn parse_ics_datetime(raw: &str) -> Option<(i64, bool)> {
    // shortcut: date-times without Z are treated as UTC; add TZID support with VTIMEZONE parsing.
    let clean = raw.trim().trim_end_matches('Z');
    if clean.len() == 8 && clean.chars().all(|c| c.is_ascii_digit()) {
        let y: i32 = clean[0..4].parse().ok()?;
        let m: u32 = clean[4..6].parse().ok()?;
        let d: u32 = clean[6..8].parse().ok()?;
        return ((1..=12).contains(&m) && (1..=31).contains(&d))
            .then(|| (civil_to_epoch(y, m, d, 0, 0, 0), true));
    }
    if clean.len() == 15 && clean.is_ascii() && clean.as_bytes()[8] == b'T' {
        let y: i32 = clean[0..4].parse().ok()?;
        let m: u32 = clean[4..6].parse().ok()?;
        let d: u32 = clean[6..8].parse().ok()?;
        let hh: u32 = clean[9..11].parse().ok()?;
        let mm: u32 = clean[11..13].parse().ok()?;
        let ss: u32 = clean[13..15].parse().ok()?;
        return ((1..=12).contains(&m) && (1..=31).contains(&d) && hh < 24 && mm < 60 && ss <= 60)
            .then(|| (civil_to_epoch(y, m, d, hh, mm, ss), false));
    }
    None
}

/// Converts proleptic Gregorian UTC civil timestamp to Unix epoch seconds cleanly in pure Rust.
fn civil_to_epoch(year: i32, month: u32, day: u32, hh: u32, mm: u32, ss: u32) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + i64::from(hh) * 3600 + i64::from(mm) * 60 + i64::from(ss)
}

fn expand_rrule(start_secs: i64, rrule: &str) -> Vec<i64> {
    if rrule.trim().is_empty() {
        return vec![start_secs];
    }
    let mut freq = "";
    let mut count: usize = 8;
    let mut until: Option<i64> = None;
    for part in rrule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => freq = v.trim(),
                "COUNT" => count = v.trim().parse::<usize>().unwrap_or(8).clamp(1, 32),
                "UNTIL" => until = parse_ics_datetime(v.trim()).map(|(t, _)| t),
                _ => {}
            }
        }
    }
    let step_secs: i64 = match freq.to_ascii_uppercase().as_str() {
        "DAILY" => 86_400,
        "WEEKLY" => 7 * 86_400,
        "MONTHLY" => 30 * 86_400,
        _ => return vec![start_secs],
    };
    let mut out = Vec::new();
    for i in 0..count {
        let ts = start_secs + (i as i64) * step_secs;
        if until.is_some_and(|u| ts > u) {
            break;
        }
        out.push(ts);
    }
    out
}

pub fn load_vdir_events(
    dir: &Path,
    source_id: &str,
    lead_mins: u32,
) -> Result<Vec<CalendarEvent>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("vdir read error: {e}"))?;
    let mut events = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("ics") {
            if let Ok(raw) = fs::read_to_string(&p) {
                events.extend(parse_ics_events(&raw, source_id, lead_mins));
            }
        }
    }
    Ok(events)
}

fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn vdir_path(raw: &str) -> PathBuf {
    raw.strip_prefix("~/")
        .and_then(|relative| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(relative))
        })
        .unwrap_or_else(|| PathBuf::from(raw))
}

fn local_calendar(cfg: &CalendarConfig) -> CalendarState {
    let mut state = CalendarState::default();
    for (idx, vdir) in cfg.vdir_paths.iter().enumerate() {
        let id = format!("vdir:{idx}");
        let result = load_vdir_events(&vdir_path(vdir), &id, cfg.reminder_lead_mins);
        let error = match result {
            Ok(events) => {
                state.events.extend(events);
                None
            }
            Err(err) => Some(err),
        };
        state.sources.push(CalendarSourceStatus {
            id,
            name: vdir.clone(),
            kind: "vdir".into(),
            ok: error.is_none(),
            last_sync_epoch_secs: epoch_secs(),
            error,
        });
    }
    state
}

fn publish_calendar(
    remote: &CalendarState,
    local: &CalendarState,
    updates: &CalloopSender<SystemEvent>,
) {
    let mut state = remote.clone();
    state.sources.extend(local.sources.iter().cloned());
    state.events.extend(local.events.iter().cloned());
    state.events.sort_by_key(|ev| ev.start_epoch_secs);
    let _ = updates.send(SystemEvent::CalendarUpdated(state));
}

async fn sync_remote_sources(
    cfg: CalendarConfig,
    session_bus: Option<zbus::Connection>,
    mut local: watch::Receiver<CalendarState>,
    cached: CalendarState,
    updates: CalloopSender<SystemEvent>,
) -> CalendarState {
    let mut state = CalendarState::default();
    let mut remote = Vec::new();

    for (kind, urls) in [("ics", &cfg.ics_urls), ("caldav", &cfg.caldav_urls)] {
        for (idx, url) in urls.iter().enumerate() {
            let id = format!("{kind}:{idx}");
            let previous = cached
                .sources
                .iter()
                .find(|source| source.kind == kind && source.name == *url);
            if let Some(previous) = previous {
                state.events.extend(
                    cached
                        .events
                        .iter()
                        .filter(|ev| ev.source_id == previous.id)
                        .cloned()
                        .map(|mut ev| {
                            ev.source_id.clone_from(&id);
                            ev
                        }),
                );
            }
            remote.push((state.sources.len(), kind == "caldav", url.clone()));
            state.sources.push(CalendarSourceStatus {
                id,
                name: url.clone(),
                kind: kind.into(),
                ok: false,
                last_sync_epoch_secs: previous.map_or(0, |old| old.last_sync_epoch_secs),
                error: Some("syncing".into()),
            });
        }
    }
    // Local events and reminders do not wait for a network source (even a hung one).
    publish_calendar(&state, &local.borrow_and_update(), &updates);

    // Start one bounded request per configured source; a slow source never occupies another's slot.
    let concurrency = remote.len().max(1);
    let mut requests = stream::iter(remote)
        .map(|(index, caldav, url): (usize, bool, String)| {
            let cfg = &cfg;
            let bus = session_bus.as_ref();
            async move {
                let token = if caldav && !cfg.google_oauth_client_id.trim().is_empty() {
                    tokio::time::timeout(
                        Duration::from_secs(2),
                        crate::dbus_secrets::read_named_secret(bus, "kaze-google-oauth-token"),
                    )
                    .await
                    .ok()
                    .flatten()
                } else {
                    None
                };
                (
                    index,
                    fetch_calendar_source(
                        &url,
                        cfg,
                        caldav,
                        token.as_ref().map(|secret| secret.as_str()),
                        caldav,
                    )
                    .await,
                )
            }
        })
        .buffer_unordered(concurrency);
    loop {
        let next = tokio::select! {
            result = requests.next() => result,
            changed = local.changed() => {
                if changed.is_err() { break; }
                publish_calendar(&state, &local.borrow_and_update(), &updates);
                continue;
            }
        };
        let Some((index, result)) = next else {
            break;
        };
        let source = &mut state.sources[index];
        let result =
            result.and_then(|body| parse_calendar_response(&body, source, cfg.reminder_lead_mins));
        source.last_sync_epoch_secs = epoch_secs();
        source.ok = result.is_ok();
        source.error = match result {
            Ok(events) => {
                state.events.retain(|ev| ev.source_id != source.id);
                state.events.extend(events);
                None
            }
            Err(err) => Some(err),
        };
        publish_calendar(&state, &local.borrow_and_update(), &updates);
    }
    state
}

const CALDAV_QUERY: &str = r#"<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
<D:prop><C:calendar-data/></D:prop><C:filter><C:comp-filter name="VCALENDAR">
<C:comp-filter name="VEVENT"/></C:comp-filter></C:filter></C:calendar-query>"#;

fn caldav_ca_bundle() -> Option<PathBuf> {
    ["CURL_CA_BUNDLE", "SSL_CERT_FILE"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|path| !path.is_empty()))
        .map(|path| vdir_path(&path))
}

async fn fetch_calendar_source(
    url: &str,
    cfg: &CalendarConfig,
    caldav: bool,
    bearer: Option<&str>,
    report: bool,
) -> Result<String, String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-q",
        "-fsS",
        "--proto",
        "=https,http",
        "--max-time",
        "12",
        "--max-filesize",
        "4194304",
        "--globoff",
    ]);
    // Loopback feeds are local even in sessions that export an HTTP proxy.
    let mut no_proxy = std::env::var("no_proxy")
        .or_else(|_| std::env::var("NO_PROXY"))
        .unwrap_or_default();
    if no_proxy.trim() != "*" {
        if !no_proxy.is_empty() {
            no_proxy.push(',');
        }
        no_proxy.push_str("localhost,127.0.0.1,::1");
    }
    cmd.args(["--noproxy", &no_proxy]);
    if report {
        cmd.args([
            "-X",
            "REPORT",
            "-H",
            "Depth: 1",
            "-H",
            "Content-Type: application/xml; charset=utf-8",
            "--data-binary",
            CALDAV_QUERY,
        ]);
    }
    let mut client_auth = false;
    if url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        let ca = cfg
            .ca_cert
            .as_deref()
            .map(vdir_path)
            // Some curl TLS backends do not honor OpenSSL's SSL_CERT_FILE.
            .or_else(|| caldav.then(caldav_ca_bundle).flatten());
        if let Some(ca) = ca {
            cmd.arg("--cacert").arg(ca);
        }
        let pair = match (&cfg.client_cert, &cfg.client_key) {
            (Some(cert), Some(key)) => Some((cert, key)),
            (None, None)
                if caldav
                    && !cfg.caldav_client_cert.is_empty()
                    && !cfg.caldav_client_key.is_empty() =>
            {
                Some((&cfg.caldav_client_cert, &cfg.caldav_client_key))
            }
            _ => None,
        };
        if let Some((cert, key)) = pair {
            cmd.arg("--cert").arg(vdir_path(cert));
            cmd.arg("--key").arg(vdir_path(key));
            client_auth = true;
        }
    }
    // Don't present a client identity to another host via an ICS redirect.
    if !caldav && !client_auth {
        cmd.arg("--location");
    }
    if let Some(token) = bearer {
        if token.is_empty() || token.len() > 8192 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("invalid calendar OAuth bearer token".into());
        }
        // curl reads the private header from stdin, not the process command line.
        cmd.args(["--header", "@-"]).stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd
        .args(["--write-out", "\n%{http_code}", "--", url])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("curl error: {e}"))?;
    if let Some(token) = bearer {
        let mut input = child.stdin.take().ok_or("missing curl header pipe")?;
        input
            .write_all(format!("Authorization: Bearer {token}\n").as_bytes())
            .await
            .map_err(|e| format!("write calendar OAuth header: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("curl error: {e}"))?;
    let output = String::from_utf8(out.stdout).map_err(|_| "calendar response is not UTF-8")?;
    let (body, status) = output.rsplit_once('\n').unwrap_or(("", "000"));
    if report && matches!(status, "404" | "405" | "501") {
        // Existing configurations may point to an exported ICS feed, not a collection.
        return Box::pin(fetch_calendar_source(url, cfg, caldav, bearer, false)).await;
    }
    if !out.status.success() || !status.starts_with('2') {
        if out.status.code() == Some(60) {
            return Err(
                "Calendar server TLS verification failed; check its hostname and trusted CA".into(),
            );
        }
        return Err(format!(
            "calendar sync failed (HTTP {status}, {})",
            out.status
        ));
    }
    Ok(body.to_owned())
}

fn parse_calendar_response(
    raw: &str,
    source: &CalendarSourceStatus,
    lead: u32,
) -> Result<Vec<CalendarEvent>, String> {
    let raw = raw.trim_start_matches('\u{feff}').trim();
    if raw
        .lines()
        .next()
        .is_some_and(|line| line.trim().eq_ignore_ascii_case("BEGIN:VCALENDAR"))
        && raw
            .lines()
            .next_back()
            .is_some_and(|line| line.trim().eq_ignore_ascii_case("END:VCALENDAR"))
    {
        return Ok(parse_ics_events(raw, &source.id, lead));
    }
    // A successful empty REPORT has no calendar-data properties (possibly a self-closing body).
    if source.kind == "caldav" {
        if let Some(body) = xml_elements(raw, "multistatus").next() {
            return Ok(xml_elements(body, "calendar-data")
                .flat_map(|text| {
                    let text = text.trim();
                    let ics = text
                        .strip_prefix("<![CDATA[")
                        .and_then(|body| body.strip_suffix("]]>"))
                        .map_or_else(|| decode_xml(text), str::to_owned);
                    parse_ics_events(&ics, &source.id, lead)
                })
                .collect());
        }
    }
    Err("calendar response has no VCALENDAR or CalDAV multistatus".into())
}

// shortcut: extract CalDAV response properties only; use a full parser if adding XML discovery.
fn xml_elements<'a>(mut xml: &'a str, local: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::from_fn(move || loop {
        let (_, mark) = xml.split_once('<')?;
        let (tag, body) = mark.split_once('>')?;
        xml = body;
        let qname = tag
            .split_ascii_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        if qname.rsplit(':').next() == Some(local) {
            if tag.ends_with('/') {
                return Some("");
            }
            let (text, tail) = body.split_once(&format!("</{qname}>"))?;
            xml = tail;
            return Some(text);
        }
    })
}

fn decode_xml(mut text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    while let Some((head, tail)) = text.split_once('&') {
        decoded.push_str(head);
        if let Some(end) = tail.bytes().take(12).position(|byte| byte == b';') {
            let (entity, rest) = (&tail[..end], &tail[end + 1..]);
            let value = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix('#')
                    .and_then(|code| {
                        code.strip_prefix('x').map_or_else(
                            || code.parse().ok(),
                            |hex| u32::from_str_radix(hex, 16).ok(),
                        )
                    })
                    .and_then(char::from_u32),
            };
            if let Some(value) = value {
                decoded.push(value);
                text = rest;
                continue;
            }
        }
        decoded.push('&');
        text = tail;
    }
    decoded.push_str(text);
    decoded
}

pub async fn run_calendar_task(
    event_tx: CalloopSender<SystemEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<CalendarCmd>,
    cache_path: Option<PathBuf>,
    session_bus: Option<zbus::Connection>,
) {
    let mut cfg = CalendarConfig::default();
    let mut offline_mode = true;
    let mut master_key = None;
    let mut cached = CalendarState::default();
    let mut sync = None;
    let (local, local_changes) = watch::channel(CalendarState::default());
    let empty = CalendarState::default();
    let mut sync_at: Option<Instant> = None;

    loop {
        let command = tokio::select! {
            biased;
            cmd = cmd_rx.recv() => cmd,
            _ = async {
                if let Some(at) = sync_at { sleep_until(at).await } else { pending().await }
            } => Some(CalendarCmd::SyncNow),
            state = async {
                if let Some(job) = &mut sync { job.await } else { pending().await }
            } => {
                sync = None;
                cached = state;
                if let (Some(path), Some(key)) = (cache_path.as_deref(), master_key.as_ref()) {
                    save_cached_calendar(path, key, &cached);
                }
                if !offline_mode && !(cfg.ics_urls.is_empty() && cfg.caldav_urls.is_empty()) {
                    let interval = Duration::from_secs(cfg.sync_interval_mins.clamp(5, 525600) * 60);
                    sync_at = Some(Instant::now() + interval);
                }
                continue;
            }
        };
        match command {
            None => break,
            Some(CalendarCmd::Configure {
                cfg: next,
                offline_mode: offline,
            }) => {
                if cfg == *next && offline_mode == offline {
                    continue;
                }
                cfg = *next;
                offline_mode = offline;
                if cfg.enabled && !offline_mode && master_key.is_none() {
                    master_key = cache_path.as_ref().and_then(|_| {
                        load_or_create_keyfile(&default_master_key_path().ok()?).ok()
                    });
                    if let (Some(path), Some(key)) = (cache_path.as_deref(), master_key.as_ref()) {
                        cached = load_cached_calendar(path, key).unwrap_or_default();
                    }
                }
            }
            Some(CalendarCmd::LocalChanged | CalendarCmd::SyncNow) if !cfg.enabled => continue,
            Some(CalendarCmd::LocalChanged) => {
                local.send_replace(local_calendar(&cfg));
                if sync.is_none() {
                    publish_calendar(
                        if offline_mode || (cfg.ics_urls.is_empty() && cfg.caldav_urls.is_empty()) {
                            &empty
                        } else {
                            &cached
                        },
                        &local.borrow(),
                        &event_tx,
                    );
                }
                continue;
            }
            Some(CalendarCmd::SyncNow) if sync.is_some() => {
                // A reload/open immediately after Configure must not cancel in-flight fetches.
                local.send_replace(local_calendar(&cfg));
                continue;
            }
            Some(CalendarCmd::SyncNow) => {}
        }
        sync_at = None;
        // Drop the old future (and any curl children) before refreshing local files.
        sync = None;
        if !cfg.enabled {
            let _ = event_tx.send(SystemEvent::CalendarUpdated(CalendarState::default()));
            continue;
        }
        local.send_replace(local_calendar(&cfg));
        if offline_mode || (cfg.ics_urls.is_empty() && cfg.caldav_urls.is_empty()) {
            publish_calendar(&empty, &local.borrow(), &event_tx);
            continue;
        }
        sync = Some(Box::pin(sync_remote_sources(
            cfg.clone(),
            session_bus.clone(),
            local_changes.clone(),
            cached.clone(),
            event_tx.clone(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hung_tls_sources_cannot_delay_later_ics_and_caldav_requests() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
        use tokio::net::TcpListener;

        let tls = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("private TLS socket");
        let http = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("private HTTP socket");
        let http_url = format!("http://{}", http.local_addr().expect("HTTP address"));
        let tls_url = format!("https://{}", tls.local_addr().expect("TLS address"));
        let mut cfg = CalendarConfig {
            enabled: true,
            ..Default::default()
        };
        cfg.ics_urls
            .extend((0..4).map(|i| format!("{tls_url}/never-{i}")));
        cfg.ics_urls.push(format!("{http_url}/events.ics"));
        cfg.caldav_urls.push(format!("{http_url}/calendar"));
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:ok\nSUMMARY:Appointment\nDTSTART:20300608T101500Z\nEND:VEVENT\nEND:VCALENDAR\n";
        let server = async {
            let mut stalled = Vec::new();
            for _ in 0..4 {
                stalled.push(tls.accept().await.expect("TLS client connects").0);
            }
            for _ in 0..2 {
                let (socket, _) = http
                    .accept()
                    .await
                    .expect("valid client connects before TLS finishes");
                let mut socket = BufReader::new(socket);
                let mut line = String::new();
                socket.read_line(&mut line).await.expect("request line");
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    if socket.read_line(&mut header).await.expect("header") == 0 || header == "\r\n"
                    {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().expect("content length");
                        }
                    }
                }
                socket
                    .read_exact(&mut vec![0; length])
                    .await
                    .expect("request body");
                let (status, body) = if line.starts_with("GET /events.ics ") {
                    ("200 OK", ics.to_owned())
                } else {
                    assert!(line.starts_with("REPORT /calendar "), "{line}");
                    ("207 Multi-Status", format!("<d:multistatus><c:calendar-data><![CDATA[{ics}]]></c:calendar-data></d:multistatus>"))
                };
                socket.get_mut().write_all(format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()
                ).as_bytes()).await.expect("valid HTTP response");
            }
            drop(stalled); // Only now do the first four requests fail.
        };
        let (_local, changes) = watch::channel(CalendarState::default());
        let (tx, _rx) = calloop::channel::channel();
        let sync = sync_remote_sources(cfg, None, changes, CalendarState::default(), tx);
        let (state, ()) =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(sync, server) })
                .await
                .expect("valid sources do not wait for stalled TLS handshakes");
        assert!(state.sources[..4].iter().all(|source| !source.ok));
        assert!(
            state.sources[4..].iter().all(|source| source.ok),
            "{:?}",
            state.sources
        );
        assert_eq!(state.events.len(), 2);
    }

    #[tokio::test]
    async fn remote_sources_publish_independent_results_and_offline_uses_local_vdir() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("private HTTP socket");
        let base = format!("http://{}", listener.local_addr().expect("local address"));
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:item\r\nSUMMARY:Appointment\r\nDTSTART:20300608T101500Z\r\nBEGIN:VALARM\r\nTRIGGER:-PT14S\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let server = std::thread::spawn(move || {
            let (mut left, _) = listener.accept().expect("first request");
            let (mut right, _) = listener.accept().expect("second request");
            let mut requests = Vec::new();
            for socket in [&mut left, &mut right] {
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .expect("bounded read");
                let mut request = [0; 1024];
                let n = socket.read(&mut request).expect("HTTP request");
                let request = String::from_utf8_lossy(&request[..n]);
                requests.push(request.lines().next().unwrap_or_default().to_owned());
            }
            for (request, socket) in requests.iter().zip([&mut left, &mut right]) {
                if request.starts_with("GET /events ") {
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ics}",
                        ics.len()
                    )
                    .expect("valid ICS response");
                } else {
                    assert!(request.starts_with("REPORT /calendar "));
                    socket.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").expect("failed CalDAV response");
                }
            }
        });
        let cfg = CalendarConfig {
            enabled: true,
            ics_urls: vec![format!("{base}/events")],
            caldav_urls: vec![format!("{base}/calendar")],
            ..Default::default()
        };
        let (_local, changes) = watch::channel(CalendarState::default());
        let (tx, _) = calloop::channel::channel();
        let state = tokio::time::timeout(
            Duration::from_secs(5),
            sync_remote_sources(cfg, None, changes, CalendarState::default(), tx),
        )
        .await
        .expect("both sources finished");
        server.join().expect("HTTP server exits");
        assert!(state.sources[0].ok);
        assert!(!state.sources[1].ok);
        assert_eq!(state.events[0].title, "Appointment");

        let dir = std::env::temp_dir().join(format!("kaze-cal-vdir-{}", std::process::id()));
        fs::create_dir(&dir).expect("private vdir");
        fs::write(dir.join("event.ics"), ics).expect("local ICS");
        let offline_probe = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("private offline probe");
        let probe_url = format!(
            "http://{}/never",
            offline_probe.local_addr().expect("probe address")
        );
        let cfg = CalendarConfig {
            enabled: true,
            vdir_paths: vec![dir.display().to_string()],
            ics_urls: vec![probe_url.clone()],
            caldav_urls: vec![probe_url],
            ..Default::default()
        };
        let local = local_calendar(&cfg);
        assert!(local.sources[0].ok);
        assert_eq!(
            local.events[0].alarm_epoch_secs,
            Some(local.events[0].start_epoch_secs - 14)
        );
        let (tx, rx) = calloop::channel::channel();
        let (cmd, commands) = mpsc::unbounded_channel();
        cmd.send(CalendarCmd::Configure {
            cfg: Box::new(cfg.clone()),
            offline_mode: true,
        })
        .expect("startup");
        cmd.send(CalendarCmd::SyncNow).expect("manual refresh");
        cmd.send(CalendarCmd::LocalChanged).expect("vdir watch");
        cmd.send(CalendarCmd::Configure {
            cfg: Box::new(CalendarConfig {
                sync_interval_mins: 10,
                ..cfg
            }),
            offline_mode: true,
        })
        .expect("reload");
        let task = tokio::spawn(run_calendar_task(tx, commands, None, None));
        assert!(
            tokio::time::timeout(Duration::from_millis(50), offline_probe.accept())
                .await
                .is_err()
        );
        drop(cmd);
        task.await.expect("offline task exits");
        for _ in 0..4 {
            let SystemEvent::CalendarUpdated(displayed) =
                rx.try_recv().expect("published offline agenda")
            else {
                panic!("expected calendar update");
            };
            assert_eq!(displayed.sources.len(), 1);
            assert_eq!(displayed.events.len(), 1);
            assert!(displayed.events[0].source_id.starts_with("vdir:"));
        }
        fs::remove_dir_all(&dir).expect("clean vdir");
    }

    #[tokio::test]
    async fn caldav_fetch_authenticates_both_peers_with_a_private_ca() {
        use tokio::io::{AsyncBufReadExt, BufReader};

        let Ok(openssl) = std::process::Command::new("openssl")
            .arg("version")
            .output()
        else {
            return; // The product only requires curl; openssl is a test fixture.
        };
        assert!(openssl.status.success());
        let dir = std::env::temp_dir().join(format!("kaze-caldav-mtls-{}", std::process::id()));
        fs::create_dir(&dir).expect("private TLS fixture");
        let pem = dir.join("cert.pem");
        let key = dir.join("key.pem");
        let result = std::process::Command::new("openssl")
            .current_dir(&dir)
            .args([
                "req",
                "-x509",
                "-newkey",
                "ec",
                "-pkeyopt",
                "ec_paramgen_curve:prime256v1",
                "-nodes",
                "-subj",
                "/CN=localhost",
                "-addext",
                "subjectAltName=IP:127.0.0.1",
                "-days",
                "1",
                "-out",
                "cert.pem",
                "-keyout",
                "key.pem",
            ])
            .output()
            .expect("generate fixture certificate");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let ics = "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n";
        fs::write(
            dir.join("calendar.ics"),
            format!(
                "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{ics}",
                ics.len()
            ),
        )
        .expect("write export");
        let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("free port");
        let address = probe.local_addr().expect("listener address");
        drop(probe);
        let mut tls = Command::new("openssl")
            .kill_on_drop(true)
            .current_dir(&dir)
            .args([
                "s_server",
                "-accept",
                &address.to_string(),
                "-cert",
                "cert.pem",
                "-key",
                "key.pem",
                "-CAfile",
                "cert.pem",
                "-Verify",
                "1",
                "-verify_return_error",
                "-HTTP",
                "-naccept",
                "2",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start local TLS fixture");
        let mut lines = BufReader::new(tls.stdout.take().expect("TLS stdout")).lines();
        let body = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let line = lines
                    .next_line()
                    .await
                    .expect("TLS readiness")
                    .expect("server still running");
                if line == "ACCEPT" {
                    break;
                }
            }
            let url = format!("https://{address}/calendar.ics");
            let untrusted =
                fetch_calendar_source(&url, &CalendarConfig::default(), false, None, false).await;
            assert_eq!(
                untrusted.expect_err("self-signed endpoint must not be trusted"),
                "Calendar server TLS verification failed; check its hostname and trusted CA"
            );
            let cfg = CalendarConfig {
                ca_cert: Some(pem.display().to_string()),
                client_cert: Some(pem.display().to_string()),
                client_key: Some(key.display().to_string()),
                ..Default::default()
            };
            // Test the ICS export path with mTLS; REPORT dispatch is covered by the HTTP fixture.
            fetch_calendar_source(&url, &cfg, false, None, false).await
        })
        .await
        .expect("bounded TLS fixture");
        let _ = tls.kill().await;
        fs::remove_dir_all(&dir).expect("clean TLS fixture");
        assert_eq!(body.expect("verified server and client certificates"), ics);
    }

    #[test]
    fn parses_caldav_multistatus_and_second_precision_alarm() {
        let raw = "<d:multistatus xmlns:d='DAV:' xmlns:c='urn:ietf:params:xml:ns:caldav'>\n\
                   <d:response><d:propstat><d:prop><c:calendar-data>BEGIN:VCALENDAR\n\
                   BEGIN:VEVENT\nUID:meeting\nSUMMARY:Design &amp; review&#33;\nDTSTART:20300608T101500Z\n\
                   BEGIN:VALARM\nTRIGGER:-PT23S\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n\
                   </c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>";
        let source = CalendarSourceStatus {
            id: "caldav:1".into(),
            kind: "caldav".into(),
            ..Default::default()
        };
        let events = parse_calendar_response(raw, &source, 15).expect("multistatus");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Design & review!");
        let fire = (events[0].start_epoch_secs - 23) as u64;
        let mut other = events[0].clone();
        other.source_id = "local:0".into();
        other.alarm_epoch_secs = Some((fire + 1) as i64);
        let state = CalendarState {
            events: vec![events[0].clone(), other],
            sources: vec![],
        };
        let first = next_reminder_fire(&state, fire - 1, 15, &HashSet::new()).expect("alarm");
        assert_eq!(first.fire_epoch_secs, fire);
        let fired = HashSet::from([first.key]);
        let next = next_reminder_fire(&state, fire, 15, &fired).expect("next alarm");
        assert_eq!(next.fire_epoch_secs, fire + 1);
        assert_ne!(next.key.0, "caldav:1");
        assert!(parse_calendar_response("<html>Unavailable</html>", &source, 15).is_err());
    }

    #[test]
    fn parses_ics_rrule_valarm_and_offline_cache_roundtrip() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:standup-1
SUMMARY:Daily Standup
LOCATION:Room 101
DTSTART:20261128T090000Z
DTEND:20261128T093000Z
RRULE:FREQ=DAILY;COUNT=3
BEGIN:VALARM
TRIGGER:-PT10M
END:VALARM
END:VEVENT
END:VCALENDAR";

        let events = parse_ics_events(ics, "local:0", 15);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].title, "Daily Standup");
        assert_eq!(events[0].reminder_mins, Some(10));
        assert_eq!(
            events[1].start_epoch_secs - events[0].start_epoch_secs,
            86_400
        );

        let st = CalendarState {
            events: events.clone(),
            sources: vec![],
        };
        let rem = next_reminder_fire(
            &st,
            (events[0].start_epoch_secs - 900) as u64,
            15,
            &HashSet::new(),
        )
        .expect("reminder target");
        assert_eq!(rem.key.1, "standup-1");
        assert_eq!(
            rem.fire_epoch_secs,
            (events[0].start_epoch_secs - 600) as u64
        );

        let dir = std::env::temp_dir().join(format!("kaze-cal-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache = dir.join("cal.enc");
        let mk = MasterKey::generate();
        save_cached_calendar(&cache, &mk, &st);
        let loaded = load_cached_calendar(&cache, &mk).expect("load encrypted cal");
        assert_eq!(loaded.events.len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }
}
