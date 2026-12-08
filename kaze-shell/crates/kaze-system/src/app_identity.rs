use crate::{desktop_entry::DesktopEntry, internal_app_metadata};
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRunningApp {
    pub running_app_id: String,
    pub running_lower: String,
    pub entry: DesktopEntry,
}

fn identity_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '.' | '-' | '_' | '\x0b') && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn strength(value: &str, id: &str, class: &str, name: &str) -> usize {
    if value.is_empty() {
        return 0;
    }
    if value == id {
        return 5;
    }
    if value == class {
        return 4;
    }
    let key = identity_key(value);
    if !key.is_empty() {
        if key == identity_key(id) {
            return 3;
        }
        if key == identity_key(class) {
            return 2;
        }
    }
    usize::from(value == name)
}

pub fn matches_lower(value: &str, id: &str, class: &str, name: &str) -> bool {
    strength(value, id, class, name) > 0
}

pub fn desktop_entry_matches_lower(entry: &DesktopEntry, value: &str) -> bool {
    matches_lower(
        value,
        &entry.id.to_ascii_lowercase(),
        &entry.startup_wm_class.to_ascii_lowercase(),
        &entry.name_lower,
    )
}

fn lower<'a>(raw: &str, cached: &'a str) -> Cow<'a, str> {
    if cached.is_empty() {
        Cow::Owned(raw.to_ascii_lowercase())
    } else {
        Cow::Borrowed(cached)
    }
}

fn best_match(
    entries: &[DesktopEntry],
    mut score: impl FnMut(&DesktopEntry) -> usize,
) -> Option<&DesktopEntry> {
    let mut best: Option<&DesktopEntry> = None;
    let mut best_score = 0;
    let mut ambiguous = false;
    for entry in entries {
        let score = score(entry);
        if score > best_score {
            best_score = score;
            best = Some(entry);
            ambiguous = false;
        } else if score == best_score && best.is_some_and(|previous| previous.id != entry.id) {
            ambiguous = true;
        }
    }
    best.filter(|_| !ambiguous)
}

fn ranked<'a>(value: &str, entries: &'a [DesktopEntry]) -> Option<&'a DesktopEntry> {
    best_match(entries, |entry| {
        strength(
            value,
            &lower(&entry.id, &entry.id_lower),
            &lower(&entry.startup_wm_class, &entry.startup_wm_class_lower),
            &lower(&entry.name, &entry.name_lower),
        )
    })
}

fn app_id_tail(value: &str) -> &str {
    let value = value
        .rsplit_once('/')
        .filter(|(_, tail)| !tail.is_empty())
        .map_or(value, |(_, tail)| tail);
    value
        .rsplit_once('.')
        .filter(|(_, tail)| !tail.is_empty())
        .map_or(value, |(_, tail)| tail)
}

fn id_tail_match<'a>(value: &str, entries: &'a [DesktopEntry]) -> Option<&'a DesktopEntry> {
    let tail = app_id_tail(value);
    if tail.is_empty() || tail == value {
        return None;
    }
    let mut candidates = entries
        .iter()
        .filter(|entry| tail.eq_ignore_ascii_case(app_id_tail(&entry.id)));
    let first = candidates.next()?;
    let Some(second) = candidates.next() else {
        return Some(first);
    };
    let mut matches = [first, second]
        .into_iter()
        .chain(candidates)
        .filter(|entry| desktop_entry_matches_lower(entry, value));
    let best = matches.next()?;
    matches.next().is_none().then_some(best)
}

fn identity_tokens(value: &str) -> HashSet<String> {
    const GENERIC: [&str; 9] = [
        "app",
        "application",
        "client",
        "desktop",
        "flatpak",
        "gui",
        "launcher",
        "linux",
        "wrapped",
    ];
    app_id_tail(value)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| s.len() >= 4)
        .map(str::to_ascii_lowercase)
        .filter(|s| !GENERIC.contains(&s.as_str()))
        .collect()
}

pub fn find_desktop_entry<'a>(
    key: &str,
    all: &'a [DesktopEntry],
    priority: &'a [DesktopEntry],
) -> Option<&'a DesktopEntry> {
    if key.is_empty() {
        return None;
    }
    let lower = key.to_ascii_lowercase();
    if let Some(entry) = ranked(&lower, priority)
        .or_else(|| ranked(&lower, all))
        .or_else(|| id_tail_match(&lower, all))
    {
        return Some(entry);
    }
    if let Some(steam_id) = key.strip_prefix("steam_app_") {
        if steam_id.is_empty() {
            return None;
        }
        let token = format!("rungameid/{steam_id}");
        return all.iter().find(|entry| {
            entry.startup_wm_class.eq_ignore_ascii_case(key) || entry.exec.contains(&token)
        });
    }
    let tokens = identity_tokens(key);
    if tokens.is_empty() {
        return None;
    }
    best_match(all, |entry| {
        let mut matches = identity_tokens(&entry.id);
        matches.extend(identity_tokens(&entry.startup_wm_class));
        tokens.intersection(&matches).map(String::len).sum()
    })
}

