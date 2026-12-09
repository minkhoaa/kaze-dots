use std::cmp::Ordering;
use std::fmt::Write;
use std::io::Read;

use super::unicode_data::{CASEFOLD, COMBINING_CLASS, COMPOSE, DECOMPOSE};

fn is_space(ch: char) -> bool {
    ch.is_ascii_whitespace() || ch == '\x0b'
}

pub fn trim_left_view(text: &str) -> &str {
    text.trim_start_matches(is_space)
}
pub fn trim_right_view(text: &str) -> &str {
    text.trim_end_matches(is_space)
}
pub fn trim_view(text: &str) -> &str {
    text.trim_matches(is_space)
}
pub fn trim(text: &str) -> String {
    trim_view(text).to_owned()
}

pub fn window_title_single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split(is_space).filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

pub trait DotDecimal: std::str::FromStr + PartialEq + Default {
    fn is_finite(&self) -> bool;
}

impl DotDecimal for f32 {
    fn is_finite(&self) -> bool {
        f32::is_finite(*self)
    }
}

impl DotDecimal for f64 {
    fn is_finite(&self) -> bool {
        f64::is_finite(*self)
    }
}

pub fn parse_dot_decimal<T: DotDecimal>(text: &str) -> Option<T> {
    let text = trim_view(text);
    if text.starts_with('+') {
        return None;
    }
    let parsed = text.parse::<T>().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
    let underflow =
        parsed == T::default() && mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9'));
    (!underflow).then_some(parsed)
}

pub fn format_dot_decimal(value: f64) -> String {
    if !value.is_finite() {
        return special_decimal(value);
    }
    let sci = format!("{value:e}");
    let Some((mantissa, exponent)) = sci.split_once('e') else {
        return sci;
    };
    let exponent = exponent.parse::<i32>().expect("formatted decimal exponent");
    let scientific = format!("{mantissa}e{exponent:+03}");
    let fixed = value.to_string();
    if scientific.len() < fixed.len() {
        scientific
    } else if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        fixed
    }
}

fn special_decimal(value: f64) -> String {
    if value.is_nan() {
        if value.is_sign_negative() {
            "-nan".into()
        } else {
            "nan".into()
        }
    } else {
        value.to_string()
    }
}

pub fn format_fixed_dot_decimal(value: f64, precision: i32) -> String {
    if !value.is_finite() {
        return special_decimal(value);
    }
    let precision = if precision < 0 { 6 } else { precision as usize };
    if precision >= 63 {
        return String::new();
    }
    let formatted = format!("{value:.precision$}");
    if formatted.len() <= 64 {
        formatted
    } else {
        String::new()
    }
}

pub fn to_lower(text: &str) -> String {
    text.to_ascii_lowercase()
}
pub fn to_lower_in_place(text: &mut str) {
    text.make_ascii_lowercase();
}
pub fn equals_insensitive(lhs: &str, rhs: &str) -> bool {
    lhs.eq_ignore_ascii_case(rhs)
}

pub fn contains_insensitive(haystack: &str, needle: &str) -> bool {
    !needle.is_empty()
        && haystack
            .as_bytes()
            .windows(needle.len())
            .any(|part| part.eq_ignore_ascii_case(needle.as_bytes()))
}

fn lookup<T: Copy>(table: &[(char, T)], ch: char) -> Option<T> {
    table
        .binary_search_by_key(&ch, |&(key, _)| key)
        .ok()
        .map(|index| table[index].1)
}

const HANGUL_BASE: u32 = 0xac00;
const LEADING_BASE: u32 = 0x1100;
const VOWEL_BASE: u32 = 0x1161;
const TRAILING_BASE: u32 = 0x11a7;
const VOWELS: u32 = 21;
const TRAILINGS: u32 = 28;
const SYLLABLES: u32 = 19 * VOWELS * TRAILINGS;

fn compose_pair(first: char, second: char) -> Option<char> {
    let (a, b) = (first as u32, second as u32);
    if (LEADING_BASE..LEADING_BASE + 19).contains(&a)
        && (VOWEL_BASE..VOWEL_BASE + VOWELS).contains(&b)
    {
        return char::from_u32(
            HANGUL_BASE + ((a - LEADING_BASE) * VOWELS + b - VOWEL_BASE) * TRAILINGS,
        );
    }
    if (HANGUL_BASE..HANGUL_BASE + SYLLABLES).contains(&a)
        && (a - HANGUL_BASE).is_multiple_of(TRAILINGS)
        && (TRAILING_BASE + 1..TRAILING_BASE + TRAILINGS).contains(&b)
    {
        return char::from_u32(a + b - TRAILING_BASE);
    }
    COMPOSE
        .binary_search_by_key(&(first, second), |&(pair, _)| pair)
        .ok()
        .map(|index| COMPOSE[index].1)
}

