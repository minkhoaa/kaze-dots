use crate::{
    notification_display_name::find_notification_desktop_entry,
    notification_filter::{FilterRule, NotificationFilters},
    notification_history_store::HistorySnapshot,
    notifications::{HistoryEntry, NotificationEvent, MAX_HISTORY_ENTRIES},
    CloseReason, DndPolicy, Notification, NotificationRequest, Origin, Urgency,
};
use kaze_system::desktop_entry::DesktopEntry;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

pub const DEFAULT_TIMEOUT: i32 = 6000;

pub fn normalize_notify_expire_timeout(expire_timeout: i32) -> i32 {
    if expire_timeout == 0 {
        0
    } else if expire_timeout < 0 {
        DEFAULT_TIMEOUT
    } else {
        expire_timeout
    }
}

const MAX_LIVE: usize = 100;
const MAX_QUEUED_EVENTS: usize = 4096;
const MAX_FIELD_BYTES: usize = 1024;
const MAX_BODY_BYTES: usize = 4096;
const MAX_ACTION_BYTES: usize = 256;
const INLINE_REPLY: &str = "inline-reply";

fn truncate_utf8(value: &mut String, max_bytes: usize) {
    if value.len() > max_bytes {
        let end = value.floor_char_boundary(max_bytes);
        value.truncate(end);
    }
}

type Handler = Box<dyn FnMut(&str, &str)>;

#[derive(Default)]
struct PendingRestore {
    cleared: bool,
    removed: HashSet<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub show_toast: bool,
    pub save_to_history: bool,
    pub play_sound: bool,
    pub urgency: Urgency,
    pub dnd_policy: DndPolicy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PauseReasons {
    pub hovered: bool,
    pub replying: bool,
    pub queued: bool,
}

pub struct NotificationManager {
    live: VecDeque<Notification>,
    delivery: HashMap<u32, Delivery>,
    paused: HashMap<u32, (Duration, PauseReasons)>,
    history: HistorySnapshot,
    pending_restore: Option<PendingRestore>,
    suppressed: VecDeque<(u32, String)>,
    pending: HashMap<u32, String>,
    handlers: HashMap<u32, Handler>,
    events: Vec<NotificationEvent>,
    filters: NotificationFilters,
    dnd: bool,
    pub keep_dismissed: bool,
    pub desktop_entries: Vec<DesktopEntry>,
}

impl Default for NotificationManager {
    fn default() -> Self {
        Self {
            pending_restore: Some(PendingRestore::default()),
            ..Self::with_history(HistorySnapshot::default())
        }
    }
}

impl NotificationManager {
    pub fn with_history(history: HistorySnapshot) -> Self {
        Self {
            live: VecDeque::new(),
            delivery: HashMap::new(),
            paused: HashMap::new(),
            history,
            pending_restore: None,
            suppressed: VecDeque::new(),
            pending: HashMap::new(),
            handlers: HashMap::new(),
            events: Vec::new(),
            filters: NotificationFilters::default(),
            dnd: false,
            keep_dismissed: true,
            desktop_entries: Vec::new(),
        }
    }

    pub fn all(&self) -> &VecDeque<Notification> {
        &self.live
    }
    pub fn delivery(&self, id: u32) -> Option<&Delivery> {
        self.delivery.get(&id)
    }

    pub fn toast_candidates(&self) -> impl Iterator<Item = &Notification> {
        self.live
            .iter()
            .filter(|n| self.delivery(n.id).is_some_and(|d| d.show_toast))
    }

    pub fn invoke_latest_default(&mut self) -> bool {
        let id = self
            .live
            .iter()
            .rev()
            .find(|n| n.has_action("default"))
            .map(|n| n.id);
        id.is_some_and(|id| self.invoke_action(id, "default", "", true))
    }

