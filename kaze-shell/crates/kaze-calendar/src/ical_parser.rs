use crate::{
    calendar_reminders::{normalize_reminder_leads, MAX_LEAD_SECONDS},
    event_link::resolve_event_link,
    CalendarEvent, TimeWindow,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{c_char, c_int, c_void, CStr, CString},
    ptr::{self, NonNull},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

const MAX_COMPONENTS: usize = 50_000;
const MAX_EXPANDED_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

static ICAL: Mutex<()> = Mutex::new(());
type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct IcalTime {
    year: c_int,
    month: c_int,
    day: c_int,
    hour: c_int,
    minute: c_int,
    second: c_int,
    date: c_int,
    daylight: c_int,
    zone: *const c_void,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct IcalDuration {
    negative: c_int,
    days: u32,
    weeks: u32,
    hours: u32,
    minutes: u32,
    seconds: u32,
}
#[repr(C)]
struct IcalPeriod {
    start: IcalTime,
    end: IcalTime,
    duration: IcalDuration,
}
#[repr(C)]
struct DatePeriod {
    time: IcalTime,
    period: IcalPeriod,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Trigger {
    time: IcalTime,
    duration: IcalDuration,
}

extern "C" {
    fn icalcomponent_new_from_string(text: *const c_char) -> Handle;
    fn icalcomponent_free(component: Handle);
    fn icalcomponent_count_errors(component: Handle) -> c_int;
    fn icalcomponent_isa(component: Handle) -> c_int;
    fn icalcomponent_string_to_kind(name: *const c_char) -> c_int;
    fn icalcomponent_get_first_component(component: Handle, kind: c_int) -> Handle;
    fn icalcomponent_get_next_component(component: Handle, kind: c_int) -> Handle;
    fn icalproperty_string_to_kind(name: *const c_char) -> c_int;
    fn icalcomponent_get_first_property(component: Handle, kind: c_int) -> Handle;
    fn icalcomponent_get_next_property(component: Handle, kind: c_int) -> Handle;
    fn icalproperty_get_property_name(property: Handle) -> *const c_char;
    fn icalproperty_get_value_as_string(property: Handle) -> *const c_char;
    fn icalcomponent_get_uid(component: Handle) -> *const c_char;
    fn icalcomponent_get_summary(component: Handle) -> *const c_char;
    fn icalcomponent_get_location(component: Handle) -> *const c_char;
    fn icalcomponent_get_description(component: Handle) -> *const c_char;
    fn icalcomponent_get_dtstart(component: Handle) -> IcalTime;
    fn icalcomponent_get_dtend(component: Handle) -> IcalTime;
    fn icalcomponent_get_recurrenceid(component: Handle) -> IcalTime;
    fn icalproperty_get_rdate(property: Handle) -> DatePeriod;
    fn icalproperty_get_trigger(property: Handle) -> Trigger;
    fn kaze_ical_bad_trigger(trigger: Trigger) -> c_int;
    fn icalparameter_string_to_kind(name: *const c_char) -> c_int;
    fn icalproperty_get_first_parameter(property: Handle, kind: c_int) -> Handle;
    fn icalparameter_as_ical_string(parameter: Handle) -> *const c_char;
    fn kaze_ical_excluded(
        component: Handle,
        start: *mut IcalTime,
        occurrence: *mut IcalTime,
    ) -> c_int;
    fn icaltime_as_timet_with_zone(time: IcalTime, zone: *const c_void) -> i64;
    fn icaltime_from_timet_with_zone(time: i64, is_date: c_int, zone: *const c_void) -> IcalTime;
    fn icaltimezone_get_utc_timezone() -> *const c_void;
    fn icaltimezone_get_builtin_timezone(name: *const c_char) -> *const c_void;
    fn icaltimezone_get_builtin_timezone_from_tzid(name: *const c_char) -> *const c_void;
    fn icalcomponent_get_timezone(component: Handle, name: *const c_char) -> *const c_void;
    fn icalrecur_iterator_next(iter: Handle) -> IcalTime;
    fn icalrecur_iterator_free(iter: Handle);
    fn kaze_ical_recur(property: Handle, start: IcalTime, lower: IcalTime) -> Handle;
    fn kaze_ical_local(
        year: c_int,
        month: c_int,
        day: c_int,
        hour: c_int,
        minute: c_int,
        second: c_int,
    ) -> i64;
    fn kaze_ical_local_bound(when: i64) -> IcalTime;
}

struct Component(NonNull<c_void>);
impl Drop for Component {
    fn drop(&mut self) {
        unsafe { icalcomponent_free(self.0.as_ptr()) };
    }
}
struct Recurrence(NonNull<c_void>);
impl Drop for Recurrence {
    fn drop(&mut self) {
        unsafe { icalrecur_iterator_free(self.0.as_ptr()) };
    }
}

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("invalid iCalendar document")]
    InvalidCalendar,
    #[error("calendar parse cancelled")]
    Cancelled,
    #[error("recurrence work budget exceeded")]
    WorkBudgetExceeded,
}

#[derive(Clone)]
pub struct OutputByteBudget(Arc<AtomicUsize>);

impl Default for OutputByteBudget {
    fn default() -> Self {
        Self::new(MAX_EXPANDED_OUTPUT_BYTES)
    }
}

impl OutputByteBudget {
    pub(crate) fn new(bytes: usize) -> Self {
        Self(Arc::new(AtomicUsize::new(bytes)))
    }

    fn remaining(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn consume(&self, bytes: usize) -> Result<(), ParseError> {
        let mut remaining = self.0.load(Ordering::Relaxed);
        loop {
            let next = remaining
                .checked_sub(bytes)
                .ok_or(ParseError::WorkBudgetExceeded)?;
            match self.0.compare_exchange_weak(
                remaining,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(()),
                Err(observed) => remaining = observed,
            }
        }
    }
}

pub struct ParseControl<'a> {
    pub cancelled: Option<&'a AtomicBool>,
    pub remaining_work: usize,
    pub output_budget: OutputByteBudget,
}
impl Default for ParseControl<'_> {
    fn default() -> Self {
        Self::new(None, OutputByteBudget::default())
    }
}
impl<'a> ParseControl<'a> {
    pub(crate) fn new(cancelled: Option<&'a AtomicBool>, output_budget: OutputByteBudget) -> Self {
        Self {
            cancelled,
            remaining_work: 250_000,
            output_budget,
        }
    }