pub fn normalize_for_search(text: &str) -> String {
    if text.is_ascii() || text.contains('\0') {
        return to_lower(text);
    }

    let mut ordered = Vec::<(char, u8)>::with_capacity(text.len());
    let mut push = |ch| {
        if matches!(ch, '\u{300}'..='\u{36f}') {
            return;
        }
        let class = lookup(COMBINING_CLASS, ch).unwrap_or(0);
        ordered.push((ch, class));
    };
    for ch in text.chars() {
        let mut buffer = [0; 4];
        let folded = if ch == '\u{131}' {
            "i"
        } else {
            lookup(CASEFOLD, ch).unwrap_or(ch.encode_utf8(&mut buffer))
        };
        for ch in folded.chars() {
            if let Some(decomp) = lookup(DECOMPOSE, ch) {
                for part in decomp.chars() {
                    push(part);
                }
            } else {
                let code = ch as u32;
                if (HANGUL_BASE..HANGUL_BASE + SYLLABLES).contains(&code) {
                    let index = code - HANGUL_BASE;
                    let leading = LEADING_BASE + index / (VOWELS * TRAILINGS);
                    let vowel = VOWEL_BASE + index / TRAILINGS % VOWELS;
                    let trailing = index % TRAILINGS;
                    push(char::from_u32(leading).expect("Hangul leading consonant"));
                    push(char::from_u32(vowel).expect("Hangul vowel"));
                    if trailing != 0 {
                        push(
                            char::from_u32(TRAILING_BASE + trailing)
                                .expect("Hangul trailing consonant"),
                        );
                    }
                } else {
                    push(ch);
                }
            }
        }
    }
    let mut start = 0;
    for index in 0..=ordered.len() {
        if index == ordered.len() || ordered[index].1 == 0 {
            ordered[start..index].sort_by_key(|&(_, class)| class);
            start = index + 1;
        }
    }

    let mut output = Vec::with_capacity(ordered.len());
    let mut starter: Option<usize> = None;
    let mut last_class = 0;
    for (ch, class) in ordered {
        if let Some(index) = starter.filter(|_| last_class == 0 || last_class < class) {
            if let Some(composed) = compose_pair(output[index], ch) {
                output[index] = composed;
                continue;
            }
        }
        if class == 0 {
            starter = Some(output.len());
        }
        output.push(ch);
        last_class = class;
    }
    output.into_iter().collect()
}

pub fn normalize_for_search_bytes(text: &[u8]) -> Vec<u8> {
    std::str::from_utf8(text).map_or_else(
        |_| text.to_ascii_lowercase(),
        |text| normalize_for_search(text).into_bytes(),
    )
}

