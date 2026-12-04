use super::tray_service::TrayItemInfo;

fn add_unique(values: &mut Vec<String>, value: String) {
    if !value.is_empty() && !values.contains(&value) {
        values.push(value);
    }
}

pub fn is_unique_bus_name(value: &str) -> bool {
    value.starts_with(':')
}

pub fn is_transient_unique_identifier(value: &str) -> bool {
    is_unique_bus_name(value) || value.contains("/:")
}

pub fn looks_generic_status_item_name(value: &str) -> bool {
    let lower = value.to_lowercase();
    lower.is_empty()
        || lower.contains("status_icon")
        || lower.contains("statusnotifieritem")
        || lower.contains("statusnotifier")
        || lower.contains("status-notifier")
        || lower.contains("status notifier")
        || lower == "electron"
        || lower == "xdg-dbus-proxy"
}

pub fn last_path_segment(value: &str) -> String {
    if value.is_empty() || value.ends_with('/') {
        return value.to_owned();
    }
    value
        .rsplit_once('/')
        .map_or_else(|| value.to_owned(), |(_, tail)| tail.to_owned())
}

pub fn identifier_variants(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    if value.is_empty() {
        return out;
    }
    let mut base = value.to_owned();
    add_unique(&mut out, base.clone());
    add_unique(&mut out, base.to_ascii_lowercase());
    if !base.ends_with('/') {
        if let Some((_, tail)) = base.rsplit_once('/') {
            base = tail.to_owned();
            add_unique(&mut out, base.clone());
            add_unique(&mut out, base.to_ascii_lowercase());
        }
    }
    let dashed = base.replace('_', "-");
    add_unique(&mut out, dashed.clone());
    add_unique(&mut out, dashed.to_ascii_lowercase());
    let underscored = base.replace('-', "_");
    add_unique(&mut out, underscored.clone());
    add_unique(&mut out, underscored.to_ascii_lowercase());
    for initial in [&base, &dashed, &underscored] {
        let mut candidate = initial.to_owned();
        add_unique(&mut out, candidate.clone());
        add_unique(&mut out, candidate.to_ascii_lowercase());
        while !candidate.is_empty() {
            let suffixes = [
                "_client",
                "-client",
                ".desktop",
                "_indicator",
                "-indicator",
                "_tray",
                "-tray",
                "_status",
                "-status",
                "_panel",
                "-panel",
            ];
            let matched = suffixes
                .iter()
                .find(|suffix| candidate.len() > suffix.len() && candidate.ends_with(**suffix));
            if let Some(suffix) = matched {
                candidate.truncate(candidate.len() - suffix.len());
                add_unique(&mut out, candidate.clone());
                add_unique(&mut out, candidate.to_ascii_lowercase());
                continue;
            }
            let separator = candidate.rfind(['-', '_']);
            if let Some(index) = separator {
                let tail = &candidate[index + 1..];
                if !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()) {
                    candidate.truncate(index);
                    add_unique(&mut out, candidate.clone());
                    add_unique(&mut out, candidate.to_ascii_lowercase());
                    continue;
                }
            }
            if ["-linux", "_linux"]
                .iter()
                .any(|suffix| candidate.len() > suffix.len() && candidate.ends_with(suffix))
            {
                let suffix = if candidate.ends_with("-linux") {
                    "-linux"
                } else {
                    "_linux"
                };
                candidate.truncate(candidate.len() - suffix.len());
                add_unique(&mut out, candidate.clone());
                add_unique(&mut out, candidate.to_ascii_lowercase());
                continue;
            }
            break;
        }
    }
    out
}

pub fn item_identifier_fields(
    item: &TrayItemInfo,
    bus_name: &str,
    status_notifier_title: &str,
    status_notifier_description: &str,
    object_path: &str,
) -> Vec<String> {
    vec![
        item.id.clone(),
        bus_name.to_owned(),
        item.item_name.clone(),
        item.title.clone(),
        status_notifier_title.to_owned(),
        status_notifier_description.to_owned(),
        object_path.to_owned(),
        item.icon_name.clone(),
        item.overlay_icon_name.clone(),
        item.attention_icon_name.clone(),
        item.process_name.clone(),
    ]
}

pub fn hidden_match_candidates(fields: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for field in fields {
        for variant in identifier_variants(field) {
            if !out.contains(&variant) {
                out.push(variant);
            }
        }
    }
    out
}

pub fn pin_match_candidates(fields: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for field in fields {
        if is_transient_unique_identifier(field) {
            continue;
        }
        for variant in identifier_variants(field) {
            if !is_transient_unique_identifier(&variant)
                && !looks_generic_status_item_name(&variant)
                && !out.contains(&variant)
            {
                out.push(variant);
            }
        }
    }
    out
}

pub fn hidden_token_matches_item(token: &str, fields: &[String]) -> bool {
    !token.is_empty()
        && identifier_variants(token)
            .iter()
            .any(|variant| hidden_match_candidates(fields).contains(variant))
}

pub fn pinned_token_matches_item(token: &str, fields: &[String]) -> bool {
    !looks_generic_status_item_name(token)
        && !is_transient_unique_identifier(token)
        && pin_match_candidates(fields).contains(&token.to_ascii_lowercase())
}

pub fn normalized_tooltip_match_key(value: &str) -> String {
    value.to_lowercase().replace(' ', "")
}

pub fn format_tooltip(title: &str, notifier_title: &str, description: &str) -> String {
    let tooltip_title = if !description.is_empty() {
        description
    } else {
        notifier_title
    };
    if tooltip_title.is_empty() {
        let mut result = title.to_owned();
        if let Some(first) = result.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        return result;
    }
    if title.is_empty()
        || normalized_tooltip_match_key(tooltip_title).contains(&title.to_lowercase())
    {
        return tooltip_title.to_owned();
    }
    let mut capitalized = title.to_owned();
    if let Some(first) = capitalized.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    format!("{capitalized} - {tooltip_title}")
}
