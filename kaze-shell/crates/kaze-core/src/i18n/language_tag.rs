fn is_script(subtag: &str) -> bool {
    subtag.len() == 4 && subtag.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_region(subtag: &str) -> bool {
    (subtag.len() == 2 && subtag.bytes().all(|b| b.is_ascii_alphabetic()))
        || (subtag.len() == 3 && subtag.bytes().all(|b| b.is_ascii_digit()))
}

pub fn normalize_language_tag(raw: &str) -> String {
    let stripped = raw.split(['.', '@']).next().unwrap_or_default();
    if matches!(stripped, "" | "C" | "POSIX") {
        return String::new();
    }
    let mut parts = stripped.split(['-', '_']);
    let mut tag = parts.next().unwrap_or_default().to_ascii_lowercase();
    if tag.is_empty() || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return String::new();
    }
    for part in parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return String::new();
        }
        tag.push('-');
        if is_script(part) {
            tag.push((part.as_bytes()[0] as char).to_ascii_uppercase());
            tag.push_str(&part[1..].to_ascii_lowercase());
        } else if is_region(part) {
            tag.push_str(&part.to_ascii_uppercase());
        } else {
            tag.push_str(&part.to_ascii_lowercase());
        }
    }
    tag
}

pub fn is_rtl_language(tag: &str) -> bool {
    let language = tag
        .split('-')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        language.as_str(),
        "ar" | "ckb" | "dv" | "fa" | "he" | "ps" | "sd" | "ug" | "ur" | "yi"
    )
}

pub fn catalog_language_candidates(raw: &str) -> Vec<String> {
    let tag = normalize_language_tag(raw);
    if tag.is_empty() {
        return Vec::new();
    }
    let parts: Vec<_> = tag.split('-').collect();
    let language = parts[0];
    let script = parts
        .iter()
        .skip(1)
        .position(|p| is_script(p))
        .map(|i| i + 1);
    let region = parts.iter().skip(1).find(|p| is_region(p)).copied();
    let inferred = if script.is_none() && language == "zh" {
        match region {
            Some("CN" | "SG" | "MY") => Some("Hans"),
            Some("TW" | "HK" | "MO") => Some("Hant"),
            _ => None,
        }
    } else {
        None
    };

    let mut result = Vec::new();
    let mut add = |value| {
        if !result.contains(&value) {
            result.push(value);
        }
    };
    if let Some(script) = inferred {
        let mut expanded = parts.clone();
        expanded.insert(1, script);
        add(expanded.join("-"));
    }
    add(tag.clone());
    if let (Some(script_index), Some(_)) = (script, region) {
        let mut compact = parts.clone();
        compact.remove(script_index);
        add(compact.join("-"));
    }
    if let Some(script) = script.map(|i| parts[i]).or(inferred) {
        add(format!("{language}-{script}"));
    }
    add(language.to_owned());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_separators_and_posix_suffixes() {
        assert_eq!(
            normalize_language_tag("ZH_hANT_tw.UTF-8@variant"),
            "zh-Hant-TW"
        );
        assert_eq!(normalize_language_tag("es_419"), "es-419");
        assert_eq!(normalize_language_tag("de-DE-1996"), "de-DE-1996");
        for invalid in [
            "",
            "C.UTF-8",
            "POSIX",
            "en--US",
            "-en",
            "en_",
            "en-",
            "/etc/passwd",
            "en/us",
            "en\\us",
        ] {
            assert_eq!(normalize_language_tag(invalid), "");
        }
        for rtl in [
            "ar", "AR-EG", "ckb", "dv", "fa", "he", "ps", "sd", "ug", "ur", "yi",
        ] {
            assert!(is_rtl_language(rtl));
        }
        for ltr in ["", "ku", "en", "en-US"] {
            assert!(!is_rtl_language(ltr));
        }
    }

    #[test]
    fn catalog_order_prefers_inferred_chinese_script_then_exact_region() {
        assert_eq!(
            catalog_language_candidates("zh_TW"),
            ["zh-Hant-TW", "zh-TW", "zh-Hant", "zh"]
        );
        assert_eq!(
            catalog_language_candidates("zh_CN"),
            ["zh-Hans-CN", "zh-CN", "zh-Hans", "zh"]
        );
        assert_eq!(
            catalog_language_candidates("sr_Latn_RS"),
            ["sr-Latn-RS", "sr-RS", "sr-Latn", "sr"]
        );
        assert_eq!(catalog_language_candidates("en"), ["en"]);
        assert!(catalog_language_candidates("C").is_empty());
    }
}
