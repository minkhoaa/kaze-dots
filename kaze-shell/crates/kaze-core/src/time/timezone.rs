use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone)]
pub(super) struct ZoneInfo {
    pub(super) offset: i32,
    pub(super) dst: bool,
    pub(super) abbreviation: CString,
}

pub(super) struct Zone {
    transitions: Vec<(i64, u8)>,
    types: Vec<ZoneInfo>,
    future: Option<PosixZone>,
}

static ZONES: LazyLock<Mutex<HashMap<PathBuf, Arc<Zone>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn load(name: &str) -> Option<Arc<Zone>> {
    let relative = Path::new(name);
    if name.is_empty()
        || name
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        || matches!(name, "localtime" | "posixrules")
        || name.starts_with("right/")
        || name.starts_with("posix/")
    {
        return None;
    }
    let root = std::env::var_os("TZDIR")
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("/usr/share/zoneinfo"), PathBuf::from);
    let path = root.join(relative);
    let mut cache = ZONES.lock().expect("timezone cache lock");
    if let Some(zone) = cache.get(&path) {
        return Some(zone.clone());
    }
    let bytes =
        crate::util::file_utils::read_regular_file_bounded(&path, 1024 * 1024, false).ok()?;
    let zone = Arc::new(Zone::parse(&bytes)?);
    if cache.len() < 1024 {
        cache.insert(path, Arc::clone(&zone));
    }
    Some(zone)
}

#[derive(Clone, Copy)]
struct Header {
    wide: bool,
    ut_flags: usize,
    std_flags: usize,
    leaps: usize,
    transitions: usize,
    types: usize,
    chars: usize,
}

impl Header {
    fn parse(data: &[u8]) -> Option<Self> {
        let header = data.get(..44)?;
        if &header[..4] != b"TZif" {
            return None;
        }
        let wide = match header[4] {
            0 => false,
            b'2' | b'3' | b'4' => true,
            _ => return None,
        };
        let mut counts = header[20..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| u32::from_be_bytes(*bytes) as usize);
        Some(Self {
            wide,
            ut_flags: counts.next()?,
            std_flags: counts.next()?,
            leaps: counts.next()?,
            transitions: counts.next()?,
            types: counts.next()?,
            chars: counts.next()?,
        })
    }

    fn len(self, width: usize) -> Option<usize> {
        self.transitions
            .checked_mul(width + 1)?
            .checked_add(self.types.checked_mul(6)?)?
            .checked_add(self.chars)?
            .checked_add(self.leaps.checked_mul(width + 4)?)?
            .checked_add(self.std_flags)?
            .checked_add(self.ut_flags)
    }
}

impl Zone {
    fn parse(data: &[u8]) -> Option<Self> {
        let first = Header::parse(data)?;
        let (header, data, width) = if first.wide {
            let next = data.get(44usize.checked_add(first.len(4)?)?..)?;
            (Header::parse(next)?, next.get(44..)?, 8)
        } else {
            (first, data.get(44..)?, 4)
        };
        if !(1..=256).contains(&header.types) || header.chars == 0 {
            return None;
        }
        let (block, tail) = data.split_at_checked(header.len(width)?)?;
        let (times, rest) = block.split_at_checked(header.transitions.checked_mul(width)?)?;
        let (indices, rest) = rest.split_at_checked(header.transitions)?;
        let (definitions, rest) = rest.split_at_checked(header.types.checked_mul(6)?)?;
        let abbreviations = rest.get(..header.chars)?;
        let mut transitions = Vec::with_capacity(header.transitions);
        for (time, &index) in times.chunks_exact(width).zip(indices) {
            let time = if width == 8 {
                i64::from_be_bytes(time.try_into().ok()?)
            } else {
                i64::from(i32::from_be_bytes(time.try_into().ok()?))
            };
            if usize::from(index) >= header.types
                || transitions.last().is_some_and(|&(prev, _)| prev >= time)
            {
                return None;
            }
            transitions.push((time, index));
        }
        let mut types = Vec::with_capacity(header.types);
        for bytes in definitions.as_chunks::<6>().0 {
            let offset = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let abbreviation =
                CStr::from_bytes_until_nul(abbreviations.get(usize::from(bytes[5])..)?)
                    .ok()?
                    .to_owned();
            types.push(ZoneInfo {
                offset,
                dst: bytes[4] != 0,
                abbreviation,
            });
        }
        let future = tail
            .strip_prefix(b"\n")
            .and_then(|tail| tail.split(|&byte| byte == b'\n').next())
            .and_then(PosixZone::parse);
        Some(Self {
            transitions,
            types,
            future,
        })
    }

