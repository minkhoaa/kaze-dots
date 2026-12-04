#![deny(clippy::unwrap_used)]

use kaze_notification::{
    notification_filter::FilterRule, notification_history_store::HistoryStore,
    notification_image::NotificationImageData, notifications::NotificationEvent, DndPolicy,
    NotificationManager, NotificationRequest,
};
use kaze_security::{initialize_security_primitives, SecureKey};
use std::{
    error::Error,
    fs,
    time::{Duration, Instant},
};

#[test]
fn replacements_are_owner_scoped_and_expired_actions_still_work() {
    let now = Instant::now();
    let mut manager = NotificationManager::default();
    let request = NotificationRequest {
        app_name: "Messenger".into(),
        summary: "A".into(),
        sender: ":1.2".into(),
        actions: vec!["open".into(), "Open".into()],
        timeout: 200,
        ..Default::default()
    };
    let id = manager.add_or_replace(request.clone(), now, 1000);
    assert_eq!(manager.add_or_replace(request.clone(), now, 1000), id);
    let changed = NotificationRequest {
        replaces_id: id,
        summary: "B".into(),
        ..request.clone()
    };
    assert_eq!(manager.add_or_replace(changed.clone(), now, 1001), id);
    let other = manager.add_or_replace(
        NotificationRequest {
            sender: ":1.3".into(),
            ..changed
        },
        now,
        1001,
    );
    assert_ne!(other, id);
    assert_eq!(
        manager.pause_expiry(id, now),
        Some(Duration::from_millis(200))
    );
    manager.resume_expiry(id, now, Duration::from_millis(300));
    manager.expire(now + Duration::from_millis(350));
    assert!(manager.all().is_empty());
    assert!(manager.invoke_action(id, "open", "activation", true));
    assert!(!manager.invoke_action(id, "open", "activation", true));
    assert!(manager.take_events().iter().any(|event| matches!(event,NotificationEvent::Action { sender, token,.. } if sender == ":1.2" && token == "activation")));
}

#[test]
fn dnd_content_rule_urgency_and_history_dispatch() {
    let now = Instant::now();
    let mut manager = NotificationManager::default();
    manager.set_dnd(true);
    manager.set_filters(vec![FilterRule {
        match_token: "chat".into(),
        match_content: r"\bimportant\b".into(),
        bypass_dnd: true,
        allow_permanent: false,
        ..Default::default()
    }]);
    let base = NotificationRequest {
        app_name: "Chat client".into(),
        sender: ":1.4".into(),
        summary: "ordinary".into(),
        ..Default::default()
    };
    let first = manager.add_or_replace(base.clone(), now, 1000);
    assert!(!manager
        .take_events()
        .contains(&NotificationEvent::Added(first)));
    let important = manager.add_or_replace(
        NotificationRequest {
            summary: "IMPORTANT message".into(),
            ..base
        },
        now,
        1000,
    );
    assert!(manager
        .take_events()
        .contains(&NotificationEvent::Added(important)));
    assert_eq!(
        manager.all().back().map(|n| n.data.dnd_policy),
        Some(DndPolicy::Bypass)
    );
    assert!(manager.next_expiry().is_some());
    assert!(manager.has_unread());
    manager.mark_seen();
    assert!(!manager.has_unread());
}

#[test]
fn history_text_and_preview_are_encrypted() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.enc");
    assert!(initialize_security_primitives());
    let key = SecureKey::from_bytes(&[9; 32]).ok_or("fixture key")?;
    let mut manager = NotificationManager::default();
    let image = NotificationImageData {
        width: 120,
        height: 60,
        row_stride: 480,
        has_alpha: true,
        bits_per_sample: 8,
        channels: 4,
        data: vec![255; 120 * 60 * 4],
        image_file: None,
    };
    manager.add_or_replace(
        NotificationRequest {
            summary: "Private message".into(),
            image_data: Some(image),
            ..Default::default()
        },
        Instant::now(),
        123,
    );
    let store = HistoryStore::new(&path)?;
    store.save(manager.history(), &key)?;
    assert!(!fs::read(&path)?
        .windows(15)
        .any(|bytes| bytes == b"Private message"));
    let result = store.load(&key)?;
    assert_eq!(result.entries.len(), 1);
    assert!(!result.entries[0].active);
    assert_eq!(
        result.entries[0].notification.data.summary,
        "Private message"
    );
    assert_eq!(
        result.entries[0]
            .notification
            .data
            .image_data
            .as_ref()
            .map(|image| (image.width, image.height)),
        Some((96, 48))
    );
    let wrong = SecureKey::from_bytes(&[8; 32]).ok_or("fixture key")?;
    assert!(store.load(&wrong).is_err());
    Ok(())
}