    pub fn check(&self) -> Result<(), ParseError> {
        if self
            .cancelled
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            Err(ParseError::Cancelled)
        } else {
            Ok(())
        }
    }
    fn consume(&mut self) -> Result<(), ParseError> {
        self.consume_units(1)
    }
    fn consume_units(&mut self, units: usize) -> Result<(), ParseError> {
        self.check()?;
        self.remaining_work = self
            .remaining_work
            .checked_sub(units)
            .ok_or(ParseError::WorkBudgetExceeded)?;
        Ok(())
    }
    pub fn consume_output_bytes(&mut self, bytes: usize) -> Result<(), ParseError> {
        self.check()?;
        self.output_budget.consume(bytes)
    }
}

fn event_memory_bytes(event: &CalendarEvent) -> usize {
    let reminders = event.reminder_lead_seconds.as_deref().unwrap_or_default();
    size_of::<CalendarEvent>()
        .saturating_add(event.id.len())
        .saturating_add(event.title.len())
        .saturating_add(event.calendar_name.len())
        .saturating_add(event.color_hex.len())
        .saturating_add(event.source_id.len())
        .saturating_add(event.location.len())
        .saturating_add(event.url.len())
        .saturating_add(event.web_url.len())
        .saturating_add(size_of_val(reminders))
}

fn owned(text: *const c_char) -> String {
    if text.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    }
}

fn properties(component: Handle, name: &CStr) -> Vec<Handle> {
    unsafe {
        let kind = icalproperty_string_to_kind(name.as_ptr());
        let mut current = icalcomponent_get_first_property(component, kind);
        let mut result = Vec::new();
        while !current.is_null() {
            result.push(current);
            current = icalcomponent_get_next_property(component, kind);
        }
        result
    }
}

fn children(component: Handle, name: &CStr) -> Vec<Handle> {
    unsafe {
        let kind = icalcomponent_string_to_kind(name.as_ptr());
        let mut current = icalcomponent_get_first_component(component, kind);
        let mut result = Vec::new();
        while !current.is_null() {
            result.push(current);
            current = icalcomponent_get_next_component(component, kind);
        }
        result
    }
}

fn value(component: Handle, name: &CStr) -> String {
    properties(component, name)
        .first()
        .map(|&p| owned(unsafe { icalproperty_get_value_as_string(p) }))
        .unwrap_or_default()
}

