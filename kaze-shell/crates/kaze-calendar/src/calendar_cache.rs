use crate::{
    calendar_reminders::normalize_reminder_leads, event_link::resolve_event_link, CalendarEvent,
};
use kaze_security::{
    read_encrypted_file, write_encrypted_file, EncryptedReadStatus, EncryptionContext, SecureKey,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, os::unix::fs::PermissionsExt, path::Path};

pub type EventsByAccount = BTreeMap<String, Vec<CalendarEvent>>;
const MAX_CACHE: usize = 32 * 1024 * 1024;

#[derive(Serialize)]
struct CacheRefs<'a> {
    events: Vec<EventRef<'a>>,
}
#[derive(Serialize)]
struct EventRef<'a> {
    account: &'a str,
    #[serde(flatten)]
    event: &'a CalendarEvent,
}
#[derive(Deserialize)]
struct CacheRows {
    events: Vec<EventRow>,
}
#[derive(Deserialize)]
struct EventRow {
    #[serde(default)]
    account: String,
    #[serde(flatten)]
    event: CalendarEvent,
}

pub fn serialize_events(events: &EventsByAccount) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&CacheRefs {
        events: events
            .iter()
            .flat_map(|(account, rows)| rows.iter().map(move |event| EventRef { account, event }))
            .collect(),
    })
}

pub fn parse_events(bytes: &[u8]) -> Result<EventsByAccount, serde_json::Error> {
    let mut output = EventsByAccount::new();
    for EventRow { account, mut event } in serde_json::from_slice::<CacheRows>(bytes)?.events {
        event.url = resolve_event_link(&event.location, "", &event.url);
        event.web_url = resolve_event_link("", "", &event.web_url);
        if let Some(leads) = &mut event.reminder_lead_seconds {
            normalize_reminder_leads(leads);
        }
        output.entry(account).or_default().push(event);
    }
    Ok(output)
}

fn context() -> EncryptionContext {
    EncryptionContext {
        purpose: "calendar-events-v1".into(),
        object_id: "events".into(),
    }
}

pub fn load(path: &Path, key: &SecureKey) -> io::Result<Option<EventsByAccount>> {
    let result = read_encrypted_file(path, key, &context(), MAX_CACHE);
    match result.status {
        EncryptedReadStatus::NotFound => Ok(None),
        EncryptedReadStatus::Success => Ok(Some(parse_events(&result.plaintext)?)),
        status => Err(io::Error::other(format!(
            "calendar cache read failed: {status:?}"
        ))),
    }
}

pub fn save(path: &Path, key: &SecureKey, events: &EventsByAccount) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|parent| parent.is_dir()) {
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    }
    let bytes = serialize_events(events)?;
    if bytes.len() > MAX_CACHE || !write_encrypted_file(path, &bytes, key, &context()) {
        return Err(io::Error::other("calendar cache write failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_security::initialize_security_primitives;
    use std::{fs, os::unix::fs::MetadataExt};

    #[test]
    fn saved_cache_is_private_and_encrypted() {
        assert!(initialize_security_primitives());
        let dir = tempfile::tempdir().expect("cache directory");
        let cache_dir = dir.path().join("calendar");
        fs::create_dir(&cache_dir).expect("create cache directory");
        fs::set_permissions(&cache_dir, fs::Permissions::from_mode(0o755))
            .expect("make cache directory exposed");
        let path = cache_dir.join("events.enc");
        let key = SecureKey::from_bytes(&[0x21; 32]).expect("valid cache key");
        let mut events = EventsByAccount::new();
        events.insert(
            "account".into(),
            vec![CalendarEvent {
                title: "private appointment".into(),
                ..Default::default()
            }],
        );

        save(&path, &key, &events).expect("save encrypted cache");
        assert_eq!(
            fs::metadata(&path).expect("cache metadata").mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&cache_dir).expect("directory metadata").mode() & 0o777,
            0o700
        );
        let envelope = fs::read(&path).expect("read encrypted envelope");
        assert!(!String::from_utf8_lossy(&envelope).contains("private appointment"));
        assert_eq!(
            load(&path, &key).expect("load encrypted cache"),
            Some(events)
        );
    }
}
