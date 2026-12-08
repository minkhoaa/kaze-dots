pub fn parse_window_address(value: &str) -> Option<u64> {
    let digits = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

pub fn format_window_address(address: u64) -> String {
    format!("{address:x}")
}

pub fn normalize_window_id(value: &str) -> Option<String> {
    parse_window_address(value).map(format_window_address)
}

pub fn window_ids_equal(left: &str, right: &str) -> bool {
    parse_window_address(left).is_some_and(|value| parse_window_address(right) == Some(value))
}
