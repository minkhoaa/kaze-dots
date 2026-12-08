const VARIANTS: &[(&str, &str)] = &[
    ("programmer dvorak", "Dvk-P"),
    ("colemak", "Colemak"),
    ("dvorak", "Dvorak"),
    ("workman", "Workman"),
    ("norman", "Norman"),
    ("altgr-intl", "Intl"),
    ("international", "Intl"),
    ("intl", "Intl"),
    ("with dead keys", "Dead"),
    ("phonetic", "Phon"),
    ("extended", "Ext"),
    ("ergonomic", "Ergo"),
    ("legacy", "Legacy"),
    ("pinyin", "Pinyin"),
    ("cangjie", "Cangjie"),
    ("romaji", "Romaji"),
    ("kana", "Kana"),
];

const LANGUAGES: &[(&str, &str)] = &[
    ("english", "US"),
    ("american", "US"),
    ("united states", "US"),
    ("us english", "US"),
    ("british", "GB"),
    ("united kingdom", "GB"),
    ("english (uk)", "GB"),
    ("welsh", "GB"),
    ("wales", "GB"),
    ("scottish", "GB"),
    ("scotland", "GB"),
    ("canadian", "CA"),
    ("canada", "CA"),
    ("canadian english", "CA"),
    ("canadian french", "CA"),
    ("australian", "AU"),
    ("australia", "AU"),
    ("swedish", "SE"),
    ("svenska", "SE"),
    ("sweden", "SE"),
    ("norwegian", "NO"),
    ("norsk", "NO"),
    ("norway", "NO"),
    ("danish", "DK"),
    ("dansk", "DK"),
    ("denmark", "DK"),
    ("finnish", "FI"),
    ("suomi", "FI"),
    ("finland", "FI"),
    ("icelandic", "IS"),
    ("iceland", "IS"),
    ("german", "DE"),
    ("deutsch", "DE"),
    ("germany", "DE"),
    ("austrian", "AT"),
    ("austria", "AT"),
    ("swiss", "CH"),
    ("switzerland", "CH"),
    ("schweiz", "CH"),
    ("suisse", "CH"),
    ("dutch", "NL"),
    ("nederlands", "NL"),
    ("netherlands", "NL"),
    ("holland", "NL"),
    ("belgian", "BE"),
    ("belgium", "BE"),
    ("french", "FR"),
    ("francais", "FR"),
    ("france", "FR"),
    ("spanish", "ES"),
    ("espanol", "ES"),
    ("spain", "ES"),
    ("castilian", "ES"),
    ("italian", "IT"),
    ("italiano", "IT"),
    ("italy", "IT"),
    ("portuguese", "PT"),
    ("portugues", "PT"),
    ("portugal", "PT"),
    ("catalan", "AD"),
    ("andorra", "AD"),
    ("romanian", "RO"),
    ("romania", "RO"),
    ("russian", "RU"),
    ("russia", "RU"),
    ("polish", "PL"),
    ("polski", "PL"),
    ("poland", "PL"),
    ("czech", "CZ"),
    ("czech republic", "CZ"),
    ("slovak", "SK"),
    ("slovakia", "SK"),
    ("ukraine", "UA"),
    ("ukrainian", "UA"),
    ("bulgarian", "BG"),
    ("bulgaria", "BG"),
    ("serbian", "RS"),
    ("serbia", "RS"),
    ("croatian", "HR"),
    ("croatia", "HR"),
    ("slovenian", "SI"),
    ("slovenia", "SI"),
    ("bosnian", "BA"),
    ("bosnia", "BA"),
    ("macedonian", "MK"),
    ("macedonia", "MK"),
    ("irish", "IE"),
    ("ireland", "IE"),
    ("estonian", "EE"),
    ("estonia", "EE"),
    ("latvian", "LV"),
    ("latvia", "LV"),
    ("lithuanian", "LT"),
    ("lithuania", "LT"),
    ("hungarian", "HU"),
    ("hungary", "HU"),
    ("greek", "GR"),
    ("greece", "GR"),
    ("albanian", "AL"),
    ("albania", "AL"),
    ("maltese", "MT"),
    ("malta", "MT"),
    ("turkish", "TR"),
    ("turkey", "TR"),
    ("arabic", "AR"),
    ("arab", "AR"),
    ("hebrew", "IL"),
    ("israel", "IL"),
    ("brazilian", "BR"),
    ("brasil", "BR"),
    ("brazil", "BR"),
    ("japanese", "JP"),
    ("japan", "JP"),
    ("korean", "KR"),
    ("korea", "KR"),
    ("south korea", "KR"),
    ("chinese", "CN"),
    ("china", "CN"),
    ("simplified chinese", "CN"),
    ("traditional chinese", "TW"),
    ("taiwan", "TW"),
    ("thai", "TH"),
    ("thailand", "TH"),
    ("vietnamese", "VN"),
    ("vietnam", "VN"),
    ("hindi", "IN"),
    ("india", "IN"),
    ("afrikaans", "ZA"),
    ("south africa", "ZA"),
    ("south african", "ZA"),
];