fn parameter(property: Handle, name: &CStr) -> String {
    unsafe {
        let p =
            icalproperty_get_first_parameter(property, icalparameter_string_to_kind(name.as_ptr()));
        if p.is_null() {
            String::new()
        } else {
            owned(icalparameter_as_ical_string(p))
                .split_once('=')
                .map(|(_, value)| value.trim_matches('"').to_owned())
                .unwrap_or_default()
        }
    }
}

fn resolve_zone(mut time: IcalTime, component: Handle, property: Handle) -> IcalTime {
    if !time.zone.is_null() || time.date != 0 {
        return time;
    }
    if let Ok(id) = CString::new(parameter(property, c"TZID")) {
        if id.as_bytes().is_empty() {
            return time;
        }
        unsafe {
            let mut zone = icalcomponent_get_timezone(component, id.as_ptr());
            if zone.is_null() {
                zone = icaltimezone_get_builtin_timezone(id.as_ptr());
            }
            if zone.is_null() {
                zone = icaltimezone_get_builtin_timezone_from_tzid(id.as_ptr());
            }
            time.zone = zone;
        }
    }
    time
}

fn date_valid(year: i32, month: i32, day: i32) -> bool {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    (1..=9999).contains(&year) && (1..=max).contains(&day)
}

impl IcalTime {
    fn valid(self) -> bool {
        date_valid(self.year, self.month, self.day)
            && (0..=23).contains(&self.hour)
            && (0..=59).contains(&self.minute)
            && (0..=60).contains(&self.second)
    }
    fn local(self) -> bool {
        self.date != 0 || self.zone.is_null()
    }
    fn unix(self) -> Option<i64> {
        if !self.valid() {
            return None;
        }
        Some(unsafe {
            if self.local() {
                kaze_ical_local(
                    self.year,
                    self.month,
                    self.day,
                    self.hour,
                    self.minute,
                    self.second,
                )
            } else {
                icaltime_as_timet_with_zone(self, self.zone)
            }
        })
    }
    fn wall_unix(self) -> i64 {
        unsafe {
            icaltime_as_timet_with_zone(
                self,
                if self.zone.is_null() || self.date != 0 {
                    icaltimezone_get_utc_timezone()
                } else {
                    self.zone
                },
            )
        }
    }
}

impl IcalDuration {
    fn seconds(self) -> i64 {
        let weeks_days =
            i64::from(self.days).saturating_add(i64::from(self.weeks).saturating_mul(7));
        let seconds = i64::from(self.seconds)
            .saturating_add(i64::from(self.minutes).saturating_mul(60))
            .saturating_add(i64::from(self.hours).saturating_mul(3600))
            .saturating_add(weeks_days.saturating_mul(86400));
        if self.negative != 0 {
            seconds.saturating_neg()
        } else {
            seconds
        }
    }
}

