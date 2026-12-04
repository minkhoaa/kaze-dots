use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub total: u64,
    pub idle: u64,
}

pub fn parse_line(line: &str, expected_label: &str) -> Option<Totals> {
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != expected_label {
        return None;
    }
    let parse_counter = |field: &str| {
        let bytes = field.as_bytes();
        let (negative, digits) = match bytes.first() {
            Some(b'-') => (true, &bytes[1..]),
            Some(b'+') => (false, &bytes[1..]),
            _ => (false, bytes),
        };
        if digits.is_empty() {
            return None;
        }
        let mut value = 0u64;
        let mut overflow = false;
        for digit in digits {
            if !digit.is_ascii_digit() {
                return None;
            }
            let Some(next) = value
                .checked_mul(10)
                .and_then(|value| value.checked_add(u64::from(*digit - b'0')))
            else {
                overflow = true;
                value = u64::MAX;
                continue;
            };
            value = next;
        }
        Some((
            if negative && !overflow {
                value.wrapping_neg()
            } else {
                value
            },
            overflow,
        ))
    };
    let mut counters = [0u64; 8];
    for counter in &mut counters[..4] {
        let (value, overflow) = parse_counter(fields.next()?)?;
        if overflow {
            return None;
        }
        *counter = value;
    }
    for (counter, field) in counters[4..].iter_mut().zip(fields) {
        let Some((value, overflow)) = parse_counter(field) else {
            break;
        };
        *counter = value;
        if overflow {
            break;
        }
    }
    Some(Totals {
        total: counters.into_iter().fold(0u64, u64::wrapping_add),
        idle: counters[3].wrapping_add(counters[4]),
    })
}

pub fn usage_between(previous: Totals, current: Totals) -> Option<f64> {
    let total = current.total.checked_sub(previous.total)?;
    if total == 0 {
        return None;
    }
    let idle = current.idle.saturating_sub(previous.idle);
    Some((100.0 * (1.0 - idle as f64 / total as f64)).clamp(0.0, 100.0))
}

pub fn read_totals(path: &Path) -> Option<Totals> {
    let line = BufReader::new(File::open(path).ok()?)
        .lines()
        .next()?
        .ok()?;
    parse_line(&line, "cpu")
}

pub fn read_core_totals(path: &Path) -> Option<Vec<Totals>> {
    let mut totals = Vec::new();
    for line in BufReader::new(File::open(path).ok()?).lines() {
        let line = line.ok()?;
        let label = line.split_once(' ').map_or("", |(label, _)| label);
        if label == "cpu" {
            continue;
        }
        if !label
            .strip_prefix("cpu")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            break;
        }
        totals.push(parse_line(&line, label)?);
    }
    (!totals.is_empty()).then_some(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn totals_exclude_guests_and_reject_bad_mandatory_values() {
        assert_eq!(
            parse_line("cpu 1 2 3 4 5 6 7 8 90 100", "cpu"),
            Some(Totals { total: 36, idle: 9 })
        );
        assert_eq!(
            parse_line("cpu 1 2 3 4 bad 6", "cpu"),
            Some(Totals { total: 10, idle: 4 })
        );
        assert_eq!(parse_line("cpu 1 2 bad 4", "cpu"), None);
        assert_eq!(parse_line("cpu0 1 2 3 4", "cpu"), None);
    }

    #[test]
    fn reads_noncontinuous_cores_and_clamps_usage() {
        let mut stat = tempfile::NamedTempFile::new().expect("fixture file");
        write!(
            stat,
            "cpu 7 0 0 10\ncpu0 3 0 0 10\ncpu3 4 0 0 8\nintr 5\ncpu5 7 0 0 3\n"
        )
        .expect("write stat");
        let cores = read_core_totals(stat.path()).expect("parse cores");
        assert_eq!(
            cores,
            [
                Totals {
                    total: 13,
                    idle: 10
                },
                Totals { total: 12, idle: 8 }
            ]
        );
        assert_eq!(usage_between(cores[1], cores[0]), Some(0.0));
        assert_eq!(usage_between(cores[0], cores[1]), None);
        assert_eq!(
            usage_between(cores[0], Totals { total: 16, idle: 1 }),
            Some(100.0)
        );
    }
}