pub fn natural_case_insensitive_compare(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&left), Some(&right)) = (a.first(), b.first()) {
        if left.is_ascii_digit() && right.is_ascii_digit() {
            let ae = a
                .iter()
                .position(|byte| !byte.is_ascii_digit())
                .unwrap_or(a.len());
            let be = b
                .iter()
                .position(|byte| !byte.is_ascii_digit())
                .unwrap_or(b.len());
            let left = a[..ae].trim_ascii_start_matches_zero();
            let right = b[..be].trim_ascii_start_matches_zero();
            let order = left
                .len()
                .cmp(&right.len())
                .then_with(|| left.cmp(right))
                .then_with(|| ae.cmp(&be));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[ae..];
            b = &b[be..];
        } else {
            let order = left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

trait TrimZeros {
    fn trim_ascii_start_matches_zero(&self) -> &Self;
}

impl TrimZeros for [u8] {
    fn trim_ascii_start_matches_zero(&self) -> &Self {
        &self[self
            .iter()
            .position(|&byte| byte != b'0')
            .unwrap_or(self.len())..]
    }
}

pub fn natural_case_insensitive_less(a: &str, b: &str) -> bool {
    natural_case_insensitive_compare(a, b).is_lt()
}

pub fn path_tail(path: &str) -> String {
    path.rsplit_once('/')
        .filter(|(_, tail)| !tail.is_empty())
        .map_or(path, |(_, tail)| tail)
        .to_owned()
}

pub fn url_encode(text: impl AsRef<[u8]>) -> String {
    let text = text.as_ref();
    let mut out = String::with_capacity(text.len());
    for &byte in text {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            write!(out, "%{byte:02X}").expect("write to string");
        }
    }
    out
}

pub fn url_decode(text: impl AsRef<[u8]>) -> Vec<u8> {
    let mut bytes = text.as_ref();
    let mut out = Vec::with_capacity(bytes.len());
    while let Some((&byte, rest)) = bytes.split_first() {
        if let [b'%', hi, lo, rest @ ..] = bytes {
            if let (Some(hi), Some(lo)) = ((*hi as char).to_digit(16), (*lo as char).to_digit(16)) {
                out.push((hi * 16 + lo) as u8);
                bytes = rest;
                continue;
            }
        }
        out.push(if byte == b'+' { b' ' } else { byte });
        bytes = rest;
    }
    out
}

pub fn contains_whole_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .enumerate()
        .any(|(i, part)| {
            let end = i + needle.len();
            part == needle.as_bytes()
                && (i == 0 || is_space(haystack.as_bytes()[i - 1] as char))
                && (end == haystack.len() || is_space(haystack.as_bytes()[end] as char))
        })
}

pub fn trim_leading_blank_lines(mut text: &str) -> String {
    while let Some((line, rest)) = text.split_once('\n') {
        if !is_blank(line) {
            break;
        }
        text = rest;
    }
    if is_blank(text) {
        String::new()
    } else {
        text.to_owned()
    }
}

pub fn truncate_by_lines(text: &str, max_lines: i32, did_truncate: Option<&mut bool>) -> String {
    let end = if max_lines > 0 {
        text.match_indices('\n')
            .nth(max_lines as usize - 1)
            .map(|(i, _)| i)
    } else {
        None
    };
    if let Some(flag) = did_truncate {
        *flag = end.is_some();
    }
    text[..end.unwrap_or(text.len())].to_owned()
}

pub fn utf32_to_utf8(codepoint: u32) -> Vec<u8> {
    if (0xd800..=0xdfff).contains(&codepoint) {
        return vec![
            0xe0 | (codepoint >> 12) as u8,
            0x80 | ((codepoint >> 6) & 63) as u8,
            0x80 | (codepoint & 63) as u8,
        ];
    }
    char::from_u32(codepoint).map_or_else(Vec::new, |ch| {
        ch.encode_utf8(&mut [0; 4]).as_bytes().to_vec()
    })
}

pub fn is_single_private_use_glyph(text: impl AsRef<[u8]>) -> bool {
    let bytes = text.as_ref();
    let mut code = match bytes {
        [lead, _, _] if lead & 0xf0 == 0xe0 => u32::from(lead & 0xf),
        [lead, _, _, _] if lead & 0xf8 == 0xf0 => u32::from(lead & 7),
        _ => return false,
    };
    for byte in &bytes[1..] {
        if byte & 0xc0 != 0x80 {
            return false;
        }
        code = (code << 6) | u32::from(byte & 0x3f);
    }
    matches!(code, 0xe000..=0xf8ff | 0xf0000..=0xffffd | 0x100000..=0x10fffd)
}

pub fn truncate_utf8_code_points(text: &str, max: usize) -> String {
    let end = text
        .char_indices()
        .nth(max)
        .map_or(text.len(), |(index, _)| index);
    text[..end].to_owned()
}

pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    text[..text.floor_char_boundary(max_bytes)].to_owned()
}

fn strip_ascii_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn classify_markup_tag(raw: &str) -> Option<bool> {
    let trimmed = trim_left_view(raw);
    if strip_ascii_prefix_ci(trimmed, "a href=").is_some()
        || strip_ascii_prefix_ci(trimmed, "img src=").is_some()
    {
        return Some(false);
    }
    for (name, is_br) in [
        ("br /", true),
        ("br/", true),
        ("br", true),
        ("/br", false),
        ("/b", false),
        ("/i", false),
        ("/u", false),
        ("/a", false),
        ("b", false),
        ("i", false),
        ("u", false),
    ] {
        if let Some(rest) = strip_ascii_prefix_ci(trimmed, name) {
            if rest.chars().all(is_space) {
                return Some(is_br);
            }
        }
    }
    None
}

