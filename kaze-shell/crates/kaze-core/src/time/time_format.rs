use std::ffi::{CStr, CString};
use std::fmt::Write;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use super::time_service::{unix_nanos, unix_seconds};
use super::timezone::{self, utc_tm};
use crate::i18n::{tr, tr_with, trp, Pair};

unsafe extern "C" {
    fn tzset();
}

#[cfg(target_env = "gnu")]
unsafe extern "C" {
    fn mbrtowc(
        wide: *mut libc::wchar_t,
        src: *const libc::c_char,
        len: usize,
        state: *mut libc::mbstate_t,
    ) -> usize;
    fn wcrtomb(dst: *mut libc::c_char, wide: libc::wchar_t, state: *mut libc::mbstate_t) -> usize;
    fn towupper(wide: libc::c_uint) -> libc::c_uint;
}

static LOCAL_TIME: Mutex<()> = Mutex::new(());

pub struct TimeFields {
    tm: libc::tm,
    abbreviation: Option<CString>,
}

impl TimeFields {
    fn from_tm(mut tm: libc::tm) -> Self {
        let abbreviation = if tm.tm_zone.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(tm.tm_zone) }.to_owned())
        };
        tm.tm_zone = std::ptr::null();
        Self { tm, abbreviation }
    }

    pub fn utc(seconds: i64) -> Option<Self> {
        Some(Self::from_tm(utc_tm(seconds)?))
    }

    pub fn local(seconds: i64) -> Option<Self> {
        let seconds = libc::time_t::try_from(seconds).ok()?;
        let _lock = LOCAL_TIME.lock().expect("local time lock");
        let mut out = std::mem::MaybeUninit::<libc::tm>::uninit();
        unsafe { tzset() };
        let result = unsafe { libc::localtime_r(&seconds, out.as_mut_ptr()) };
        (!result.is_null()).then(|| Self::from_tm(unsafe { out.assume_init() }))
    }

    pub fn in_timezone(seconds: i64, name: &str) -> Option<Self> {
        let zone = timezone::load(name)?;
        let info = zone.info_at(seconds);
        let mut tm = utc_tm(seconds.checked_add(i64::from(info.offset))?)?;
        tm.tm_isdst = i32::from(info.dst);
        tm.tm_gmtoff = info.offset.into();
        tm.tm_zone = std::ptr::null();
        Some(Self {
            tm,
            abbreviation: Some(info.abbreviation.clone()),
        })
    }

    pub fn utc_offset_seconds(&self) -> i64 {
        self.tm.tm_gmtoff as _
    }

    pub fn abbreviation(&self) -> Option<&CStr> {
        self.abbreviation.as_deref()
    }
}

fn c_string(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or_default()).expect("prefix before the first NUL")
}

const MAX_STRFTIME_BYTES: usize = 64 * 1024;

fn strftime_bytes(spec: &str, tm: &libc::tm, locale: Option<libc::locale_t>) -> Vec<u8> {
    if spec.is_empty() {
        return Vec::new();
    }
    let mut size = spec
        .len()
        .saturating_mul(4)
        .saturating_add(16)
        .clamp(64, MAX_STRFTIME_BYTES);
    let spec = c_string(spec);
    for _ in 0..6 {
        let mut buffer = vec![0; size];
        let n = unsafe {
            match locale {
                Some(locale) => libc::strftime_l(
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    spec.as_ptr(),
                    tm,
                    locale,
                ),
                None => libc::strftime(buffer.as_mut_ptr().cast(), buffer.len(), spec.as_ptr(), tm),
            }
        };
        if n > 0 {
            buffer.truncate(n);
            return buffer;
        }
        if size >= MAX_STRFTIME_BYTES {
            break;
        }
        size = size.saturating_mul(2).min(MAX_STRFTIME_BYTES);
    }
    Vec::new()
}

#[cfg(target_env = "gnu")]
fn capitalize_first(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut input = unsafe { std::mem::zeroed::<libc::mbstate_t>() };
    let mut character = 0;
    let consumed = unsafe {
        mbrtowc(
            &mut character,
            bytes.as_ptr().cast(),
            bytes.len(),
            &mut input,
        )
    };
    if consumed == 0 || consumed > bytes.len() {
        return bytes;
    }
    let mut output = unsafe { std::mem::zeroed::<libc::mbstate_t>() };
    let mut encoded = [0; 16];
    let uppercase = unsafe { towupper(character as libc::c_uint) } as libc::wchar_t;
    let len = unsafe { wcrtomb(encoded.as_mut_ptr().cast(), uppercase, &mut output) };
    if len <= encoded.len() {
        bytes.splice(..consumed, encoded[..len].iter().copied());
    }
    bytes
}