    pub(super) fn info_at(&self, time: i64) -> &ZoneInfo {
        let index = self.transitions.partition_point(|&(at, _)| at <= time);
        if index == self.transitions.len()
            && self.transitions.last().is_none_or(|&(at, _)| at < time)
        {
            if let Some(future) = &self.future {
                return future.info_at(time);
            }
        }
        let ty = index
            .checked_sub(1)
            .map_or(0, |index| self.transitions[index].1);
        &self.types[usize::from(ty)]
    }
}

struct PosixZone {
    standard: ZoneInfo,
    daylight: Option<Daylight>,
}

struct Daylight {
    info: ZoneInfo,
    start: Rule,
    end: Rule,
}

#[derive(Clone, Copy)]
enum Day {
    Julian(u32),
    ZeroBased(u32),
    Weekday { month: u32, week: u32, weekday: u32 },
}

#[derive(Clone, Copy)]
enum Base {
    Wall,
    Standard,
    Utc,
}

#[derive(Clone, Copy)]
struct Rule {
    day: Day,
    clock: i32,
    base: Base,
}

impl PosixZone {
    fn parse(data: &[u8]) -> Option<Self> {
        let mut parser = Parser(data);
        let abbreviation = parser.abbreviation()?;
        let offset = parser.clock(24)?.checked_neg()?;
        let standard = ZoneInfo {
            offset,
            dst: false,
            abbreviation,
        };
        if parser.0.is_empty() {
            return Some(Self {
                standard,
                daylight: None,
            });
        }

        let abbreviation = parser.abbreviation()?;
        let summer_offset = if parser.0.first() == Some(&b',') {
            offset + 3600
        } else {
            parser.clock(24)?.checked_neg()?
        };
        parser.consume(b',')?;
        let start = parser.rule()?;
        parser.consume(b',')?;
        let end = parser.rule()?;
        if !parser.0.is_empty() {
            return None;
        }
        Some(Self {
            standard,
            daylight: Some(Daylight {
                info: ZoneInfo {
                    offset: summer_offset,
                    dst: summer_offset != offset,
                    abbreviation,
                },
                start,
                end,
            }),
        })
    }

    fn info_at(&self, time: i64) -> &ZoneInfo {
        let Some(daylight) = &self.daylight else {
            return &self.standard;
        };
        let Some(tm) = utc_tm(time.saturating_add(i64::from(self.standard.offset))) else {
            return &self.standard;
        };
        let Some(year) = tm.tm_year.checked_add(1900) else {
            return &self.standard;
        };
        let begin = daylight
            .start
            .transition(year, self.standard.offset, self.standard.offset);
        let end = daylight
            .end
            .transition(year, self.standard.offset, daylight.info.offset);
        let active = if begin <= end {
            time >= begin && time < end
        } else {
            time >= begin || time < end
        };
        if active {
            &daylight.info
        } else {
            &self.standard
        }
    }
}

impl Rule {
    fn transition(self, year: i32, standard: i32, previous: i32) -> i64 {
        let offset = match self.base {
            Base::Wall => previous,
            Base::Standard => standard,
            Base::Utc => 0,
        };
        let day = match self.day {
            Day::Julian(day) => {
                days_from_civil(year, 1, 1)
                    + i64::from(day - 1 + u32::from(day >= 60 && leap_year(year)))
            }
            Day::ZeroBased(day) => days_from_civil(year, 1, 1) + i64::from(day),
            Day::Weekday {
                month,
                week,
                weekday,
            } => {
                let start = days_from_civil(year, month, 1);
                let start_weekday = weekday_number(start);
                let mut delta = (weekday + 7 - start_weekday) % 7 + (week - 1) * 7;
                if delta >= days_in_month(year, month) {
                    delta -= 7;
                }
                start + i64::from(delta)
            }
        };
        day * 86_400 + i64::from(self.clock) - i64::from(offset)
    }
}

struct Parser<'a>(&'a [u8]);