    pub fn history(&self) -> &HistorySnapshot {
        &self.history
    }
    pub fn merge_restored_history(&mut self, mut loaded: HistorySnapshot) {
        let Some(pending) = self.pending_restore.take() else {
            return;
        };
        let rebase =
            self.history.next_id > 1 || !self.history.entries.is_empty() || !self.live.is_empty();
        self.history.next_id = self.history.next_id.max(loaded.next_id);
        self.history.change_serial = self.history.change_serial.max(loaded.change_serial);
        loaded
            .entries
            .retain(|entry| !pending.cleared && !pending.removed.contains(&entry.notification.id));
        if rebase {
            for entry in &mut loaded.entries {
                entry.notification.id = self.allocate_id();
            }
            for entry in &mut self.history.entries {
                self.history.change_serial = self.history.change_serial.wrapping_add(1);
                entry.event_serial = self.history.change_serial;
            }
        }
        loaded.entries.append(&mut self.history.entries);
        while loaded.entries.len() > MAX_HISTORY_ENTRIES {
            loaded.entries.pop_front();
        }
        self.history.entries = loaded.entries;
        self.push_event(NotificationEvent::HistoryChanged);
    }

    pub fn take_events(&mut self) -> Vec<NotificationEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn trim_idle(&mut self) {
        self.events.clear();
        self.events.shrink_to_fit();
        self.live.shrink_to_fit();
        self.history.entries.shrink_to_fit();
        self.suppressed.shrink_to_fit();
        self.pending.shrink_to_fit();
        self.handlers.shrink_to_fit();
    }

    fn push_event(&mut self, event: NotificationEvent) {
        if self.events.len() >= MAX_QUEUED_EVENTS {
            let drop_count = MAX_QUEUED_EVENTS / 2;
            self.events.drain(..drop_count);
        }
        self.events.push(event);
    }
    pub fn set_filters(&mut self, filters: Vec<FilterRule>) {
        self.filters = NotificationFilters::new(filters);
    }
    pub fn dnd(&self) -> bool {
        self.dnd
    }
    pub fn set_dnd(&mut self, value: bool) {
        if self.dnd != value {
            self.dnd = value;
            self.push_event(NotificationEvent::DndChanged(value));
        }
    }

    pub fn register_action_handler(
        &mut self,
        id: u32,
        handler: impl FnMut(&str, &str) + 'static,
    ) -> bool {
        if !self
            .live
            .iter()
            .any(|n| n.id == id && n.data.origin == Origin::Internal)
        {
            return false;
        }
        self.handlers.insert(id, Box::new(handler));
        true
    }

    fn allocate_id(&mut self) -> u32 {
        loop {
            let id = self.history.next_id.max(1);
            self.history.next_id = id.wrapping_add(1).max(1);
            if !self.live.iter().any(|n| n.id == id)
                && !self.suppressed.iter().any(|s| s.0 == id)
                && !self.pending.contains_key(&id)
                && !self.handlers.contains_key(&id)
                && !self.history.entries.iter().any(|e| e.notification.id == id)
            {
                return id;
            }
        }
    }

    pub fn add_or_replace(
        &mut self,
        request: NotificationRequest,
        now: Instant,
        wall_ms: i64,
    ) -> u32 {
        self.add(request, now, wall_ms, None)
    }

    pub fn add_local(&mut self, notification: Notification) {
        let mut request = notification.data;
        request.origin = Origin::Internal;
        request.replaces_id = notification.id;
        request.persist_in_history = true;
        self.add(
            request,
            Instant::now(),
            notification.received_wall_ms,
            Some(notification.id),
        );
    }

    pub fn adopt_external(
        &mut self,
        id: u32,
        mut request: NotificationRequest,
        now: Instant,
        wall_ms: i64,
    ) -> u32 {
        request.origin = Origin::External;
        request.replaces_id = id;
        self.add(request, now, wall_ms, (id != 0).then_some(id))
    }