pub fn find_desktop_entry_exact<'a>(
    key: &str,
    all: &'a [DesktopEntry],
) -> Option<&'a DesktopEntry> {
    ranked(&key.to_ascii_lowercase(), all)
}

fn resolve_with_status(
    key: &str,
    all: &[DesktopEntry],
    priority: &[DesktopEntry],
    asset_root: &Path,
) -> (DesktopEntry, bool) {
    if let Some(entry) = find_desktop_entry(key, all, priority) {
        let mut entry = entry.clone();
        if key.starts_with("steam_app_") && entry.startup_wm_class.is_empty() {
            entry.startup_wm_class = key.into();
            entry.startup_wm_class_lower = key.to_ascii_lowercase();
        }
        return (entry, true);
    }
    let mut entry = DesktopEntry {
        id: key.into(),
        name: key.into(),
        name_lower: key.to_ascii_lowercase(),
        ..Default::default()
    };
    internal_app_metadata::apply_metadata_to_desktop_entry(&mut entry, asset_root);
    (entry, false)
}

pub fn resolve_running_desktop_entry(
    key: &str,
    all: &[DesktopEntry],
    asset_root: &Path,
) -> DesktopEntry {
    resolve_with_status(key, all, &[], asset_root).0
}

pub fn resolve_running_apps(
    ids: &[String],
    all: &[DesktopEntry],
    priority: &[DesktopEntry],
    asset_root: &Path,
) -> Vec<ResolvedRunningApp> {
    let mut seen = HashSet::new();
    ids.iter()
        .filter_map(|id| {
            let (entry, matched) = resolve_with_status(id, all, priority, asset_root);
            let running_lower = id.to_ascii_lowercase();
            let key = if matched && !entry.id.is_empty() {
                entry.id.to_ascii_lowercase()
            } else {
                running_lower.clone()
            };
            seen.insert(key).then(|| ResolvedRunningApp {
                running_app_id: id.clone(),
                running_lower,
                entry,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, class: &str, name: &str) -> DesktopEntry {
        DesktopEntry {
            id: id.into(),
            startup_wm_class: class.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn id_beats_class_and_normalized_matches() {
        let entries = [
            app("org_other", "", ""),
            app("other", "org.other", ""),
            app("org.other", "", ""),
        ];
        assert_eq!(
            find_desktop_entry_exact("Org.Other", &entries),
            Some(&entries[2])
        );
        assert_eq!(
            find_desktop_entry("Org.Other", &entries, &entries[..1]),
            Some(&entries[0])
        );
        assert_eq!(find_desktop_entry_exact("org-other", &entries), None);
    }

    #[test]
    fn tail_and_unique_tokens_do_not_guess_between_ties() {
        let entries = [
            app("vendor.Photo-tool", "", ""),
            app("different.Photo-tool", "", ""),
        ];
        assert_eq!(find_desktop_entry("other.Photo-tool", &entries, &[]), None);
        assert_eq!(
            find_desktop_entry("other.Photo-tool", &entries[..1], &[]),
            Some(&entries[0])
        );
        assert_eq!(
            find_desktop_entry("Flatpak-photo", &entries[..1], &[]),
            Some(&entries[0])
        );
        assert_eq!(
            find_desktop_entry("Flatpak-client", &entries[..1], &[]),
            None
        );
    }

    #[test]
    fn resolves_steam_and_internal_apps_and_deduplicates() {
        let mut steam = app("great-game", "", "The Game");
        steam.exec = "steam steam:\x2f\x2frungameid/49".into();
        let apps = resolve_running_apps(
            &[
                "steam_app_49".into(),
                "great-game".into(),
                "dev.kaze.Kaze Shell".into(),
            ],
            &[steam],
            &[],
            Path::new("/assets"),
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].entry.startup_wm_class, "steam_app_49");
        assert_eq!(apps[1].entry.name, "Kaze Shell");
        assert_eq!(apps[1].entry.icon, "/assets/kaze-shell.svg");
    }
}
