use crate::Notification;
use kaze_system::{
    app_identity::find_desktop_entry, desktop_entry::DesktopEntry,
    internal_app_metadata::app_definition_for_app_id,
};

pub fn find_notification_desktop_entry<'a>(
    key: &str,
    entries: &'a [DesktopEntry],
) -> Option<&'a DesktopEntry> {
    let key = key
        .strip_suffix(".desktop")
        .unwrap_or(key)
        .rsplit('/')
        .next()?;
    (!key.is_empty())
        .then(|| find_desktop_entry(key, entries, &[]))
        .flatten()
}

pub fn display_app_name(notification: &Notification, entries: &[DesktopEntry]) -> String {
    let primary = notification.data.app_name.as_str();
    if primary.is_empty() {
        return String::new();
    }
    let hint = notification.data.desktop_entry.as_deref();
    let suffix = primary.rsplit_once('.').map(|(_, tail)| tail);
    for key in hint.into_iter().chain([primary]).chain(suffix) {
        if let Some(entry) = find_notification_desktop_entry(key, entries) {
            if !entry.name.is_empty() {
                return entry.name.clone();
            }
            if !entry.generic_name.is_empty() {
                return entry.generic_name.clone();
            }
        }
    }
    if let Some(meta) = app_definition_for_app_id(primary) {
        return meta.display_name.into();
    }
    if primary.contains(' ')
        || (!primary.contains(['.', '-', '_'])
            && (!primary.bytes().any(|c| c.is_ascii_lowercase())
                || primary.bytes().any(|c| c.is_ascii_uppercase())))
    {
        return primary.into();
    }
    let mut capitalize = true;
    primary
        .chars()
        .map(|ch| {
            let ch = if matches!(ch, '-' | '_' | '.') {
                ' '
            } else {
                ch
            };
            let result = if capitalize {
                ch.to_ascii_uppercase()
            } else {
                ch
            };
            capitalize = ch.is_ascii_whitespace();
            result
        })
        .collect()
}
