const MAX_SCAN_BYTES: usize = 2048;

const OTP_KEYWORDS: &[&str] = &[
    "code",
    "otp",
    "verification",
    "verify",
    "passcode",
    "one-time",
    "one time",
    "2fa",
    "mfa",
    "totp",
    "pin",
    "token",
    "auth",
    "login",
    "sign-in",
    "sign in",
    "security",
    "confirm",
];

const EXPLICIT_YEAR_CUES: &[&str] = &["code", "pin", "otp", "passcode", "totp", "is"];

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn is_ascii_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

fn contains_keyword(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for kw in OTP_KEYWORDS {
        let kb = kw.as_bytes();
        if kb.len() > bytes.len() {
            continue;
        }
        let mut start = 0usize;
        while let Some(rel) = lower[start..].find(kw) {
            let pos = start + rel;
            let end = pos + kb.len();
            let left_ok = pos == 0 || !is_ascii_word_byte(bytes[pos - 1]);
            let right_ok = end == bytes.len() || !is_ascii_word_byte(bytes[end]);
            if left_ok && right_ok {
                return true;
            }
            start = pos + 1;
        }
    }
    false
}

fn has_blocked_prefix(bytes: &[u8], start: usize, digit_len: usize) -> bool {
    if start == 0 {
        return false;
    }
    let prev = bytes[start - 1];
    if matches!(prev, b'$' | b'.' | b'/' | b'+') {
        return true;
    }
    if prev == b':' && start >= 2 && bytes[start - 2].is_ascii_digit() {
        return true;
    }
    if prev == b'#' && (digit_len == 6 || digit_len == 8) {
        return true;
    }
    if start >= 2 && bytes[start - 2] == 0xC2 && bytes[start - 1] == 0xA3 {
        return true;
    }
    if start >= 3
        && bytes[start - 3] == 0xE2
        && bytes[start - 2] == 0x82
        && bytes[start - 1] == 0xAC
    {
        return true;
    }
    false
}

fn has_blocked_suffix(bytes: &[u8], end: usize) -> bool {
    if end >= bytes.len() {
        return false;
    }
    let next = bytes[end];
    if next == b'%' {
        return true;
    }
    if matches!(next, b'.' | b':' | b'/')
        && end + 1 < bytes.len()
        && bytes[end + 1].is_ascii_digit()
    {
        return true;
    }
    if next == b'-'
        && end + 6 <= bytes.len()
        && bytes[end + 1].is_ascii_digit()
        && bytes[end + 2].is_ascii_digit()
        && bytes[end + 3] == b'-'
        && bytes[end + 4].is_ascii_digit()
        && bytes[end + 5].is_ascii_digit()
    {
        return true;
    }
    false
}

fn preceded_by_explicit_cue(text: &str, start: usize) -> bool {
    let mut end = start;
    let bytes = text.as_bytes();
    while end > 0
        && matches!(
            bytes[end - 1],
            b' ' | b'\t' | b'\n' | b'\r' | b':' | b'=' | b'-'
        )
    {
        end -= 1;
    }
    let mut word_start = end;
    while word_start > 0 && bytes[word_start - 1].is_ascii_alphabetic() {
        word_start -= 1;
    }
    if word_start == end {
        return false;
    }
    let word = text[word_start..end].to_ascii_lowercase();
    EXPLICIT_YEAR_CUES.iter().any(|cue| *cue == word)
}

fn is_url_span(bytes: &[u8], pos: usize) -> bool {
    let mut start = pos;
    while start > 0 && !bytes[start - 1].is_ascii_whitespace() {
        start -= 1;
    }
    let mut end = pos;
    while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
        end += 1;
    }
    bytes[start..end].windows(3).any(|w| w == b"://")
}