#[cfg(not(target_env = "gnu"))]
fn capitalize_first(mut bytes: Vec<u8>) -> Vec<u8> {
    let locale = unsafe { CStr::from_ptr(libc::nl_langinfo(libc::CODESET)) };
    if locale.to_bytes().eq_ignore_ascii_case(b"UTF-8") {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Some(ch) = text.chars().next() {
                let upper = ch.to_uppercase().next().unwrap_or(ch);
                bytes.splice(
                    ..ch.len_utf8(),
                    upper.encode_utf8(&mut [0; 4]).as_bytes().iter().copied(),
                );
            }
        }
    } else if let Some(first) = bytes.first_mut() {
        *first = first.to_ascii_uppercase();
    }
    bytes
}

fn substitute_percent(
    mut format: &str,
    mut replacement: impl FnMut(&str) -> Option<(usize, String)>,
) -> String {
    let mut out = String::with_capacity(format.len());
    while let Some(index) = format.find('%') {
        out.push_str(&format[..index]);
        format = &format[index..];
        if format.starts_with("%%") {
            out.push_str("%%");
            format = &format[2..];
        } else if let Some((consumed, value)) = replacement(format) {
            out.push_str(&value.replace('%', "%%"));
            format = &format[consumed..];
        } else {
            out.push('%');
            format = &format[1..];
        }
    }
    out.push_str(format);
    out
}

fn raw_strftime(format: &str, fields: &TimeFields) -> String {
    let mut tm = fields.tm;
    if let Some(abbrev) = fields.abbreviation() {
        tm.tm_zone = abbrev.as_ptr();
    }
    let mut format = if let Some(abbrev) = fields.abbreviation().filter(|_| format.contains("%Z")) {
        substitute_percent(format, |tail| {
            tail.starts_with("%Z")
                .then(|| (2, abbrev.to_string_lossy().into_owned()))
        })
    } else {
        format.to_owned()
    };
    if format.contains("%~") {
        format = substitute_percent(&format, |tail| {
            let token = *tail.strip_prefix("%~")?.as_bytes().first()?;
            if !b"aAbBh".contains(&token) {
                return None;
            }
            let spec = format!("%{}", token as char);
            Some((
                3,
                String::from_utf8_lossy(&capitalize_first(strftime_bytes(&spec, &tm, None)))
                    .into_owned(),
            ))
        });
    }
    String::from_utf8_lossy(&strftime_bytes(&format, &tm, None)).into_owned()
}

pub fn format_strftime(format: &str, fields: &TimeFields) -> String {
    raw_strftime(format, fields)
}

fn strftime_with_seconds(mut format: &str, fields: &TimeFields, unix: Option<i64>) -> String {
    let Some(unix) = unix.filter(|_| format.contains("%s")) else {
        return raw_strftime(format, fields);
    };
    let mut out = String::with_capacity(format.len() + 16);
    let mut start = 0;
    let mut tail = format;
    while let Some(index) = tail.find('%') {
        let pos = start + index;
        tail = &tail[index..];
        if tail.starts_with("%%") {
            tail = &tail[2..];
            start = pos + 2;
        } else if tail.starts_with("%s") {
            out.push_str(&raw_strftime(&format[..pos], fields));
            write!(out, "{unix}").expect("write to string");
            format = &format[pos + 2..];
            tail = format;
            start = 0;
        } else {
            tail = &tail[1..];
            start = pos + 1;
        }
    }
    out.push_str(&raw_strftime(format, fields));
    out
}