pub fn sanitize_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    const ENTITIES: [(&str, char); 5] = [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&amp;", '&'),
        ("&quot;", '"'),
        ("&apos;", '\''),
    ];
    let mut pos = 0usize;
    let mut next_close = text.find('>');
    while pos < text.len() {
        if next_close.is_some_and(|close| close < pos) {
            next_close = text[pos..].find('>').map(|rel| pos + rel);
        }
        let rest = &text[pos..];
        if rest.starts_with('<') {
            if let Some(close) = next_close {
                if let Some(is_br) = classify_markup_tag(&text[pos + 1..close]) {
                    if is_br {
                        out.push('\n');
                    }
                    pos = close + 1;
                    continue;
                }
            }
        }
        if rest.starts_with('&') {
            if let Some((entity_len, ch)) = ENTITIES
                .iter()
                .find_map(|(entity, ch)| rest.starts_with(entity).then_some((entity.len(), *ch)))
            {
                out.push(ch);
                pos += entity_len;
                continue;
            }
        }
        let ch = rest.chars().next().expect("nonempty markup");
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

pub fn split_whitespace(text: &str) -> Vec<String> {
    text.split(is_space)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn split(text: &str, delimiter: char) -> Vec<&str> {
    text.split(delimiter).collect()
}
pub fn join<T: std::borrow::Borrow<str>>(parts: &[T], separator: &str) -> String {
    parts.join(separator)
}

pub fn replace_all(input: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        input.to_owned()
    } else {
        input.replace(from, to)
    }
}

pub fn is_blank(text: &str) -> bool {
    text.chars().all(is_space)
}

pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub fn split_shell_words(text: &str) -> Result<Vec<String>, &'static str> {
    let mut words = Vec::new();
    let mut current = None::<String>;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if let Some(word) = current.take() {
                words.push(word);
            }
            continue;
        }
        let word = current.get_or_insert_with(String::new);
        match ch {
            '\'' | '"' => loop {
                let inner = chars.next().ok_or("unterminated quote")?;
                if inner == ch {
                    break;
                }
                if ch == '"' && inner == '\\' {
                    if let Some(escaped) =
                        chars.next_if(|escaped| matches!(escaped, '"' | '\\' | '$' | '\x60'))
                    {
                        word.push(escaped);
                        continue;
                    }
                }
                word.push(inner);
            },
            '\\' => word.push(chars.next().unwrap_or('\\')),
            _ => word.push(ch),
        }
    }
    if let Some(word) = current {
        words.push(word);
    }
    Ok(words)
}

pub fn quote_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

pub fn unquote(text: &str) -> String {
    let Some(inner) = ['"', '\'']
        .into_iter()
        .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote))
    else {
        return text.to_owned();
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        out.push(if ch == '\\' {
            chars.next().unwrap_or(ch)
        } else {
            ch
        });
    }
    out
}

pub fn snake_to_kebab(text: &str) -> String {
    text.replace('_', "-")
}

