use kaze_core::util::string_utils::{parse_dot_decimal, split_whitespace};

pub fn split_words(text: &str) -> Vec<String> {
    split_whitespace(text)
}

pub fn parse_normalized_or_percent_default(token: &str) -> Option<f32> {
    parse_normalized_or_percent(token, 100.0)
}

pub fn parse_normalized_or_percent(token: &str, max_percent: f32) -> Option<f32> {
    if !max_percent.is_finite() || max_percent < 0.0 {
        return None;
    }
    let (value, is_percent) = match token.strip_suffix('%') {
        Some(stripped) => (stripped, true),
        None => (token, false),
    };
    if value.is_empty() {
        return None;
    }

    let amount = parse_dot_decimal::<f32>(value)?;
    if amount.is_sign_negative() {
        return None;
    }
    if is_percent || !value.contains('.') {
        if amount > max_percent {
            return None;
        }
        return Some(amount / 100.0);
    }

    if (0.0..=1.0).contains(&amount) {
        return Some(amount);
    }
    if amount > 1.0 && amount <= max_percent {
        return Some(amount / 100.0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percent_integer_and_normalized_decimals() {
        assert_eq!(split_words("  foo\tbar\nbaz "), vec!["foo", "bar", "baz"]);
        assert_eq!(parse_normalized_or_percent_default("50%"), Some(0.5));
        assert_eq!(parse_normalized_or_percent_default("50"), Some(0.5));
        assert_eq!(parse_normalized_or_percent_default("0.25"), Some(0.25));
        assert_eq!(parse_normalized_or_percent_default("1.0"), Some(1.0));
        assert_eq!(parse_normalized_or_percent_default("75.5"), Some(0.755));
        assert_eq!(parse_normalized_or_percent("150%", 150.0), Some(1.5));
        assert_eq!(parse_normalized_or_percent_default("101%"), None);
        assert_eq!(parse_normalized_or_percent_default("-1"), None);
        assert_eq!(parse_normalized_or_percent_default("%"), None);
        assert_eq!(parse_normalized_or_percent_default(""), None);
    }

    #[test]
    fn percent_limits_depend_on_the_token_spelling() {
        assert_eq!(parse_normalized_or_percent("1", 50.0), Some(0.01));
        assert_eq!(parse_normalized_or_percent("1.0", 50.0), Some(1.0));
        assert_eq!(parse_normalized_or_percent("1.0%", 50.0), Some(0.01));
        assert_eq!(parse_normalized_or_percent("50.5", 50.0), None);
        assert_eq!(parse_normalized_or_percent_default("1e-1"), Some(0.001));
        assert_eq!(parse_normalized_or_percent_default("1.0e-1"), Some(0.1));
    }

    #[test]
    fn keeps_ipc_whitespace_and_decimal_rules() {
        assert_eq!(
            split_words("font\u{a0}name\x0bnext\x0cword"),
            ["font\u{a0}name", "next", "word"]
        );
        assert_eq!(parse_normalized_or_percent_default(" 25 %"), Some(0.25));
        for invalid in [
            "25% ", "25%%", "+25", "10,5", "NaN", "inf", "-inf", "infinity", "-0", "-0.0", "-0%",
            "1e-100",
        ] {
            assert_eq!(
                parse_normalized_or_percent_default(invalid),
                None,
                "{invalid}"
            );
        }
        assert_eq!(parse_normalized_or_percent("50%", f32::NAN), None);
        assert_eq!(parse_normalized_or_percent("50%", f32::INFINITY), None);
        assert_eq!(parse_normalized_or_percent("50%", -10.0), None);
        assert_eq!(parse_normalized_or_percent("0.0", 0.0), Some(0.0));
        assert_eq!(parse_normalized_or_percent("0%", 0.0), Some(0.0));
    }
}
