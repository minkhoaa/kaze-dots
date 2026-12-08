fn scheme_length(text: &str) -> Option<usize> {
    ["https://", "http://"].into_iter().find_map(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
            .then_some(scheme.len())
    })
}

fn valid(text: &str) -> bool {
    text.len() <= 2048
        && scheme_length(text)
            .is_some_and(|n| text.len() > n && !text[n..].starts_with(['/', '?', '#']))
        && text.bytes().all(|b| b > 0x20 && b != 0x7f)
}

fn is_link_terminator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t' | '\r' | '\n' | '\u{b}' | '\u{c}' | '<' | '>' | '"' | '\''
    )
}

fn embedded(text: &str) -> Option<&str> {
    for (i, ch) in text.char_indices() {
        if !matches!(ch, 'h' | 'H')
            || (i > 0 && text.as_bytes()[i - 1].is_ascii_alphanumeric())
            || scheme_length(&text[i..]).is_none()
        {
            continue;
        }
        let mut link = text[i..].split(is_link_terminator).next()?;
        while let Some(last) = link.chars().last() {
            let trim = matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
                || match last {
                    ')' => {
                        link.bytes().filter(|&b| b == b')').count()
                            > link.bytes().filter(|&b| b == b'(').count()
                    }
                    ']' => {
                        link.bytes().filter(|&b| b == b']').count()
                            > link.bytes().filter(|&b| b == b'[').count()
                    }
                    '}' => {
                        link.bytes().filter(|&b| b == b'}').count()
                            > link.bytes().filter(|&b| b == b'{').count()
                    }
                    _ => false,
                };
            if !trim {
                break;
            }
            link = &link[..link.len() - 1];
        }
        if valid(link) {
            return Some(link);
        }
    }
    None
}

pub fn resolve_event_link(location: &str, preferred: &str, url_property: &str) -> String {
    [location, preferred]
        .into_iter()
        .find_map(embedded)
        .or_else(|| valid(url_property.trim()).then_some(url_property.trim()))
        .unwrap_or_default()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_balanced_brackets_and_trims_outer_prose_punctuation() {
        assert_eq!(
            resolve_event_link(
                "(see https://en.wikipedia.org/wiki/Rust_(programming_language))",
                "",
                "",
            ),
            "https://en.wikipedia.org/wiki/Rust_(programming_language)"
        );
        assert_eq!(
            resolve_event_link("[https://example.org/a[1]],", "", ""),
            "https://example.org/a[1]"
        );
        assert_eq!(
            resolve_event_link("{https://example.org/a{b}}.", "", ""),
            "https://example.org/a{b}"
        );
        assert_eq!(
            resolve_event_link("Meet at https://meet.example.org/abc).", "", ""),
            "https://meet.example.org/abc"
        );
    }

    #[test]
    fn rejects_control_characters_and_empty_host_links() {
        assert_eq!(resolve_event_link("", "", "https://example.org/\nfoo"), "");
        assert_eq!(resolve_event_link("", "", "https://example.org/\0foo"), "");
        assert_eq!(resolve_event_link("", "", "https://"), "");
        assert_eq!(
            resolve_event_link("", "", "  https://calendar.example.org/event  "),
            "https://calendar.example.org/event"
        );
    }
}