pub fn generate_uuid() -> String {
    let mut bytes = [0u8; 16];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_err()
    {
        return String::new();
    }
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let mut out = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        write!(out, "{byte:02x}").expect("write to string");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_formats_and_rejects_invalid_inputs() {
        assert_eq!(parse_dot_decimal::<f64>("  -.1e2\x0b"), Some(-10.0));
        for input in ["+1", "1,0", "1.2xyz", "inf", "NaN", "1e-1000", "1e1000"] {
            assert_eq!(parse_dot_decimal::<f64>(input), None, "{input}");
        }
        assert_eq!(format_dot_decimal(100000.0), "1e+05");
        assert_eq!(format_dot_decimal(1000.0), "1000");
        assert_eq!(format_dot_decimal(-0.0), "-0");
        assert_eq!(format_fixed_dot_decimal(2.25, 1), "2.2");
        assert_eq!(format_fixed_dot_decimal(f64::MAX, 1), "");
    }

    #[test]
    fn folds_and_recomposes_unicode_with_ascii_fallback() {
        assert_eq!(
            normalize_for_search("\u{c9}paisseur \u{130}\u{131} Stra\u{df}e"),
            "epaisseur ii strasse"
        );
        assert_eq!(
            normalize_for_search("\u{30ab}\u{3099} \u{1100}\u{1161}"),
            "\u{30ac} \u{ac00}"
        );
        assert_eq!(normalize_for_search("\u{450}\u{301}"), "\u{435}");
        assert_eq!(normalize_for_search_bytes(b"A\xffZ"), b"a\xffz");
        assert_eq!(normalize_for_search("A\0\u{c9}"), "a\0\u{c9}");
    }

    #[test]
    fn preserves_token_and_line_semantics() {
        assert_eq!(window_title_single_line("  a\r\nb\x0b  c\t"), "a b c");
        assert_eq!(trim("\x0b a\r\n "), "a");
        assert!(contains_whole_token("eDP-1\tDP-1\n", "DP-1"));
        assert!(!contains_whole_token("eDP-1", "DP-1"));
        assert!(!contains_insensitive("text", ""));
        assert!(contains_insensitive("tEXT", "ex"));
        assert_eq!(trim_leading_blank_lines("\n\t\n  a\n\n"), "  a\n\n");
        let mut truncated = false;
        assert_eq!(truncate_by_lines("a\nb\n", 2, Some(&mut truncated)), "a\nb");
        assert!(truncated);
        assert_eq!(split_whitespace(" a\x0b b\t "), ["a", "b"]);
        assert_eq!(split("a::", ':'), ["a", "", ""]);
        assert_eq!(join(&["a", ""], ":"), "a:");
    }

    #[test]
    fn formats_markup_shell_words_and_paths() {
        assert_eq!(
            sanitize_markup("<B>A</b><br />&lt;b&gt;&#65;<unknown>"),
            "A\n<b>&#65;<unknown>"
        );
        assert_eq!(
            sanitize_markup("< a href='x' >ok</A>< IMG src='y'><b>hi</b>"),
            "okhi"
        );
        let many_opens = format!("{}>", "<".repeat(100_000));
        let start = std::time::Instant::now();
        assert_eq!(sanitize_markup(&many_opens).len(), many_opens.len());
        let spaced_opens = format!("{}{}>", "<b ".repeat(50_000), " ".repeat(50_000));
        assert_eq!(sanitize_markup(&spaced_opens).len(), 49_999 * 3);
        let unclosed_spaced = format!("{}{}x>", "<b ".repeat(50_000), " ".repeat(50_000));
        assert_eq!(
            sanitize_markup(&unclosed_spaced).len(),
            unclosed_spaced.len()
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "sanitize_markup regressed to quadratic runtime"
        );
        assert_eq!(
            split_shell_words("a''b '' \"a\\q\\$\" x\\ y \\"),
            Ok(vec![
                "ab".into(),
                "".into(),
                "a\\q$".into(),
                "x y".into(),
                "\\".into()
            ])
        );
        assert_eq!(split_shell_words("'open"), Err("unterminated quote"));
        assert_eq!(
            split_shell_words(&shell_quote("it's safe")).expect("round trip"),
            ["it's safe"]
        );
        assert_eq!(unquote(&quote_double("a\\\"b")), "a\\\"b");
        assert_eq!(path_tail("path/end"), "end");
        assert_eq!(path_tail("path/end/"), "path/end/");
        assert_eq!(snake_to_kebab("snake_case"), "snake-case");
    }

    #[test]
    fn handles_bytes_natural_order_and_uuid_bits() {
        assert_eq!(url_encode("a/+\u{e9}"), "a%2F%2B%C3%A9");
        assert_eq!(url_decode("a+%FF%zz%2f"), b"a \xff%zz/");
        assert!(natural_case_insensitive_less("X(2)", "x(10)"));
        assert!(natural_case_insensitive_less("X(2)", "x(02)"));
        assert_eq!(
            natural_case_insensitive_compare("A00", "a00"),
            Ordering::Equal
        );
        assert_eq!(truncate_utf8("\u{e9}a", 1), "");
        assert_eq!(truncate_utf8_code_points("\u{e9}a", 1), "\u{e9}");
        assert!(is_single_private_use_glyph("\u{f0000}"));
        assert!(!is_single_private_use_glyph("\u{e000}x"));
        assert_eq!(utf32_to_utf8(0xd800), [0xed, 0xa0, 0x80]);
        let uuid = generate_uuid();
        assert_eq!(uuid.len(), 36);
        assert_eq!(&uuid[14..15], "4");
        assert!(b"89ab".contains(&uuid.as_bytes()[19]));
    }
}