pub(crate) fn parse_iso(input: &str, zone: Option<&str>) -> Option<(i64, bool)> {
    let bytes = input.as_bytes();
    let num = |start, end| -> Option<i32> {
        let raw: &[u8] = bytes.get(start..end)?;
        raw.iter()
            .all(u8::is_ascii_digit)
            .then(|| std::str::from_utf8(raw).ok()?.parse().ok())
            .flatten()
    };
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let mut time = IcalTime {
        year: num(0, 4)?,
        month: num(5, 7)?,
        day: num(8, 10)?,
        hour: 0,
        minute: 0,
        second: 0,
        date: i32::from(bytes.len() == 10),
        daylight: 0,
        zone: ptr::null(),
    };
    if time.date != 0 {
        return time.unix().map(|t| (t, true));
    }
    if bytes.get(10) != Some(&b'T') || bytes.get(13) != Some(&b':') || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    time.hour = num(11, 13)?;
    time.minute = num(14, 16)?;
    time.second = num(17, 19)?;
    if !time.valid() {
        return None;
    }
    let mut at = 19;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        let begin = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if begin == at {
            return None;
        }
    }
    let _guard = ICAL.lock().ok()?;
    let offset = match bytes.get(at) {
        None => {
            if let Some(zone) = zone.and_then(|s| CString::new(s).ok()) {
                time.zone = unsafe { icaltimezone_get_builtin_timezone(zone.as_ptr()) };
            }
            return time.unix().map(|t| (t, false));
        }
        Some(b'Z') if bytes.len() == at + 1 => 0,
        Some(sign @ (b'+' | b'-')) if bytes.len() == at + 6 && bytes.get(at + 3) == Some(&b':') => {
            let h = num(at + 1, at + 3)?;
            let m = num(at + 4, at + 6)?;
            if h > 23 || m > 59 {
                return None;
            }
            i64::from(h * 3600 + m * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    Some((time.wall_unix().saturating_sub(offset), false))
}

fn alarms(component: Handle, event: &CalendarEvent, recurring: bool) -> Option<Vec<i32>> {
    let mut leads = Vec::new();
    for alarm in children(component, c"VALARM") {
        if !matches!(value(alarm, c"ACTION").as_str(), "" | "DISPLAY" | "AUDIO") {
            continue;
        }
        let Some(&property) = properties(alarm, c"TRIGGER").first() else {
            continue;
        };
        let trigger = unsafe { icalproperty_get_trigger(property) };
        if unsafe { kaze_ical_bad_trigger(trigger) } != 0 {
            continue;
        }
        let lead = if let Some(absolute) = trigger.time.unix() {
            if recurring {
                continue;
            }
            event.start.saturating_sub(absolute)
        } else {
            let anchor = if parameter(property, c"RELATED").eq_ignore_ascii_case("END") {
                event.end.saturating_sub(event.start).max(0)
            } else {
                0
            };
            trigger
                .duration
                .seconds()
                .saturating_neg()
                .saturating_sub(anchor)
        };
        if (0..=i64::from(MAX_LEAD_SECONDS)).contains(&lead) {
            leads.push(lead as i32);
        }
    }
    normalize_reminder_leads(&mut leads);
    (!leads.is_empty()).then_some(leads)
}

pub(crate) fn normalize_color(color: &str) -> String {
    let color = color.trim().to_ascii_lowercase();
    if let Some(hex) = color
        .strip_prefix('#')
        .filter(|s| s.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        match hex.len() {
            6 | 8 => return format!("#{}", &hex[..6]),
            3 | 4 => {
                return format!(
                    "#{}",
                    hex.chars().take(3).flat_map(|c| [c, c]).collect::<String>()
                )
            }
            _ => {}
        }
    }
    match color.as_str() {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "lime" => "#00ff00",
        "orange" => "#ffa500",
        "yellow" => "#ffff00",
        "purple" => "#800080",
        "cyan" | "aqua" => "#00ffff",
        "grey" | "gray" => "#808080",
        "magenta" | "fuchsia" => "#ff00ff",
        "rebeccapurple" => "#663399",
        _ => "",
    }
    .into()
}

fn collect_events(root: Handle, out: &mut Vec<Handle>) -> Result<(), ParseError> {
    let vevent_kind = unsafe { icalcomponent_string_to_kind(c"VEVENT".as_ptr()) };
    let mut stack = vec![root];
    let mut visited = 0usize;
    while let Some(node) = stack.pop() {
        visited += 1;
        if visited > MAX_COMPONENTS {
            return Err(ParseError::WorkBudgetExceeded);
        }
        if unsafe { icalcomponent_isa(node) } == vevent_kind {
            out.push(node);
            continue;
        }
        let mut kids = children(node, c"ANY");
        kids.reverse();
        stack.extend(kids);
    }
    Ok(())
}

struct Occurrences<'a> {
    component: Handle,
    start: IcalTime,
    duration: i64,
    window: TimeWindow,
    overrides: Option<&'a HashSet<i64>>,
    max_instances: usize,
    instances: BTreeMap<i64, i64>,
}

impl Occurrences<'_> {
    fn add(
        &mut self,
        mut time: IcalTime,
        explicit_end: Option<IcalTime>,
        explicit_duration: Option<i64>,
    ) -> Result<(), ParseError> {
        let Some(start) = time.unix() else {
            return Ok(());
        };
        if start < self.window.start
            || start > self.window.end
            || self.overrides.is_some_and(|ids| ids.contains(&start))
        {
            return Ok(());
        }
        let mut original = self.start;
        if unsafe { kaze_ical_excluded(self.component, &mut original, &mut time) } != 0 {
            return Ok(());
        }
        if self.instances.len() >= self.max_instances && !self.instances.contains_key(&start) {
            return Err(ParseError::WorkBudgetExceeded);
        }
        let duration = explicit_duration.unwrap_or(self.duration);
        let end = explicit_end.and_then(IcalTime::unix).unwrap_or_else(|| {
            if time.local() {
                let when = time.wall_unix().saturating_add(duration);
                let mut wall = unsafe {
                    icaltime_from_timet_with_zone(when, time.date, icaltimezone_get_utc_timezone())
                };
                wall.zone = ptr::null();
                wall.unix().unwrap_or(start)
            } else {
                start.saturating_add(duration)
            }
        });
        if explicit_end.is_some() || explicit_duration.is_some() {
            self.instances.insert(start, end);
        } else {
            self.instances.entry(start).or_insert(end);
        }
        Ok(())
    }
}

