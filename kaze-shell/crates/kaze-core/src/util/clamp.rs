use std::collections::HashSet;
use std::panic::Location;
use std::sync::{LazyLock, Mutex};

use crate::core::log::log_warn;

#[track_caller]
pub fn clamp_ordered<T: PartialOrd + std::fmt::Display>(value: T, lo: T, hi: T) -> T {
    if lo <= hi {
        if value < lo {
            lo
        } else if value > hi {
            hi
        } else {
            value
        }
    } else {
        report_inverted_clamp(&lo, &hi, Location::caller());
        lo
    }
}

fn report_inverted_clamp(
    lo: &impl std::fmt::Display,
    hi: &impl std::fmt::Display,
    location: &'static Location<'static>,
) {
    static SEEN: LazyLock<Mutex<HashSet<(&str, u32)>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    let file = location.file();
    let line = location.line();
    if SEEN
        .lock()
        .expect("clamp warning lock")
        .insert((file, line))
    {
        log_warn(format_args!(
            "clampOrdered: inverted range at {file}:{line} (lo={lo}, hi={hi}); returning lo. Fix the bounds math at this site."
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_ordered_bounds_and_prefers_lower_on_inversion() {
        assert_eq!(clamp_ordered(1, 2, 5), 2);
        assert_eq!(clamp_ordered(6, 2, 5), 5);
        assert_eq!(clamp_ordered(3, 2, 5), 3);
        assert_eq!(clamp_ordered(3, 5, 2), 5);
        assert!(clamp_ordered(f64::NAN, 1.0, 3.0).is_nan());
        assert_eq!(clamp_ordered(2.0, 1.0, f64::NAN), 1.0);
    }
}