    fn add(
        &mut self,
        mut request: NotificationRequest,
        now: Instant,
        wall_ms: i64,
        forced_id: Option<u32>,
    ) -> u32 {
        truncate_utf8(&mut request.app_name, MAX_FIELD_BYTES);
        truncate_utf8(&mut request.summary, MAX_FIELD_BYTES);
        truncate_utf8(&mut request.body, MAX_BODY_BYTES);
        if let Some(category) = request.category.as_mut() {
            truncate_utf8(category, MAX_FIELD_BYTES);
        }
        if let Some(icon) = request.icon.as_mut() {
            truncate_utf8(icon, MAX_FIELD_BYTES);
        }
        if let Some(desktop_entry) = request.desktop_entry.as_mut() {
            truncate_utf8(desktop_entry, MAX_FIELD_BYTES);
        }
        request
            .actions
            .truncate((request.actions.len().min(12) / 2) * 2);
        for item in &mut request.actions {
            truncate_utf8(item, MAX_ACTION_BYTES);
        }
        if request
            .image_data
            .as_mut()
            .is_some_and(|image| !image.shrink(256))
        {
            request.image_data = None;
        }
        if request.icon.as_ref().is_none_or(String::is_empty) && request.image_data.is_none() {
            if let Some(entry) = request
                .desktop_entry
                .as_deref()
                .and_then(|key| find_notification_desktop_entry(key, &self.desktop_entries))
                .filter(|entry| !entry.icon.is_empty())
            {
                request.icon = Some(entry.icon.clone());
                request.icon_is_app_icon = true;
            }
        }
        let rule = self.filters.resolve(&request);
        let allowed = rule.is_none_or(|r| {
            r.allowed_urgencies.is_empty() || r.allowed_urgencies.contains(&request.urgency)
        });
        let toast = allowed && rule.is_none_or(|r| r.show_toast);
        let save = allowed
            && rule.is_none_or(|r| r.save_history)
            && !request.transient
            && request.urgency != Urgency::Low
            && (request.origin == Origin::External || request.persist_in_history);
        let sound = toast && rule.is_none_or(|r| r.play_sound);
        if rule.is_some_and(|r| r.bypass_dnd) {
            request.dnd_policy = DndPolicy::Bypass;
        }
        let timeout = rule
            .and_then(|r| r.override_duration)
            .unwrap_or(request.timeout);
        request.timeout =
            if timeout < 0 || (timeout == 0 && rule.is_some_and(|r| !r.allow_permanent)) {
                DEFAULT_TIMEOUT
            } else {
                timeout
            };
        let same_owner = |notification: &Notification| {
            notification.data.origin == request.origin
                && (request.sender.is_empty() || notification.data.sender == request.sender)
        };
        let replace = self
            .live
            .iter()
            .position(|n| n.id == request.replaces_id && same_owner(n));
        let suppressed = self
            .suppressed
            .iter()
            .position(|(id, sender)| *id == request.replaces_id && sender == &request.sender);
        let deferred = self
            .pending
            .get(&request.replaces_id)
            .is_some_and(|sender| sender == &request.sender);
        if deferred {
            self.pending.remove(&request.replaces_id);
        }
        let known_id = replace
            .map(|i| self.live[i].id)
            .or_else(|| suppressed.map(|i| self.suppressed[i].0))
            .or(deferred.then_some(request.replaces_id));
        let requested = known_id.or_else(|| {
            forced_id.filter(|id| {
                !self.live.iter().any(|n| n.id == *id) && !self.pending.contains_key(id)
            })
        });
        if !toast && !save {
            if let Some(index) = replace {
                self.live.remove(index);
                self.paused.remove(&request.replaces_id);
                self.delivery.remove(&request.replaces_id);
                self.push_event(NotificationEvent::Closed {
                    id: request.replaces_id,
                    reason: CloseReason::ClosedByCall,
                });
                self.remove_known_history(request.replaces_id);
                self.handlers.remove(&request.replaces_id);
            }
            if deferred {
                self.remove_known_history(request.replaces_id);
            }
            let id = requested.unwrap_or_else(|| self.allocate_id());
            if suppressed.is_none() {
                self.suppressed.push_back((id, request.sender));
                if self.suppressed.len() > 512 {
                    if let Some((id, sender)) = self.suppressed.pop_front() {
                        self.push_event(NotificationEvent::ExternalClose {
                            id,
                            sender,
                            reason: CloseReason::Expired,
                        });
                    }
                }
            }
            return id;
        }
        if replace.is_none() && requested.is_none() {
            if let Some(duplicate) = self.live.iter().rev().find(|n| {
                same_owner(n)
                    && n.data.app_name == request.app_name
                    && n.data.summary == request.summary
                    && n.data.body == request.body
                    && n.received_time
                        .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1))
            }) {
                return duplicate.id;
            }
        }
        if let Some(i) = suppressed {
            self.suppressed.remove(i);
        }
        if replace.is_none() && self.live.len() >= MAX_LIVE {
            if let Some(victim) = self
                .live
                .iter()
                .find(|n| n.data.urgency != Urgency::Critical)
                .or_else(|| self.live.front())
                .map(|n| n.id)
            {
                self.close(victim, CloseReason::Expired);
            }
        }
        let id = requested.unwrap_or_else(|| self.allocate_id());
        if let Some(i) = replace {
            if request.sender.is_empty() {
                request.sender.clone_from(&self.live[i].data.sender);
            }
        }
        request.replaces_id = 0;
        let changed = replace.is_none_or(|i| self.live[i].data != request);
        let timeout_ms = i64::from(request.timeout);
        let show_toast = toast
            && (!self.dnd
                || request.dnd_policy != DndPolicy::Respect
                || request.urgency == Urgency::Critical);
        let play_sound = sound && (!self.dnd || request.dnd_policy == DndPolicy::Bypass);
        self.paused.remove(&id);
        self.delivery.insert(
            id,
            Delivery {
                show_toast: toast,
                save_to_history: save,
                play_sound,
                urgency: request.urgency,
                dnd_policy: request.dnd_policy,
            },
        );
        let notification = Notification {
            id,
            expiry_time: (timeout_ms > 0)
                .then(|| now.checked_add(Duration::from_millis(timeout_ms as u64)))
                .flatten(),
            received_time: Some(now),
            received_wall_ms: wall_ms,
            expiry_wall_ms: if timeout_ms > 0 {
                wall_ms.saturating_add(timeout_ms)
            } else {
                0
            },
            data: request,
        };
        if save {
            self.history.entries.retain(|e| e.notification.id != id);
            self.touch_history();
            self.history.entries.push_back(HistoryEntry {
                notification: notification.clone(),
                active: true,
                seen: false,
                close_reason: None,
                event_serial: self.history.change_serial,
            });
            while self.history.entries.len() > MAX_HISTORY_ENTRIES {
                if let Some(old) = self.history.entries.pop_front() {
                    self.complete_pending(
                        old.notification.id,
                        old.close_reason.unwrap_or(CloseReason::Expired),
                    );
                }
            }
        } else {
            self.remove_known_history(id);
        }
        if let Some(i) = replace {
            self.live[i] = notification;
            if changed && show_toast {
                self.push_event(NotificationEvent::Updated(id));
            }
        } else {
            self.live.push_back(notification);
            if show_toast {
                self.push_event(NotificationEvent::Added(id));
            }
            if play_sound {
                self.push_event(NotificationEvent::PlaySound);
            }
        }
        id
    }

    fn touch_history(&mut self) {
        self.history.change_serial = self.history.change_serial.wrapping_add(1);
        self.push_event(NotificationEvent::HistoryChanged);
    }

    fn complete_pending(&mut self, id: u32, reason: CloseReason) -> bool {
        let Some(sender) = self.pending.remove(&id) else {
            return false;
        };
        self.handlers.remove(&id);
        if !sender.is_empty() {
            self.push_event(NotificationEvent::ExternalClose { id, reason, sender });
        }
        true
    }

    pub fn remove_history(&mut self, id: u32) {
        if !self
            .history
            .entries
            .iter()
            .any(|entry| entry.notification.id == id)
            && self
                .pending_restore
                .as_mut()
                .is_some_and(|pending| !pending.cleared && pending.removed.insert(id))
        {
            self.touch_history();
            return;
        }
        self.remove_known_history(id);
    }

    fn remove_known_history(&mut self, id: u32) {
        let before = self.history.entries.len();
        self.history.entries.retain(|e| e.notification.id != id);
        if before != self.history.entries.len() {
            self.complete_pending(id, CloseReason::Expired);
            self.touch_history();
        }
    }

    pub fn clear_history(&mut self) {
        if let Some(pending) = &mut self.pending_restore {
            pending.cleared = true;
            pending.removed.clear();
        } else if self.history.entries.is_empty() {
            return;
        }
        self.history.entries.clear();
        let ids: Vec<_> = self.pending.keys().copied().collect();
        for id in ids {
            self.complete_pending(id, CloseReason::Expired);
        }
        self.touch_history();
    }

    pub fn prune_history(&mut self, before_ms: i64) {
        let ids: Vec<_> = self
            .history
            .entries
            .iter()
            .filter(|e| {
                !e.active
                    && e.notification.received_wall_ms > 0
                    && e.notification.received_wall_ms < before_ms
            })
            .map(|e| e.notification.id)
            .collect();
        for id in ids {
            self.remove_known_history(id);
        }
    }

    pub fn has_unread(&self) -> bool {
        self.history.entries.iter().any(|e| !e.seen)
    }
    pub fn mark_seen(&mut self) {
        if self.has_unread() {
            for entry in &mut self.history.entries {
                entry.seen = true;
            }
            self.touch_history();
        }
    }

    pub fn close(&mut self, id: u32, reason: CloseReason) -> bool {
        self.delivery.remove(&id);
        self.paused.remove(&id);
        if let Some(i) = self.suppressed.iter().position(|s| s.0 == id) {
            if let Some((_, sender)) = self.suppressed.remove(i) {
                self.push_event(NotificationEvent::ExternalClose { id, reason, sender });
            }
            return true;
        }
        let history = self
            .history
            .entries
            .iter()
            .position(|e| e.notification.id == id);
        let live = self
            .live
            .iter()
            .position(|n| n.id == id)
            .and_then(|i| self.live.remove(i));
        if let Some(n) = live {
            self.push_event(NotificationEvent::Closed { id, reason });
            if history.is_some()
                && reason == CloseReason::Expired
                && n.data
                    .actions
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|pair| !pair[0].is_empty())
            {
                self.pending.insert(id, n.data.sender);
            } else {
                self.handlers.remove(&id);
                if n.data.origin == Origin::External {
                    self.push_event(NotificationEvent::ExternalClose {
                        id,
                        reason,
                        sender: n.data.sender,
                    });
                }
            }
        } else if !self.complete_pending(id, reason) {
            return false;
        }
        if let Some(i) = history {
            if reason == CloseReason::Dismissed && !self.keep_dismissed {
                self.remove_known_history(id);
            } else {
                let entry = &mut self.history.entries[i];
                entry.active = false;
                entry.close_reason = Some(reason);
                if !self.pending.contains_key(&id) {
                    entry.notification.data.actions.clear();
                }
                self.touch_history();
            }
        }
        true
    }

    pub fn set_pause_reasons(&mut self, id: u32, reasons: PauseReasons, now: Instant) -> bool {
        if reasons == PauseReasons::default() {
            if let Some((remaining, _)) = self.paused.remove(&id) {
                self.resume_expiry(id, now, remaining);
                return true;
            }
        } else if let Some((_, active)) = self.paused.get_mut(&id) {
            *active = reasons;
        } else if let Some(remaining) = self.pause_expiry(id, now) {
            self.paused.insert(id, (remaining, reasons));
            return true;
        }
        false
    }

    pub fn next_expiry(&self) -> Option<Instant> {
        self.live.iter().filter_map(|n| n.expiry_time).min()
    }
    pub fn expire(&mut self, now: Instant) {
        let ids: Vec<_> = self
            .live
            .iter()
            .filter(|n| n.expiry_time.is_some_and(|deadline| deadline <= now))
            .map(|n| n.id)
            .collect();
        for id in ids {
            self.close(id, CloseReason::Expired);
        }
    }
    pub fn pause_expiry(&mut self, id: u32, now: Instant) -> Option<Duration> {
        self.live
            .iter_mut()
            .find(|n| n.id == id)?
            .expiry_time
            .take()
            .map(|time| time.saturating_duration_since(now))
    }
    pub fn resume_expiry(&mut self, id: u32, now: Instant, remaining: Duration) {
        if let Some(n) = self
            .live
            .iter_mut()
            .find(|n| n.id == id && n.data.timeout > 0)
        {
            n.expiry_time = now.checked_add(remaining);
        }
    }

    pub fn update_body(&mut self, id: u32, mut body: String) -> bool {
        truncate_utf8(&mut body, MAX_BODY_BYTES);
        let Some(n) = self
            .live
            .iter_mut()
            .find(|n| n.id == id && n.data.body != body)
        else {
            return false;
        };
        n.data.body = body;
        if let Some(row) = self
            .history
            .entries
            .iter_mut()
            .find(|e| e.notification.id == id)
        {
            row.notification.data.body.clone_from(&n.data.body);
            self.touch_history();
        }
        self.push_event(NotificationEvent::Updated(id));
        true
    }

    fn invokable(&self, id: u32, key: &str) -> Option<(Origin, String, bool)> {
        let n = self.live.iter().find(|n| n.id == id).or_else(|| {
            self.pending
                .contains_key(&id)
                .then(|| {
                    self.history
                        .entries
                        .iter()
                        .find(|e| e.notification.id == id)
                        .map(|e| &e.notification)
                })
                .flatten()
        })?;
        n.has_action(key)
            .then(|| (n.data.origin, n.data.sender.clone(), n.data.resident))
    }

    pub fn invoke_action(&mut self, id: u32, key: &str, token: &str, close: bool) -> bool {
        if key == INLINE_REPLY {
            return false;
        }
        let Some((origin, sender, resident)) = self.invokable(id, key) else {
            return false;
        };
        if origin == Origin::External {
            self.push_event(NotificationEvent::Action {
                id,
                key: key.into(),
                token: token.into(),
                sender,
            });
        } else if let Some(handler) = self.handlers.get_mut(&id) {
            handler(key, token);
        }
        self.after_invocation(id, close && !resident);
        true
    }

    pub fn invoke_reply(&mut self, id: u32, text: &str, token: &str, close: bool) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let Some((Origin::External, sender, resident)) = self.invokable(id, INLINE_REPLY) else {
            return false;
        };
        self.push_event(NotificationEvent::Reply {
            id,
            text: text.into(),
            token: token.into(),
            sender,
        });
        self.after_invocation(id, close && !resident);
        true
    }

    fn after_invocation(&mut self, id: u32, close: bool) {
        if self.pending.contains_key(&id) {
            self.close(id, CloseReason::Expired);
        } else if close {
            self.close(id, CloseReason::Dismissed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification_history_store::HistoryStore;
    use kaze_security::{initialize_security_primitives, SecureKey};

    #[test]
    fn sound_events_respect_filters_dnd_and_replacements() {
        for (dnd, sound, bypass, expected) in [
            (false, true, false, true),
            (false, false, false, false),
            (true, true, false, false),
            (true, true, true, true),
        ] {
            let mut manager = NotificationManager::default();
            manager.set_dnd(dnd);
            manager.set_filters(vec![FilterRule {
                match_token: "chat".into(),
                play_sound: sound,
                bypass_dnd: bypass,
                ..Default::default()
            }]);
            let mut request = NotificationRequest {
                app_name: "chat".into(),
                summary: "Hello".into(),
                ..Default::default()
            };
            let now = Instant::now();
            request.replaces_id = manager.add_or_replace(request.clone(), now, 1);
            assert_eq!(
                manager
                    .take_events()
                    .contains(&NotificationEvent::PlaySound),
                expected
            );
            request.summary = "Updated".into();
            manager.add_or_replace(request, now, 2);
            assert!(!manager
                .take_events()
                .contains(&NotificationEvent::PlaySound));
        }
    }

    #[test]
    fn managed_identity_delivery_pause_and_deferred_close() {
        let now = Instant::now();
        let mut manager = NotificationManager::default();
        let request = NotificationRequest {
            sender: "peer".into(),
            summary: "one".into(),
            timeout: 1000,
            actions: vec!["default".into(), "Open".into()],
            ..Default::default()
        };
        let id = manager.add_or_replace(request.clone(), now, 1);
        assert_eq!(manager.add_or_replace(request.clone(), now, 1), id);
        let serial = manager.history().change_serial;
        manager.mark_seen();
        assert!(manager.history().change_serial > serial);
        assert_eq!(
            manager.add_or_replace(
                NotificationRequest {
                    replaces_id: id,
                    body: "two".into(),
                    ..request.clone()
                },
                now,
                2
            ),
            id
        );
        for (ms, reasons) in [
            (
                200,
                PauseReasons {
                    queued: true,
                    ..Default::default()
                },
            ),
            (
                5000,
                PauseReasons {
                    hovered: true,
                    ..Default::default()
                },
            ),
            (
                6000,
                PauseReasons {
                    replying: true,
                    ..Default::default()
                },
            ),
        ] {
            manager.set_pause_reasons(id, reasons, now + Duration::from_millis(ms));
            assert!(manager.next_expiry().is_none());
        }
        manager.set_pause_reasons(id, PauseReasons::default(), now + Duration::from_secs(8));
        assert_eq!(
            manager.next_expiry(),
            Some(now + Duration::from_millis(8800))
        );
        manager.expire(now + Duration::from_secs(9));
        assert!(!manager
            .take_events()
            .iter()
            .any(|e| matches!(e, NotificationEvent::ExternalClose { .. })));
        assert!(manager.invoke_action(id, "default", "", true));
        let events = manager.take_events();
        assert!(matches!(
            events.first(),
            Some(NotificationEvent::Action { .. })
        ));
        assert!(events.iter().any(|e| matches!(
            e,
            NotificationEvent::ExternalClose {
                reason: CloseReason::Expired,
                ..
            }
        )));
        manager.add_or_replace(request.clone(), now, 3);
        let other = manager.add_or_replace(
            NotificationRequest {
                summary: "other".into(),
                actions: vec!["delete".into(), "Delete".into()],
                ..request
            },
            now,
            4,
        );
        assert!(manager.invoke_latest_default());
        assert!(!manager.invoke_latest_default());
        assert_eq!(manager.all()[0].id, other);
    }

    #[test]
    fn inline_reply_dnd_bypass_pause_resume_and_history_store() -> std::io::Result<()> {
        assert!(initialize_security_primitives());
        let mut manager = NotificationManager::default();
        manager.set_dnd(true);
        manager.set_filters(vec![FilterRule {
            name: "chat".into(),
            match_token: "chatapp".into(),
            bypass_dnd: true,
            ..Default::default()
        }]);
        let now = Instant::now();
        let id = manager.adopt_external(
            0,
            NotificationRequest {
                app_name: "ChatApp".into(),
                summary: "Bob".into(),
                body: "Hi".into(),
                sender: ":1.5".into(),
                timeout: 5000,
                actions: vec!["inline-reply".into(), "Reply".into()],
                ..Default::default()
            },
            now,
            1000,
        );
        let events = manager.take_events();
        assert!(events.contains(&NotificationEvent::Added(id)));
        let remaining = manager
            .pause_expiry(id, now + Duration::from_secs(2))
            .expect("remaining");
        assert_eq!(remaining, Duration::from_secs(3));
        manager.expire(now + Duration::from_secs(10));
        assert_eq!(manager.all().len(), 1);
        manager.resume_expiry(id, now + Duration::from_secs(10), remaining);
        assert!(!manager.invoke_reply(id, "   ", "", true));
        assert!(manager.invoke_reply(id, "Hello", "tok", true));
        let events = manager.take_events();
        assert!(events.iter().any(|e| matches!(
            e,
            NotificationEvent::Reply { id: eid, text, token, .. }
                if *eid == id && text == "Hello" && token == "tok"
        )));
        assert!(manager.all().is_empty());

        let dir = tempfile::tempdir()?;
        let store = HistoryStore::new(dir.path().join("history.enc"))?;
        let key = SecureKey::from_bytes(&[7; 32]).expect("key");
        store.save(manager.history(), &key)?;
        let loaded = store.load(&key)?;
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].notification.data.summary, "Bob");
        Ok(())
    }

    #[test]
    fn notification_churn_2500_cycles_remains_bounded_after_expiry_and_trim_idle() {
        let mut manager = NotificationManager::default();
        let start = Instant::now();
        for idx in 0u32..2500 {
            let now = start + Duration::from_millis(u64::from(idx) * 20);
            let _ = manager.add_or_replace(
                NotificationRequest {
                    origin: Origin::External,
                    app_name: "SoakApp".into(),
                    summary: format!("Soak {idx}"),
                    body: format!("Payload body {idx}"),
                    sender: format!(":1.{}", idx % 64),
                    timeout: 500,
                    persist_in_history: true,
                    ..Default::default()
                },
                now,
                i64::from(idx) * 20,
            );
            if idx % 25 == 0 {
                manager.expire(now + Duration::from_millis(600));
            }
        }
        assert!(manager.events.len() <= MAX_QUEUED_EVENTS);
        manager.expire(start + Duration::from_secs(3600));
        manager.trim_idle();
        assert!(manager.all().is_empty());
        assert_eq!(manager.all().capacity(), 0);
        assert!(manager.history().entries.len() <= MAX_HISTORY_ENTRIES);
        assert!(manager.events.is_empty());
        assert_eq!(manager.events.capacity(), 0);
        assert!(manager.pending.is_empty());
        assert!(manager.handlers.is_empty());
    }

    #[test]
    fn resident_notification_preserves_live_item_on_action_and_reply() {
        let mut manager = NotificationManager::default();
        let now = Instant::now();
        let id = manager.adopt_external(
            0,
            NotificationRequest {
                app_name: "Chat".into(),
                summary: "Pinned thread".into(),
                body: "Stay open".into(),
                sender: ":1.9".into(),
                timeout: 0,
                resident: true,
                actions: vec![
                    "open".into(),
                    "Open".into(),
                    "inline-reply".into(),
                    "Reply".into(),
                ],
                ..Default::default()
            },
            now,
            1000,
        );
        let _ = manager.take_events();
        assert!(manager.invoke_action(id, "open", "tok-1", true));
        assert_eq!(manager.all().len(), 1);
        assert!(manager.invoke_reply(id, "ping", "tok-2", true));
        assert_eq!(manager.all().len(), 1);
        assert!(manager.close(id, CloseReason::Dismissed));
        assert!(manager.all().is_empty());
    }
}