fn has_impossible_gregorian_monthday(
    rscale: Option<&str>,
    bymonth: Option<&str>,
    bymonthday: Option<&str>,
) -> bool {
    const MAX_DAYS: [u8; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if rscale.is_some_and(|scale| !scale.eq_ignore_ascii_case("GREGORIAN")) {
        return false;
    }
    let (Some(bymonth), Some(bymonthday)) = (bymonth, bymonthday) else {
        return false;
    };
    let mut months = Vec::new();
    for item in bymonth.split(',') {
        let Ok(month) = item.trim().parse::<u8>() else {
            return false;
        };
        if !(1..=12).contains(&month) {
            return false;
        }
        months.push(month);
    }
    let mut days = Vec::new();
    for item in bymonthday.split(',') {
        let Ok(day) = item.trim().parse::<i8>() else {
            return false;
        };
        if day == 0 || day.unsigned_abs() > 31 {
            return false;
        }
        days.push(day);
    }
    if months.is_empty() || days.is_empty() {
        return false;
    }
    !months.iter().any(|&month| {
        let limit = MAX_DAYS[usize::from(month - 1)];
        days.iter().any(|&day| day.unsigned_abs() <= limit)
    })
}

fn check_rrule_safety(
    raw: &str,
    start: IcalTime,
    lower: IcalTime,
    control: &mut ParseControl<'_>,
) -> Result<bool, ParseError> {
    let mut freq: Option<&str> = None;
    let mut rscale: Option<&str> = None;
    let mut count: Option<u64> = None;
    let mut has_until = false;
    let mut bymonth: Option<&str> = None;
    let mut bymonthday: Option<&str> = None;
    for part in raw.split(';') {
        let Some((key, val)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if key.eq_ignore_ascii_case("FREQ") {
            freq = Some(val);
        } else if key.eq_ignore_ascii_case("RSCALE") {
            rscale = Some(val);
        } else if key.eq_ignore_ascii_case("COUNT") {
            count = val.parse::<u64>().ok();
        } else if key.eq_ignore_ascii_case("UNTIL") {
            has_until = !val.is_empty();
        } else if key.eq_ignore_ascii_case("BYMONTH") {
            bymonth = Some(val);
        } else if key.eq_ignore_ascii_case("BYMONTHDAY") {
            bymonthday = Some(val);
        }
    }
    if has_impossible_gregorian_monthday(rscale, bymonth, bymonthday) {
        if freq.is_some_and(|value| value.eq_ignore_ascii_case("MINUTELY")) {
            control.consume_units(500)?;
            if !has_until || count.is_some_and(|value| value > 20_000) {
                return Err(ParseError::WorkBudgetExceeded);
            }
        }
        return Ok(false);
    }
    if let Some(count) = count.filter(|&value| value > 0) {
        if freq.is_some_and(|value| value.eq_ignore_ascii_case("MINUTELY"))
            && (count > 20_000 || start.year.saturating_add(2) < lower.year)
        {
            return Err(ParseError::WorkBudgetExceeded);
        }
        if freq.is_some_and(|value| value.eq_ignore_ascii_case("HOURLY"))
            && (count > 50_000 || start.year.saturating_add(20) < lower.year)
        {
            return Err(ParseError::WorkBudgetExceeded);
        }
    }
    Ok(true)
}

pub fn parse_ical_events(
    text: &str,
    window: TimeWindow,
    control: &mut ParseControl<'_>,
) -> Result<Vec<CalendarEvent>, ParseError> {
    control.check()?;
    if text.len() > 16 * 1024 * 1024 || !window.valid_for_ical() {
        return Err(ParseError::InvalidCalendar);
    }
    let _guard = ICAL.lock().map_err(|_| ParseError::InvalidCalendar)?;
    let text = CString::new(text).map_err(|_| ParseError::InvalidCalendar)?;
    let root = Component(
        NonNull::new(unsafe { icalcomponent_new_from_string(text.as_ptr()) })
            .ok_or(ParseError::InvalidCalendar)?,
    );
    let root = root.0.as_ptr();
    let mut components = Vec::new();
    collect_events(root, &mut components)?;
    let mut overrides: HashMap<String, HashSet<i64>> = HashMap::new();
    for &component in &components {
        control.check()?;
        if let Some(&prop) = properties(component, c"RECURRENCE-ID").first() {
            let id = resolve_zone(
                unsafe { icalcomponent_get_recurrenceid(component) },
                root,
                prop,
            );
            if (unsafe { icalcomponent_get_dtstart(component) }.valid()
                || value(component, c"STATUS") == "CANCELLED")
                && id.valid()
            {
                if let Some(unix) = id.unix() {
                    overrides
                        .entry(owned(unsafe { icalcomponent_get_uid(component) }))
                        .or_default()
                        .insert(unix);
                }
            }
        }
    }
    let mut events = Vec::new();
    let mut rrule_us: u128 = 0;
    for component in components {
        control.consume()?;
        if value(component, c"STATUS") == "CANCELLED" {
            continue;
        }
        let Some(&property) = properties(component, c"DTSTART").first() else {
            continue;
        };
        let start = resolve_zone(
            unsafe { icalcomponent_get_dtstart(component) },
            root,
            property,
        );
        let Some(unix_start) = start.unix() else {
            continue;
        };
        let mut end = unsafe { icalcomponent_get_dtend(component) };
        if let Some(&end_prop) = properties(component, c"DTEND").first() {
            end = resolve_zone(end, root, end_prop);
        }
        if end.zone.is_null() && !start.local() {
            end.zone = start.zone;
        }
        let unix_end = end.unix().unwrap_or(unix_start);
        let rrules = properties(component, c"RRULE");
        let rdates = properties(component, c"RDATE");
        let recurring = !rrules.is_empty() || !rdates.is_empty();
        let location = owned(unsafe { icalcomponent_get_location(component) });
        let url = resolve_event_link(
            &location,
            &owned(unsafe { icalcomponent_get_description(component) }),
            &value(component, c"URL"),
        );
        let mut color = normalize_color(&value(component, c"COLOR"));
        if color.is_empty() {
            for prop in properties(component, c"X") {
                if matches!(
                    owned(unsafe { icalproperty_get_property_name(prop) })
                        .to_ascii_uppercase()
                        .as_str(),
                    "X-APPLE-CALENDAR-COLOR" | "X-COLOR" | "X-OUTLOOK-COLOR"
                ) {
                    color =
                        normalize_color(&owned(unsafe { icalproperty_get_value_as_string(prop) }));
                    if !color.is_empty() {
                        break;
                    }
                }
            }
        }
        let mut event = CalendarEvent {
            id: owned(unsafe { icalcomponent_get_uid(component) }),
            title: owned(unsafe { icalcomponent_get_summary(component) }),
            location,
            url,
            start: unix_start,
            end: unix_end,
            all_day: start.date != 0,
            color_hex: color,
            ..Default::default()
        };
        event.reminder_lead_seconds = alarms(component, &event, recurring);
        let per_instance_bytes = event_memory_bytes(&event);
        if !recurring || !properties(component, c"RECURRENCE-ID").is_empty() {
            control.consume_output_bytes(per_instance_bytes)?;
            events.push(event);
            continue;
        }
        let mut lower = unsafe {
            if start.local() {
                kaze_ical_local_bound(window.start)
            } else {
                icaltime_from_timet_with_zone(window.start, 0, start.zone)
            }
        };
        if !lower.valid() {
            return Err(ParseError::InvalidCalendar);
        }
        lower.date = start.date;
        if lower.date != 0 {
            lower.hour = 0;
            lower.minute = 0;
            lower.second = 0;
        }
        let mut data = Occurrences {
            component,
            start,
            duration: if end.valid() {
                end.wall_unix().saturating_sub(start.wall_unix()).max(0)
            } else {
                0
            },
            window,
            overrides: overrides.get(&event.id),
            max_instances: control.output_budget.remaining() / per_instance_bytes,
            instances: BTreeMap::new(),
        };
        if rrules.is_empty() {
            data.add(start, None, None)?;
        }
        for prop in rrules {
            let raw_rrule = owned(unsafe { icalproperty_get_value_as_string(prop) });
            if !check_rrule_safety(&raw_rrule, start, lower, control)? {
                continue;
            }
            let recur_start = Instant::now();
            let iter = NonNull::new(unsafe { kaze_ical_recur(prop, start, lower) }).map(Recurrence);
            rrule_us = rrule_us.saturating_add(recur_start.elapsed().as_micros());
            if rrule_us >= 1_000 {
                let ms = (rrule_us / 1_000) as usize;
                rrule_us %= 1_000;
                control.consume_units(ms.saturating_mul(500))?;
            }
            let Some(iter) = iter else {
                continue;
            };
            let mut prev_stamp: Option<(c_int, c_int, c_int, c_int, c_int, c_int)> = None;
            loop {
                control.consume()?;
                let step_start = Instant::now();
                let occurrence = unsafe { icalrecur_iterator_next(iter.0.as_ptr()) };
                rrule_us = rrule_us.saturating_add(step_start.elapsed().as_micros());
                if rrule_us >= 1_000 {
                    let ms = (rrule_us / 1_000) as usize;
                    rrule_us %= 1_000;
                    control.consume_units(ms.saturating_mul(500))?;
                }
                let Some(when) = occurrence.unix() else {
                    break;
                };
                let stamp = (
                    occurrence.year,
                    occurrence.month,
                    occurrence.day,
                    occurrence.hour,
                    occurrence.minute,
                    occurrence.second,
                );
                if prev_stamp == Some(stamp) {
                    break;
                }
                prev_stamp = Some(stamp);
                if when > window.end {
                    break;
                }
                data.add(occurrence, None, None)?;
            }
        }
        for prop in rdates {
            control.consume()?;
            let rdate = unsafe { icalproperty_get_rdate(prop) };
            if rdate.time.valid() {
                data.add(resolve_zone(rdate.time, root, prop), None, None)?;
            } else if rdate.period.start.valid() {
                let time = resolve_zone(rdate.period.start, root, prop);
                let end = rdate
                    .period
                    .end
                    .valid()
                    .then(|| resolve_zone(rdate.period.end, root, prop));
                data.add(time, end, Some(rdate.period.duration.seconds().max(0)))?;
            }
        }
        for (start, end) in data.instances {
            control.consume()?;
            control.consume_output_bytes(per_instance_bytes)?;
            events.push(CalendarEvent {
                start,
                end,
                ..event.clone()
            });
        }
    }
    if rrule_us >= 250 {
        control.consume_units((rrule_us / 2) as usize)?;
    }
    if events.is_empty() && unsafe { icalcomponent_count_errors(root) } > 0 {
        return Err(ParseError::InvalidCalendar);
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: TimeWindow = TimeWindow {
        start: 1_709_856_000,
        end: 1_710_028_800,
    };

    fn calendar(summary: &str, recurrence: &str) -> String {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:test\r\nSUMMARY:{summary}\r\n\
             DTSTART:20240308T000000Z\r\nDTEND:20240308T000001Z\r\n{recurrence}\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n\
             END:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    }

    #[test]
    fn extreme_windows_are_invalid() {
        let text = calendar("Sync", "RRULE:FREQ=DAILY\r\n");
        for (start, end) in [
            (i64::MIN, WINDOW.end),
            (WINDOW.start, i64::MAX),
            (-62_135_596_801, WINDOW.end),
            (WINDOW.start, 253_402_300_800),
            (WINDOW.end, WINDOW.start),
        ] {
            assert_eq!(
                parse_ical_events(
                    &text,
                    TimeWindow { start, end },
                    &mut ParseControl::default()
                ),
                Err(ParseError::InvalidCalendar)
            );
        }
    }

    #[test]
    fn repeated_recurrence_seeks_and_rejections() -> Result<(), ParseError> {
        let window = TimeWindow {
            start: WINDOW.end,
            end: WINDOW.end,
        };
        for (rule, expected) in [
            ("FREQ=DAILY", 1),
            ("FREQ=DAILY;COUNT=2", 0),
            ("FREQ=DAILY;UNTIL=20240310T000000Z", 1),
            ("FREQ=DAILY;UNTIL=20240309T000000Z", 0),
            ("FREQ=SECONDLY", 0),
        ] {
            let text = calendar("Sync", &format!("RRULE:{rule}\r\n"));
            for _ in 0..32 {
                let events = parse_ical_events(&text, window, &mut ParseControl::default())?;
                assert_eq!(events.len(), expected, "{rule}");
            }
        }
        Ok(())
    }

    #[test]
    fn monthly_set_position_survives_seek() -> Result<(), ParseError> {
        let text = calendar("Sync", "RRULE:FREQ=MONTHLY;BYDAY=FR;BYSETPOS=2\r\n");
        let window = TimeWindow {
            start: WINDOW.start + 24 * 86400,
            end: WINDOW.start + 54 * 86400,
        };
        let events = parse_ical_events(&text, window, &mut ParseControl::default())?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].start, WINDOW.start + 35 * 86400);
        Ok(())
    }

    #[test]
    fn large_recurrences_stop_before_materialization() {
        let small = ParseControl::new(None, OutputByteBudget::new(4096));
        for (summary_len, mut control) in [(1024, small), (8192, ParseControl::default())] {
            let budget = control.output_budget.remaining();
            let text = calendar(
                &"x".repeat(summary_len),
                "RRULE:FREQ=MINUTELY;COUNT=2048\r\n",
            );
            assert!(matches!(
                parse_ical_events(&text, WINDOW, &mut control),
                Err(ParseError::WorkBudgetExceeded)
            ));
            assert!(control.remaining_work > 0);
            assert_eq!(control.output_budget.remaining(), budget);
        }
    }

    #[test]
    fn unique_instances_and_single_events_share_the_output_budget() -> Result<(), ParseError> {
        let text = calendar(
            "Sync",
            "RRULE:FREQ=MINUTELY;COUNT=2\r\nRDATE:20240308T000100Z\r\n",
        );
        let bytes = size_of::<CalendarEvent>() + "test".len() + "Sync".len() + size_of::<i32>();
        let mut control = ParseControl::new(None, OutputByteBudget::new(3 * bytes));
        let single = calendar("Sync", "");
        let first = parse_ical_events(&single, WINDOW, &mut control)?;
        assert_eq!(control.output_budget.remaining(), 2 * bytes);
        let events = parse_ical_events(&text, WINDOW, &mut control)?;
        assert_eq!(events.len(), 2);
        assert_eq!(first, events[..1]);
        for (offset, event) in events.iter().enumerate() {
            assert_eq!(event.start, WINDOW.start + (offset as i64) * 60);
            assert_eq!(event.end, event.start + 1);
            assert_eq!(event.title, "Sync");
            assert_eq!(event.reminder_lead_seconds.as_deref(), Some(&[300][..]));
        }
        assert_eq!(control.output_budget.remaining(), 0);
        assert_eq!(
            parse_ical_events(&single, WINDOW, &mut control),
            Err(ParseError::WorkBudgetExceeded)
        );
        Ok(())
    }

    #[test]
    fn materialization_checks_work_before_each_clone() {
        let text = calendar("Sync", "RDATE:20240308T000001Z\r\n");
        let mut control = ParseControl {
            remaining_work: 3,
            ..Default::default()
        };
        let budget = control.output_budget.remaining();
        assert_eq!(
            parse_ical_events(&text, WINDOW, &mut control),
            Err(ParseError::WorkBudgetExceeded)
        );
        assert!(control.output_budget.remaining() < budget);
    }

    #[test]
    fn cancellation_prevents_expansion_and_output_charges() {
        let cancelled = AtomicBool::new(true);
        let mut control = ParseControl {
            cancelled: Some(&cancelled),
            ..Default::default()
        };
        let text = calendar("Sync", "RRULE:FREQ=MINUTELY;COUNT=2\r\n");
        assert_eq!(
            parse_ical_events(&text, WINDOW, &mut control),
            Err(ParseError::Cancelled)
        );
        assert_eq!(control.consume_output_bytes(1), Err(ParseError::Cancelled));
    }

    #[test]
    fn impossible_gregorian_monthday_and_far_minutely_count_guard() {
        assert!(has_impossible_gregorian_monthday(
            None,
            Some("2"),
            Some("30")
        ));
        assert!(has_impossible_gregorian_monthday(
            Some("GREGORIAN"),
            Some("4,6,9,11"),
            Some("31,-31")
        ));
        assert!(!has_impossible_gregorian_monthday(
            None,
            Some("2"),
            Some("29")
        ));
        assert!(!has_impossible_gregorian_monthday(
            None,
            Some("4,5"),
            Some("31")
        ));
        assert!(!has_impossible_gregorian_monthday(
            Some("HEBREW"),
            Some("2"),
            Some("30")
        ));

        let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:leap-dos\r\nSUMMARY:Leap\r\nDTSTART:19700101T000000Z\r\nRRULE:FREQ=MINUTELY;BYMONTH=2;BYMONTHDAY=29;COUNT=100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let start = Instant::now();
        assert_eq!(
            parse_ical_events(text, WINDOW, &mut ParseControl::default()),
            Err(ParseError::WorkBudgetExceeded)
        );
        assert!(start.elapsed() < std::time::Duration::from_millis(250));
    }
}