fn ascii_lower(value: &str) -> String {
    value.chars().map(|ch| ch.to_ascii_lowercase()).collect()
}

fn leading_code(value: &str) -> Option<String> {
    let count = value
        .bytes()
        .take_while(u8::is_ascii_alphabetic)
        .take(4)
        .count();
    if !(2..=3).contains(&count) {
        return None;
    }
    let bytes = value.as_bytes();
    if count < bytes.len()
        && bytes[count] != b'+'
        && !bytes[count].is_ascii_whitespace()
        && bytes[count] != b'_'
        && bytes[count] != b'-'
    {
        return None;
    }
    Some(value[..count].to_ascii_uppercase())
}

fn boundary(ch: Option<char>) -> bool {
    ch.map(|value| !value.is_ascii_alphanumeric() && value != '_')
        .unwrap_or(true)
}

fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(index, _)| {
        let before = text[..index].chars().next_back();
        let after = text[index + word.len()..].chars().next();
        boundary(before) && boundary(after)
    })
}

pub fn format_keyboard_layout_label(name: &str, full: bool) -> String {
    if name.is_empty() {
        return "--".to_string();
    }
    if full {
        return name.to_string();
    }
    let lower = ascii_lower(name);
    if let Some(code) = leading_code(&lower) {
        return code;
    }
    for (pattern, label) in VARIANTS {
        if lower.contains(pattern) {
            return (*label).to_string();
        }
    }
    if let Some(open) = lower.find('(') {
        if let Some(relative_close) = lower[open + 1..].find(')') {
            let inner = &lower[open + 1..open + 1 + relative_close];
            let first = inner.split(',').next().unwrap_or("");
            if (2..=3).contains(&first.len())
                && first.bytes().all(|byte| byte.is_ascii_alphabetic())
            {
                return if first == "uk" {
                    "GB".to_string()
                } else {
                    first.to_ascii_uppercase()
                };
            }
        }
    }
    for (language, code) in LANGUAGES {
        if lower.starts_with(language) {
            return (*code).to_string();
        }
    }
    for (language, code) in LANGUAGES {
        if contains_word(&lower, language) {
            return (*code).to_string();
        }
    }
    "--".to_string()
}

pub fn resolve_keyboard_layout_label(
    name: &str,
    full: bool,
    custom_labels: &std::collections::HashMap<String, String>,
) -> String {
    custom_labels
        .get(name)
        .filter(|label| !label.is_empty())
        .cloned()
        .unwrap_or_else(|| format_keyboard_layout_label(name, full))
}

pub fn resolve_input_method_label(
    name: &str,
    full: bool,
    custom_labels: &std::collections::HashMap<String, String>,
) -> String {
    let label = resolve_keyboard_layout_label(name, full, custom_labels);
    if label == "--" {
        name.to_string()
    } else {
        label
    }
}
