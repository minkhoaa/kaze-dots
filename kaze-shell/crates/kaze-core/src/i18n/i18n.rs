use std::fmt::Display;

use super::i18n_service::Service;
use crate::util::string_utils::snake_to_kebab;

pub type Pair<'a> = (&'a str, &'a dyn Display);

pub fn key_segment(id: &str) -> String {
    snake_to_kebab(id)
}

pub fn interpolate(mut template: &str, args: &[Pair<'_>]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len());
    while let Some(open) = template.find('{') {
        let Some(close) = template[open + 1..].find('}').map(|close| close + open + 1) else {
            break;
        };
        out.push_str(&template[..open]);
        let name = &template[open + 1..close];
        if let Some((_, value)) = args.iter().find(|(key, _)| *key == name) {
            write!(out, "{value}").expect("write to string");
        } else {
            out.push_str(&template[open..=close]);
        }
        template = &template[close + 1..];
    }
    out.push_str(template);
    out
}

pub fn tr(key: &str) -> String {
    tr_with(key, &[])
}

pub fn tr_with(key: &str, args: &[Pair<'_>]) -> String {
    let service = Service::instance()
        .read()
        .expect("translation service lock");
    let raw = service.lookup(key).to_owned();
    drop(service);
    translate(key, &raw, args)
}

fn translate(key: &str, raw: &str, args: &[Pair<'_>]) -> String {
    if key.is_empty() {
        String::new()
    } else if raw.is_empty() {
        format!("!!{key}!!")
    } else if args.is_empty() {
        raw.to_owned()
    } else {
        interpolate(raw, args)
    }
}

pub fn trp(key: &str, count: i64, args: &[Pair<'_>]) -> String {
    let mut pairs: Vec<Pair<'_>> = Vec::with_capacity(args.len() + 1);
    pairs.push(("count", &count));
    pairs.extend_from_slice(args);
    if count == 1 {
        tr_with(key, &pairs)
    } else {
        tr_with(&format!("{key}-plural"), &pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_once_and_keeps_unmatched_or_unclosed_fields() {
        let args: &[Pair<'_>] = &[("first", &"{value}"), ("n", &42), ("n", &1)];
        assert_eq!(
            interpolate("{first} {n} {missing} {unfinished", args),
            "{value} 42 {missing} {unfinished"
        );
        assert_eq!(translate("key", "{x}", &[]), "{x}");
        assert_eq!(translate("unknown", "", args), "!!unknown!!");
        assert_eq!(translate("", "", args), "");
        assert_eq!(key_segment("config_value"), "config-value");
        assert_eq!(trp("no-such-key", 0, &[]), "!!no-such-key-plural!!");
    }
}
