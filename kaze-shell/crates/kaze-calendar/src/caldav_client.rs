use crate::{
    caldav_discovery::{parse_xml, CalDavCollection, CalDavCredentials, XmlNode},
    google_client::timestamp,
    ical_parser::{parse_ical_events, ParseControl, ParseError},
    sync_failure::SyncFailure,
    CalendarEvent, TimeWindow,
};
use kaze_core::time::time_format::format_utc_time;
use kaze_net::http_client::{HttpRequest, HttpResponse};

pub fn report_body(window: TimeWindow) -> String {
    let format = |time| format_utc_time(timestamp(time), "%Y%m%dT%H%M%SZ");
    let (start, end) = (format(window.start), format(window.end));
    format!("<?xml version=\"1.0\" encoding=\"utf-8\" ?><C:calendar-query xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><D:prop><C:calendar-data><C:expand start=\"{start}\" end=\"{end}\"/></C:calendar-data></D:prop><C:filter><C:comp-filter name=\"VCALENDAR\"><C:comp-filter name=\"VEVENT\"><C:time-range start=\"{start}\" end=\"{end}\"/></C:comp-filter></C:comp-filter></C:filter></C:calendar-query>")
}

pub fn report_request(
    credentials: &CalDavCredentials,
    collection: &CalDavCollection,
    window: TimeWindow,
) -> Result<HttpRequest, SyncFailure> {
    report_request_at(credentials, &collection.url, window)
}

pub(crate) fn report_request_at(
    credentials: &CalDavCredentials,
    url: &str,
    window: TimeWindow,
) -> Result<HttpRequest, SyncFailure> {
    credentials.request("REPORT", url, 1, report_body(window))
}

fn collect<'a>(node: &'a XmlNode, out: &mut Vec<&'a str>) {
    if node.name == "calendar-data" && node.is_caldav() && !node.text.trim().is_empty() {
        out.push(&node.text);
    }
    for child in &node.children {
        collect(child, out);
    }
}

pub fn parse_report(
    response: &HttpResponse,
    collection: &CalDavCollection,
    window: TimeWindow,
    control: &mut ParseControl<'_>,
) -> Result<Vec<CalendarEvent>, SyncFailure> {
    SyncFailure::check(response, &[200, 207])?;
    let root = parse_xml(&response.body)?;
    if root.name != "multistatus" || !root.is_dav() {
        return Err(SyncFailure::InvalidResponse);
    }
    let mut blocks = Vec::new();
    collect(&root, &mut blocks);
    let mut good = 0;
    let mut events = Vec::new();
    for text in &blocks {
        let rows = match parse_ical_events(text, window, control) {
            Ok(rows) => rows,
            Err(ParseError::Cancelled) => return Err(SyncFailure::Cancelled),
            Err(ParseError::WorkBudgetExceeded) => return Err(SyncFailure::InvalidResponse),
            Err(ParseError::InvalidCalendar) => continue,
        };
        good += 1;
        for mut event in rows {
            let extra = collection
                .source
                .name
                .len()
                .saturating_add(collection.source.id.len())
                .saturating_add(if event.color_hex.is_empty() {
                    collection.color.len()
                } else {
                    0
                });
            match control.consume_output_bytes(extra) {
                Ok(()) => {}
                Err(ParseError::Cancelled) => return Err(SyncFailure::Cancelled),
                Err(_) => return Err(SyncFailure::InvalidResponse),
            }
            event.calendar_name.clone_from(&collection.source.name);
            event.source_id.clone_from(&collection.source.id);
            if event.color_hex.is_empty() {
                event.color_hex.clone_from(&collection.color);
            }
            events.push(event);
        }
    }
    if !blocks.is_empty() && good == 0 {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ical_parser::OutputByteBudget, CalendarSource};

    #[test]
    fn collections_share_the_account_output_limit() -> Result<(), SyncFailure> {
        let response = HttpResponse {
            status: 207,
            transport_ok: true,
            body: b"<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">\
                    <c:calendar-data>BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n\
                    UID:one\r\nSUMMARY:Sync\r\nDTSTART:20240308T000000Z\r\n\
                    END:VEVENT\r\nEND:VCALENDAR\r\n</c:calendar-data></d:multistatus>"
                .to_vec(),
            ..Default::default()
        };
        let window = TimeWindow {
            start: 1_709_856_000,
            end: 1_710_028_800,
        };
        let collection = |id: &str| CalDavCollection {
            source: CalendarSource {
                id: id.into(),
                name: "Work".into(),
                default_selected: true,
            },
            url: String::new(),
            color: String::new(),
        };
        let bytes = size_of::<CalendarEvent>() + "one".len() + "Sync".len();
        let budget = OutputByteBudget::new(2 * bytes + "a".len() + "Work".len());
        let mut first = ParseControl::new(None, budget.clone());
        let mut second = ParseControl::new(None, budget);
        assert_eq!(
            parse_report(&response, &collection("a"), window, &mut first)?.len(),
            1
        );
        assert_eq!(
            parse_report(&response, &collection("b"), window, &mut second),
            Err(SyncFailure::InvalidResponse)
        );
        Ok(())
    }
}
