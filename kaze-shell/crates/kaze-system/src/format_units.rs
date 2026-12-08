const MIB_PER_GIB: f64 = 1024.0;
const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const KB: f64 = 1_000.0;
const MB: f64 = 1_000_000.0;
const GB: f64 = 1_000_000_000.0;
const TB: f64 = 1_000_000_000_000.0;
pub const MIN_COMPACT_BYTE_RATE_DECIMAL_PLACES: i32 = 0;
pub const MAX_COMPACT_BYTE_RATE_DECIMAL_PLACES: i32 = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DecimalByteRateUnit {
    #[default]
    Auto,
    Kilobytes,
    Megabytes,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ByteRateLabelStyle {
    #[default]
    Full,
    Compact,
}

fn fixed(value: f64, precision: usize) -> String {
    if value.is_finite() {
        format!("{value:.precision$}")
    } else {
        format!(
            "{}{value:.precision$}",
            if value.is_nan() && value.is_sign_negative() {
                "-"
            } else {
                ""
            }
        )
        .to_ascii_uppercase()
    }
}

pub fn format_binary_mib(mib: u64) -> String {
    if mib >= MIB_PER_GIB as u64 {
        format_binary_mib_as_gib(mib)
    } else {
        format!("{mib} MiB")
    }
}

pub fn format_binary_mib_as_gib(mib: u64) -> String {
    format!("{:.1} GiB", mib as f64 / MIB_PER_GIB)
}

pub fn format_binary_mib_usage_as_gib(used: u64, total: u64) -> String {
    format!(
        "{:.1} / {:.1} GiB",
        used as f64 / MIB_PER_GIB,
        total as f64 / MIB_PER_GIB
    )
}

pub fn format_binary_bytes_as_gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / BYTES_PER_GIB)
}

pub fn format_decimal_bytes_usage(used: f64, total: f64) -> String {
    let (unit, suffix) = if total >= TB { (TB, "TB") } else { (GB, "GB") };
    format!(
        "{} / {} {suffix}",
        fixed(used / unit, 1),
        fixed(total / unit, 1)
    )
}

pub fn decimal_byte_rate_unit_from_string(value: &str) -> DecimalByteRateUnit {
    match value {
        "kb" => DecimalByteRateUnit::Kilobytes,
        "mb" => DecimalByteRateUnit::Megabytes,
        _ => DecimalByteRateUnit::Auto,
    }
}

pub fn format_decimal_bytes_per_second(
    bytes: f64,
    unit: DecimalByteRateUnit,
    style: ByteRateLabelStyle,
    compact_places: i32,
) -> String {
    let (divisor, full, compact) = match unit {
        DecimalByteRateUnit::Kilobytes => (KB, "kB/s", "k"),
        DecimalByteRateUnit::Megabytes => (MB, "MB/s", "M"),
        DecimalByteRateUnit::Auto if bytes >= GB => (GB, "GB/s", "G"),
        DecimalByteRateUnit::Auto if bytes >= MB => (MB, "MB/s", "M"),
        DecimalByteRateUnit::Auto if bytes >= KB => (KB, "kB/s", "k"),
        DecimalByteRateUnit::Auto => (1.0, "B/s", "B"),
    };
    match style {
        ByteRateLabelStyle::Full => format!(
            "{} {full}",
            fixed(bytes / divisor, usize::from(divisor != 1.0))
        ),
        ByteRateLabelStyle::Compact => {
            let places = if divisor == 1.0 {
                0
            } else {
                compact_places.clamp(
                    MIN_COMPACT_BYTE_RATE_DECIMAL_PLACES,
                    MAX_COMPACT_BYTE_RATE_DECIMAL_PLACES,
                ) as usize
            };
            format!("{}{compact}", fixed(bytes / divisor, places))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_binary_and_decimal_scales_distinct() {
        assert_eq!(format_binary_mib(1023), "1023 MiB");
        assert_eq!(format_binary_mib(1024), "1.0 GiB");
        assert_eq!(format_binary_mib_usage_as_gib(512, 2048), "0.5 / 2.0 GiB");
        assert_eq!(
            format_decimal_bytes_usage(1.35 * TB, 2.0 * TB),
            "1.4 / 2.0 TB"
        );
    }

    #[test]
    fn formats_byte_rate_and_clamps_precision() {
        use ByteRateLabelStyle::{Compact, Full};
        use DecimalByteRateUnit::{Auto, Megabytes};
        assert_eq!(
            format_decimal_bytes_per_second(620.4, Auto, Full, 1),
            "620 B/s"
        );
        assert_eq!(
            format_decimal_bytes_per_second(6_208.4, Auto, Compact, 99),
            "6.208k"
        );
        assert_eq!(
            format_decimal_bytes_per_second(620_000.0, Megabytes, Full, 1),
            "0.6 MB/s"
        );
        assert_eq!(
            format_decimal_bytes_per_second(2.3 * GB, Auto, Full, 1),
            "2.3 GB/s"
        );
    }
}