fn strftime_compat(format: &str, fields: &TimeFields, unix: Option<i64>) -> Option<String> {
    if !(format.contains("%-")
        || format.contains('%') && (!format.contains('{') || format.contains("{:")))
    {
        return None;
    }
    if !format.contains('{') {
        return Some(strftime_with_seconds(format, fields, unix));
    }
    let mut out = String::with_capacity(format.len());
    let mut found = false;
    let mut format = format;
    while !format.is_empty() {
        if let Some(rest) = format.strip_prefix("{{") {
            out.push('{');
            format = rest;
        } else if let Some(rest) = format.strip_prefix("}}") {
            out.push('}');
            format = rest;
        } else if let Some(field) = format.strip_prefix('{') {
            let (field, rest) = field.split_once('}')?;
            let (_, spec) = field.split_once(':')?;
            let start = spec.find('%')?;
            out.push_str(&strftime_with_seconds(&spec[start..], fields, unix));
            found = true;
            format = rest;
        } else {
            let ch = format.chars().next()?;
            out.push(ch);
            format = &format[ch.len_utf8()..];
        }
    }
    found.then_some(out)
}

struct Locale(NonNull<libc::c_void>);

impl Locale {
    fn from_raw(locale: libc::locale_t) -> Option<Self> {
        NonNull::new(locale).map(Self)
    }

    fn from_environment() -> Option<Self> {
        let locale =
            unsafe { libc::newlocale(libc::LC_ALL_MASK, c"".as_ptr(), std::ptr::null_mut()) };
        Self::from_raw(locale).or_else(|| {
            let fallback =
                unsafe { libc::newlocale(libc::LC_ALL_MASK, c"C".as_ptr(), std::ptr::null_mut()) };
            Self::from_raw(fallback)
        })
    }
}

impl Drop for Locale {
    fn drop(&mut self) {
        unsafe { libc::freelocale(self.0.as_ptr()) };
    }
}

fn chrono_field(spec: &str, tm: &libc::tm, locale: libc::locale_t) -> Option<String> {
    let mut spec = spec;
    let mut align = '>';
    let mut fill = ' ';
    let mut chars = spec.char_indices();
    if let Some((_, first)) = chars.next() {
        if matches!(first, '<' | '>' | '^') {
            align = first;
            spec = &spec[1..];
        } else if let Some((at, second @ ('<' | '>' | '^'))) = chars.next() {
            align = second;
            fill = first;
            spec = &spec[at + 1..];
        }
    }
    let width_len = spec.bytes().take_while(u8::is_ascii_digit).count();
    let width: usize = if width_len == 0 {
        0
    } else {
        if spec.starts_with('0') {
            return None;
        }
        let parsed: usize = spec[..width_len].parse().ok()?;
        if parsed > MAX_STRFTIME_BYTES {
            return None;
        }
        parsed
    };
    spec = &spec[width_len..];
    spec = spec.strip_prefix('L').unwrap_or(spec);
    if spec.is_empty() {
        spec = "%F %T";
    } else if !spec.starts_with('%') {
        return None;
    }
    let mut chars = spec.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            continue;
        }
        match chars.next()? {
            'E' if "cCxXyY".contains(chars.next()?) => {}
            'O' if "deHImMSuUVwWy".contains(chars.next()?) => {}
            ch if "%ntAaBbCcDdeFGgHhIjmMpRrSTUuVwWXxYyZz".contains(ch) => {}
            _ => return None,
        }
    }
    let rendered = String::from_utf8_lossy(&strftime_bytes(spec, tm, Some(locale))).into_owned();
    let padding = width.saturating_sub(rendered.chars().count());
    let left = match align {
        '<' => 0,
        '^' => padding / 2,
        _ => padding,
    };
    let mut out = String::new();
    out.try_reserve(
        padding
            .checked_mul(fill.len_utf8())?
            .checked_add(rendered.len())?,
    )
    .ok()?;
    out.extend(std::iter::repeat_n(fill, left));
    out.push_str(&rendered);
    out.extend(std::iter::repeat_n(fill, padding - left));
    Some(out)
}

fn chrono_format(mut format: &str, tm: &libc::tm) -> Option<String> {
    let locale = Locale::from_environment()?;
    let mut out = String::with_capacity(format.len());
    let mut mode = None;
    while let Some(index) = format.find(['{', '}']) {
        out.push_str(&format[..index]);
        format = &format[index..];
        if let Some(rest) = format.strip_prefix("{{") {
            out.push('{');
            format = rest;
        } else if let Some(rest) = format.strip_prefix("}}") {
            out.push('}');
            format = rest;
        } else {
            let field = format.strip_prefix('{')?;
            let (field, rest) = field.split_once('}')?;
            let (id, spec) = field.split_once(':').unwrap_or((field, ""));
            match (mode, id) {
                (None, "") => mode = Some(true),
                (None | Some(false), "0") => mode = Some(false),
                _ => return None,
            }
            let field_out = chrono_field(spec, tm, locale.0.as_ptr())?;
            if out.len().saturating_add(field_out.len()) > MAX_STRFTIME_BYTES {
                return None;
            }
            out.push_str(&field_out);
            format = rest;
        }
    }
    if out.len().saturating_add(format.len()) > MAX_STRFTIME_BYTES {
        return None;
    }
    out.push_str(format);
    Some(out)
}