impl Parser<'_> {
    fn consume(&mut self, byte: u8) -> Option<()> {
        self.0 = self.0.strip_prefix(&[byte])?;
        Some(())
    }

    fn number(&mut self, minimum: u32, maximum: u32) -> Option<u32> {
        let n = self.0.iter().take_while(|b| b.is_ascii_digit()).count();
        let (digits, rest) = self.0.split_at(n);
        let value = std::str::from_utf8(digits).ok()?.parse().ok()?;
        if !(minimum..=maximum).contains(&value) {
            return None;
        }
        self.0 = rest;
        Some(value)
    }

    fn abbreviation(&mut self) -> Option<CString> {
        let quoted = self.consume(b'<').is_some();
        let n = self
            .0
            .iter()
            .take_while(|&&b| {
                if quoted {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-')
                } else {
                    b.is_ascii_alphabetic()
                }
            })
            .count();
        if n < 3 {
            return None;
        }
        let (value, rest) = self.0.split_at(n);
        self.0 = rest;
        if quoted {
            self.consume(b'>')?;
        }
        CString::new(value).ok()
    }

    fn clock(&mut self, hours_max: u32) -> Option<i32> {
        let sign = if self.consume(b'-').is_some() {
            -1
        } else {
            self.consume(b'+');
            1
        };
        let mut seconds = self.number(0, hours_max)? * 3600;
        if self.consume(b':').is_some() {
            seconds += self.number(0, 59)? * 60;
            if self.consume(b':').is_some() {
                seconds += self.number(0, 59)?;
            }
        }
        Some(sign * seconds as i32)
    }

    fn rule(&mut self) -> Option<Rule> {
        let day = if self.consume(b'M').is_some() {
            let month = self.number(1, 12)?;
            self.consume(b'.')?;
            let week = self.number(1, 5)?;
            self.consume(b'.')?;
            Day::Weekday {
                month,
                week,
                weekday: self.number(0, 6)?,
            }
        } else if self.consume(b'J').is_some() {
            Day::Julian(self.number(1, 365)?)
        } else {
            Day::ZeroBased(self.number(0, 365)?)
        };
        let mut base = Base::Wall;
        let clock = if self.consume(b'/').is_some() {
            let clock = self.clock(167)?;
            if let Some((&ch, rest)) = self.0.split_first() {
                let suffix = match ch {
                    b'w' => Some(Base::Wall),
                    b's' => Some(Base::Standard),
                    b'u' | b'g' | b'z' => Some(Base::Utc),
                    _ => None,
                };
                if let Some(suffix) = suffix {
                    base = suffix;
                    self.0 = rest;
                }
            }
            clock
        } else {
            7200
        };
        Some(Rule { day, clock, base })
    }
}

pub(super) fn leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

pub(super) fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap_year(year)),
        _ => 0,
    }
}

pub(super) fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let month = i64::from(month) + if month > 2 { -3 } else { 9 };
    let doy = (153 * month + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub(super) fn weekday_number(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

pub(super) fn utc_tm(time: i64) -> Option<libc::tm> {
    let raw = libc::time_t::try_from(time).ok()?;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    let converted = unsafe { libc::gmtime_r(&raw, tm.as_mut_ptr()) };
    (!converted.is_null()).then(|| unsafe { tm.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_historical_transitions_and_future_posix_dst() {
        let berlin = load("Europe/Berlin").expect("zone");
        let at = |year, month, day| days_from_civil(year, month, day) * 86_400;
        assert_eq!(berlin.info_at(at(2025, 1, 1)).offset, 3600);
        assert_eq!(berlin.info_at(at(2025, 7, 1)).offset, 7200);
        assert_eq!(
            berlin.info_at(at(2300, 1, 1)).abbreviation.as_bytes(),
            b"CET"
        );
        assert_eq!(
            berlin.info_at(at(2300, 7, 1)).abbreviation.as_bytes(),
            b"CEST"
        );
        let sydney = load("Australia/Sydney").expect("zone");
        assert_eq!(sydney.info_at(at(2300, 1, 1)).offset, 39_600);
        assert_eq!(sydney.info_at(at(2300, 7, 1)).offset, 36_000);
        assert!(load("../localtime").is_none());
        assert!(load("zone.tab").is_none());
        assert!(load("Europe/./Berlin").is_none());
        assert!(Zone::parse(b"TZif").is_none());
    }

    #[test]
    fn posix_rules_handle_leap_days_last_week_and_clock_base() {
        let posix = PosixZone::parse(b"EST5EDT,J60/2u,M11.5.0/1s").expect("POSIX zone");
        let first = days_from_civil(2024, 3, 1) * 86_400 + 7200;
        assert_eq!(posix.info_at(first - 1).abbreviation.as_bytes(), b"EST");
        assert_eq!(posix.info_at(first).abbreviation.as_bytes(), b"EDT");
        let last = days_from_civil(2024, 11, 24) * 86_400 + 6 * 3600;
        assert_eq!(posix.info_at(last - 1).abbreviation.as_bytes(), b"EDT");
        assert_eq!(posix.info_at(last).abbreviation.as_bytes(), b"EST");
    }
}