fn scan_candidates(text: &str, out: &mut Vec<String>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if bytes[i].is_ascii_alphabetic()
            && (i == 0 || !is_ascii_word_byte(bytes[i - 1]))
            && i + 2 < len
            && bytes[i + 1] == b'-'
            && bytes[i + 2].is_ascii_digit()
        {
            let d_start = i + 2;
            let mut d_end = d_start;
            while d_end < len && bytes[d_end].is_ascii_digit() {
                d_end += 1;
            }
            let d_len = d_end - d_start;
            let right_ok = d_end == len || !is_ascii_word_byte(bytes[d_end]);
            if (5..=8).contains(&d_len)
                && right_ok
                && !is_url_span(bytes, i)
                && !has_blocked_suffix(bytes, d_end)
            {
                if let Ok(code) = std::str::from_utf8(&bytes[d_start..d_end]) {
                    out.push(code.to_owned());
                }
                i = d_end;
                continue;
            }
        }

        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let end = i;
            let run_len = end - start;
            let left_ok = start == 0 || !is_ascii_word_byte(bytes[start - 1]);
            if !left_ok || is_url_span(bytes, start) {
                continue;
            }

            if run_len == 3
                && end + 4 <= len
                && matches!(bytes[end], b'-' | b' ')
                && bytes[end + 1].is_ascii_digit()
                && bytes[end + 2].is_ascii_digit()
                && bytes[end + 3].is_ascii_digit()
            {
                let g_end = end + 4;
                let right_ok = g_end == len || !is_ascii_word_byte(bytes[g_end]);
                let no_more_groups = g_end >= len
                    || !(bytes[g_end] == b'-'
                        && g_end + 1 < len
                        && bytes[g_end + 1].is_ascii_digit());
                if right_ok
                    && no_more_groups
                    && !has_blocked_prefix(bytes, start, 6)
                    && !has_blocked_suffix(bytes, g_end)
                {
                    let mut code = String::with_capacity(6);
                    if let (Ok(a), Ok(b)) = (
                        std::str::from_utf8(&bytes[start..end]),
                        std::str::from_utf8(&bytes[end + 1..g_end]),
                    ) {
                        code.push_str(a);
                        code.push_str(b);
                        out.push(code);
                    }
                    i = g_end;
                    continue;
                }
            }

            if run_len == 4
                && end + 5 <= len
                && bytes[end] == b'-'
                && bytes[end + 1].is_ascii_digit()
                && bytes[end + 2].is_ascii_digit()
                && bytes[end + 3].is_ascii_digit()
                && bytes[end + 4].is_ascii_digit()
            {
                let g_end = end + 5;
                let right_ok = g_end == len || !is_ascii_word_byte(bytes[g_end]);
                let no_more_groups = g_end >= len
                    || !(bytes[g_end] == b'-'
                        && g_end + 1 < len
                        && bytes[g_end + 1].is_ascii_digit());
                if right_ok
                    && no_more_groups
                    && !has_blocked_prefix(bytes, start, 8)
                    && !has_blocked_suffix(bytes, g_end)
                {
                    let mut code = String::with_capacity(8);
                    if let (Ok(a), Ok(b)) = (
                        std::str::from_utf8(&bytes[start..end]),
                        std::str::from_utf8(&bytes[end + 1..g_end]),
                    ) {
                        code.push_str(a);
                        code.push_str(b);
                        out.push(code);
                    }
                    i = g_end;
                    continue;
                }
            }

            let right_ok = end == len || !is_ascii_word_byte(bytes[end]);
            if !(4..=8).contains(&run_len) || !right_ok {
                continue;
            }
            if has_blocked_prefix(bytes, start, run_len) || has_blocked_suffix(bytes, end) {
                continue;
            }
            if start >= 4 && bytes[start - 1] == b'-' && bytes[start - 2].is_ascii_digit() {
                continue;
            }
            if let Ok(code) = std::str::from_utf8(&bytes[start..end]) {
                if run_len == 4 {
                    if let Ok(year) = code.parse::<u32>() {
                        if (1900..=2099).contains(&year) && !preceded_by_explicit_cue(text, start) {
                            continue;
                        }
                    }
                }
                out.push(code.to_owned());
            }
            continue;
        }

        i += 1;
    }
}

pub fn extract_otp_code(summary: &str, body: &str) -> Option<String> {
    let summary_s = truncate_utf8(summary, MAX_SCAN_BYTES);
    let body_s = truncate_utf8(body, MAX_SCAN_BYTES);
    if !contains_keyword(summary_s) && !contains_keyword(body_s) {
        return None;
    }
    let mut candidates = Vec::new();
    scan_candidates(body_s, &mut candidates);
    scan_candidates(summary_s, &mut candidates);
    if let Some(six) = candidates.iter().find(|c| c.len() == 6) {
        return Some(six.clone());
    }
    candidates.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::extract_otp_code;

    #[test]
    fn extracts_standard_and_grouped_otp_formats() {
        assert_eq!(
            extract_otp_code("GitHub", "Your verification code is 482910."),
            Some("482910".to_owned())
        );
        assert_eq!(
            extract_otp_code("Security alert", "Use 482-910 to verify your login"),
            Some("482910".to_owned())
        );
        assert_eq!(
            extract_otp_code("Sign in", "One-time passcode: 482 910"),
            Some("482910".to_owned())
        );
        assert_eq!(
            extract_otp_code("Google", "G-938271 is your Google verification code."),
            Some("938271".to_owned())
        );
        assert_eq!(
            extract_otp_code("Bank", "Your PIN is 8492 for this login"),
            Some("8492".to_owned())
        );
        assert_eq!(
            extract_otp_code("Auth", "Your TOTP token is 12345678"),
            Some("12345678".to_owned())
        );
        assert_eq!(
            extract_otp_code("Auth", "Your 2FA code is 1234-5678"),
            Some("12345678".to_owned())
        );
        assert_eq!(
            extract_otp_code("Auth", "Code:482910"),
            Some("482910".to_owned())
        );
        assert_eq!(
            extract_otp_code("Login", "OTP:123456"),
            Some("123456".to_owned())
        );
    }

    #[test]
    fn prefers_six_digit_code_over_other_lengths() {
        assert_eq!(
            extract_otp_code(
                "Login verification",
                "Device 8492 requested sign-in. Enter code 739104 within 5 min."
            ),
            Some("739104".to_owned())
        );
    }

    #[test]
    fn rejects_non_otp_false_positives() {
        assert_eq!(
            extract_otp_code("Delivery", "Order 482910 has shipped!"),
            None
        );
        assert_eq!(
            extract_otp_code("Security update", "Scheduled for 2026-12-08 at 14:30"),
            None
        );
        assert_eq!(
            extract_otp_code("Confirm login", "Meeting at 14:3000"),
            None
        );
        assert_eq!(
            extract_otp_code("Verify receipt", "Total charged: $1999 (100%)"),
            None
        );
        assert_eq!(
            extract_otp_code(
                "Verify account",
                "Open https://example.com/verify/123456 to continue"
            ),
            None
        );
        assert_eq!(
            extract_otp_code("Auth token", "Color #482910 and hex 0x482910"),
            None
        );
        assert_eq!(
            extract_otp_code("Confirm code", "Too short 123 or too long 123456789"),
            None
        );
        assert_eq!(
            extract_otp_code("Security notice", "Copyright 2026 all rights reserved"),
            None
        );
        assert_eq!(
            extract_otp_code("Login pin", "Your PIN is 2026"),
            Some("2026".to_owned())
        );
    }
}