pub fn format_shows_seconds(format: &str) -> bool {
    let mut format = format.as_bytes();
    while let Some(at) = format.iter().position(|&byte| byte == b'%') {
        format = &format[at + 1..];
        if let Some(rest) = format.strip_prefix(b"%") {
            format = rest;
            continue;
        }
        let start = format
            .iter()
            .position(|byte| !b"-_0^#".contains(byte) && !byte.is_ascii_digit())
            .unwrap_or(format.len());
        format = &format[start..];
        if matches!(format.first(), Some(b'E' | b'O')) {
            format = &format[1..];
        }
        if let Some((&ch, rest)) = format.split_first() {
            if b"STXrcs".contains(&ch) {
                return true;
            }
            format = rest;
        }
    }
    false
}

fn format_clock(format: &str, seconds: i64, fields: Option<TimeFields>) -> String {
    if format.is_empty() {
        return String::new();
    }
    let normalized = format.replace("\\n", "\n");
    if let Some(fields) = fields {
        if let Some(rendered) = strftime_compat(&normalized, &fields, Some(seconds))
            .or_else(|| chrono_format(&normalized, &fields.tm))
        {
            return rendered;
        }
    }
    normalized
}

pub fn format_local_time(format: &str) -> String {
    format_local_unix_time(unix_seconds(SystemTime::now()), format)
}

pub fn is_valid_timezone(name: &str) -> bool {
    name.is_empty() || timezone::load(name).is_some()
}

pub fn format_timezone_unix_time(seconds: i64, format: &str, timezone: &str) -> String {
    let fields = TimeFields::in_timezone(seconds, timezone).or_else(|| TimeFields::local(seconds));
    format_clock(format, seconds, fields)
}

pub fn format_timezone_time(format: &str, timezone: &str) -> String {
    format_timezone_unix_time(unix_seconds(SystemTime::now()), format, timezone)
}

pub fn format_local_unix_time(seconds: i64, format: &str) -> String {
    format_clock(format, seconds, TimeFields::local(seconds))
}

pub fn format_iso_time(iso: &str, format: &str) -> String {
    let input = c_string(iso);
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::strptime(input.as_ptr(), c"%Y-%m-%dT%H:%M".as_ptr(), &mut tm) }.is_null() {
        return iso.to_owned();
    }
    let year = tm.tm_year + 1900;
    let day = timezone::days_from_civil(year, tm.tm_mon as u32 + 1, tm.tm_mday as u32);
    let wall_seconds = day * 86_400 + i64::from(tm.tm_hour) * 3600 + i64::from(tm.tm_min) * 60;
    tm.tm_isdst = -1;
    let (fields, seconds) = {
        let _lock = LOCAL_TIME.lock().expect("local time lock");
        let seconds = unsafe { libc::mktime(&mut tm) };
        (
            TimeFields::from_tm(tm),
            (seconds != -1).then_some(seconds as i64),
        )
    };
    let normalized = format.replace("\\n", "\n");
    strftime_compat(&normalized, &fields, seconds)
        .or_else(|| chrono_format(&normalized, &utc_tm(wall_seconds)?))
        .unwrap_or(normalized)
}

fn trunc_unix_seconds(time: SystemTime) -> i64 {
    (unix_nanos(time) / 1_000_000_000).clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

pub fn format_utc_time(time: SystemTime, format: &str) -> String {
    let seconds = trunc_unix_seconds(time);
    TimeFields::utc(seconds).map_or_else(String::new, |fields| {
        strftime_with_seconds(format, &fields, Some(seconds))
    })
}

pub fn locale_first_day_of_week() -> u32 {
    #[cfg(target_env = "gnu")]
    {
        const WEEK_1STDAY: libc::nl_item = 131174;
        const FIRST_WEEKDAY: libc::nl_item = 131176;
        let weekday = unsafe { libc::nl_langinfo(FIRST_WEEKDAY) }.cast::<u8>();
        let anchor = unsafe { libc::nl_langinfo(WEEK_1STDAY) } as usize as u32;
        if !weekday.is_null() && anchor > 0 {
            let offset = unsafe { *weekday };
            let year = (anchor / 10000) as i32;
            let month = (anchor / 100) % 100;
            let day = anchor % 100;
            if offset >= 1 && day >= 1 && day <= timezone::days_in_month(year, month) {
                let weekday = timezone::weekday_number(timezone::days_from_civil(year, month, day));
                return (weekday + u32::from(offset) - 1) % 7;
            }
        }
    }
    1
}

pub fn format_clock_time(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn format_file_time(time: Option<SystemTime>) -> String {
    time.and_then(|time| TimeFields::local(trunc_unix_seconds(time)))
        .map(|fields| format_strftime("%Y-%m-%d %H:%M", &fields))
        .filter(|formatted| !formatted.is_empty())
        .unwrap_or_else(|| tr("time.file.unknown"))
}

fn format_age_seconds(seconds: i64, calendar: Option<SystemTime>) -> String {
    match seconds.max(0) {
        0..=59 => tr("time.relative.just-now"),
        60..=3599 => trp("time.relative.minutes-ago", seconds / 60, &[]),
        3600..=86399 => trp("time.relative.hours-ago", seconds / 3600, &[]),
        seconds => {
            if seconds >= 7 * 86_400 {
                if let Some(fields) =
                    calendar.and_then(|time| TimeFields::local(trunc_unix_seconds(time)))
                {
                    let date = format_strftime("%b %e", &fields);
                    if !date.is_empty() {
                        return date;
                    }
                }
            }
            trp("time.relative.days-ago", seconds / 86_400, &[])
        }
    }
}

pub fn format_time_ago(time: SystemTime) -> String {
    let seconds = SystemTime::now()
        .duration_since(time)
        .map_or(0, |d| d.as_secs().min(i64::MAX as u64) as i64);
    format_age_seconds(seconds, Some(time))
}

pub fn format_elapsed_since(since: Instant) -> String {
    format_age_seconds(since.elapsed().as_secs().min(i64::MAX as u64) as i64, None)
}

pub fn format_duration(seconds: i64) -> String {
    let total = seconds.max(0) as u64;
    let units = [
        ("time.units.day", total / 86_400),
        ("time.units.hour", total / 3600 % 24),
        ("time.units.minute", total / 60 % 60),
    ];
    let parts: Vec<_> = units
        .into_iter()
        .filter(|&(_, count)| count > 0)
        .map(|(key, count)| trp(key, count as i64, &[]))
        .collect();
    match parts.as_slice() {
        [] => tr("time.duration.less-than-minute"),
        [only] => only.clone(),
        [first, second] => tr_with(
            "time.duration.two-parts",
            &[("first", first), ("second", second)],
        ),
        [first, second, third] => {
            let pairs: &[Pair<'_>] = &[("first", first), ("second", second), ("third", third)];
            tr_with("time.duration.three-parts", pairs)
        }
        _ => unreachable!("at most three duration units"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn failed_locale_lookup_never_creates_an_owned_handle() {
        assert!(Locale::from_raw(std::ptr::null_mut()).is_none());
    }

    #[test]
    fn detects_second_directives_and_ignores_literal_percents() {
        for format in [
            "{:%H:%M:%S}",
            "%T",
            "{:%X}",
            "%r",
            "{:%c}",
            "%s",
            "{:%OS}",
            "%EX",
            "%Ec",
            "%-S",
            "%_2S",
            "%%S %S",
            "%H:%M\\n%S",
        ] {
            assert!(format_shows_seconds(format), "{format}");
        }
        for format in [
            "",
            "{:%H:%M}",
            "%R",
            "%-I:%M %p",
            "%x",
            "%%S",
            "100%% %H",
            "%OH:%EM",
            "%",
            "%O",
        ] {
            assert!(!format_shows_seconds(format), "{format}");
        }
    }

    #[test]
    fn formats_named_timezones_chrono_compatibility_and_unix_seconds() {
        let stamp = 1_700_000_000;
        assert!(is_valid_timezone(""));
        assert!(is_valid_timezone("UTC"));
        assert!(!is_valid_timezone("Europe/Berln"));
        assert_eq!(
            format_timezone_unix_time(stamp, "%Y-%m-%d %T|%z|%Z", "Asia/Kathmandu"),
            "2023-11-15 03:58:20|+0545|+0545"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "{}", "Asia/Kathmandu"),
            "2023-11-15 03:58:20"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "{{{:%H:%M}}}\\n{:%s|%%s}", "UTC"),
            "{22:13}\n1700000000|%s"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "{0:*^22}", "UTC"),
            "*2023-11-14 22:13:20**"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "bad {name}", "UTC"),
            "bad {name}"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "{:1000000000}", "UTC"),
            "{:1000000000}"
        );
        let huge_repeat = "{0:*^40000}".repeat(4);
        assert_eq!(
            format_timezone_unix_time(stamp, &huge_repeat, "UTC"),
            huge_repeat
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "%~a|%%~a", "UTC"),
            "Tue|%~a"
        );
        assert_eq!(
            format_timezone_unix_time(stamp, "%s", "invalid"),
            format_local_unix_time(stamp, "%s")
        );
        assert_eq!(
            format_utc_time(UNIX_EPOCH + Duration::from_secs(stamp as u64), "%FT%TZ/%s"),
            "2023-11-14T22:13:20Z/1700000000"
        );
        assert_eq!(
            format_utc_time(UNIX_EPOCH - Duration::from_secs(1), "%%s:%s:%s"),
            "%s:-1:-1"
        );
    }

    #[test]
    fn formats_iso_clock_and_local_calendar() {
        assert_eq!(format_iso_time("invalid", "%F"), "invalid");
        assert_eq!(
            format_iso_time("2026-05-09T06:23:49+03:00", "{:%F %H:%M}"),
            "2026-05-09 06:23"
        );
        assert_eq!(
            format_iso_time("2026-05-09T06:23", "{}"),
            "2026-05-09 06:23:00"
        );
        assert_eq!(format_clock_time(-1), "0:00");
        assert_eq!(format_clock_time(60), "1:00");
        assert_eq!(format_clock_time(3661), "1:01:01");
        assert!(locale_first_day_of_week() < 7);
        assert_eq!(
            format_file_time(Some(UNIX_EPOCH)),
            format_local_unix_time(0, "%Y-%m-%d %H:%M")
        );
    }

    #[test]
    fn translates_duration_and_relative_age_at_all_thresholds() -> std::io::Result<()> {
        use crate::i18n::i18n_service::Service;
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("translations");
        std::fs::create_dir(&path)?;
        std::fs::write(
            path.join("en.json"),
            r#"{"time":{
            "duration":{"less-than-minute":"<1m","two-parts":"{first} {second}","three-parts":"{first} {second} {third}"},
            "relative":{"just-now":"just now","minutes-ago":"{count} min ago","minutes-ago-plural":"{count} min ago",
            "hours-ago":"{count} hr ago","days-ago":"{count} day ago","days-ago-plural":"{count} days ago"},
            "units":{"day":"{count} day","day-plural":"{count} days","hour":"{count} hour","hour-plural":"{count} hours",
            "minute":"{count} minute","minute-plural":"{count} minutes"},
            "file":{"unknown":"Unknown"}}}"#,
        )?;
        let mut catalog = Service::with_asset_root(temp.path());
        catalog.init("en");
        *Service::instance().write().expect("translations") = catalog;
        assert_eq!(format_duration(-1), "<1m");
        assert_eq!(format_duration(i64::MIN), "<1m");
        assert_eq!(format_duration(59), "<1m");
        assert_eq!(format_duration(60), "1 minute");
        assert_eq!(format_duration(7260), "2 hours 1 minute");
        assert_eq!(format_duration(90_060), "1 day 1 hour 1 minute");
        assert_eq!(format_age_seconds(-1, None), "just now");
        assert_eq!(format_age_seconds(60, None), "1 min ago");
        assert_eq!(format_age_seconds(3599, None), "59 min ago");
        assert_eq!(format_age_seconds(3600, None), "1 hr ago");
        assert_eq!(format_age_seconds(86_400, None), "1 day ago");
        assert_eq!(format_age_seconds(7 * 86_400, None), "7 days ago");
        assert_eq!(
            format_age_seconds(7 * 86_400, Some(UNIX_EPOCH)),
            format_local_unix_time(0, "%b %e")
        );
        assert_eq!(format_file_time(None), "Unknown");
        Ok(())
    }
}
