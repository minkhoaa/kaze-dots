use super::*;

fn duration_ceil_secs(d: Duration) -> u64 {
    d.as_secs().saturating_add(u64::from(d.subsec_nanos() > 0))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum FocusTimerState {
    #[default]
    Idle,
    Running {
        deadline: Instant,
        total_secs: u64,
        label: String,
        dnd_restore_off: bool,
        last_displayed_secs: u64,
    },
    Paused {
        remaining: Duration,
        total_secs: u64,
        label: String,
        dnd_restore_off: bool,
    },
}

impl ShellGuiState {
    pub(super) fn is_valid_otp_code(code: &str) -> bool {
        (4..=8).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit())
    }

    pub(super) fn notification_mute_filter_slug(app: &str) -> Option<String> {
        let mut slug = String::from("mute-");
        let mut last_dash = true;
        for b in app.trim().bytes() {
            if slug.len() >= 48 {
                break;
            }
            if b.is_ascii_alphanumeric() {
                slug.push(b.to_ascii_lowercase() as char);
                last_dash = false;
            } else if !last_dash {
                slug.push('-');
                last_dash = true;
            }
        }
        while slug.ends_with('-') {
            slug.pop();
        }
        (slug.len() > "mute-".len()).then_some(slug)
    }

    pub(super) fn muted_notification_apps_list(&self) -> Vec<String> {
        let mut apps = Vec::new();
        for filter in &self.settings.config.notification.filters {
            let token = filter.r#match.trim();
            if filter.enabled
                && !filter.show_toast
                && filter.match_content.is_empty()
                && !token.is_empty()
            {
                let lower = token.to_ascii_lowercase();
                if !apps.contains(&lower) {
                    apps.push(lower);
                }
            }
        }
        apps
    }

    #[cfg(test)]
    pub(super) fn is_notification_app_muted(&self, app: &str) -> bool {
        let app_norm = app.trim();
        if app_norm.is_empty() {
            return false;
        }
        self.settings.config.notification.filters.iter().any(|f| {
            f.enabled
                && !f.show_toast
                && f.match_content.is_empty()
                && !f.r#match.trim().is_empty()
                && f.r#match.trim().eq_ignore_ascii_case(app_norm)
        })
    }

    pub(super) fn toggle_mute_notification_app(&mut self, app: &str) -> bool {
        let app_norm = app.trim().to_ascii_lowercase();
        if app_norm.is_empty() || app_norm == "kaze-shell" {
            return false;
        }
        let matching_rules: Vec<(String, bool)> = self
            .settings
            .config
            .notification
            .filters
            .iter()
            .filter(|f| {
                f.enabled
                    && !f.show_toast
                    && f.match_content.is_empty()
                    && f.r#match.trim().eq_ignore_ascii_case(&app_norm)
            })
            .map(|f| (f.name.clone(), f.name.starts_with("mute-")))
            .collect();
        if !matching_rules.is_empty() {
            for (name, is_auto) in &matching_rules {
                if name.is_empty() {
                    continue;
                }
                if *is_auto {
                    self.pending_settings_clears
                        .push(format!("notification.filter.{name}"));
                } else {
                    self.pending_settings_patches.push(SettingsPatch {
                        path: format!("notification.filter.{name}.enabled"),
                        value: serde_json::Value::Bool(false),
                    });
                }
            }
            self.settings.config.notification.filters.retain_mut(|f| {
                if f.enabled && !f.show_toast && f.r#match.trim().eq_ignore_ascii_case(&app_norm) {
                    if f.name.starts_with("mute-") {
                        return false;
                    }
                    f.enabled = false;
                }
                true
            });
            self.mark_toast_dirty();
            self.mark_bar_dirty();
            self.mark_panel_dirty();
            return false;
        }

        let Some(slug) = Self::notification_mute_filter_slug(&app_norm) else {
            return false;
        };
        let rule = kaze_config::config_types::NotificationFilterConfig {
            name: slug.clone(),
            enabled: true,
            r#match: app_norm.clone(),
            match_content: String::new(),
            show_toast: false,
            save_history: true,
            play_sound: false,
            bypass_dnd: false,
            allow_permanent: true,
            override_duration: None,
            allowed_urgencies: Vec::new(),
        };
        if let Some(existing) = self
            .settings
            .config
            .notification
            .filters
            .iter_mut()
            .find(|f| f.name == slug)
        {
            *existing = rule;
        } else {
            self.settings.config.notification.filters.push(rule);
        }
        self.pending_settings_patches.push(SettingsPatch {
            path: format!("notification.filter.{slug}.match"),
            value: serde_json::Value::String(app_norm.clone()),
        });
        self.pending_settings_patches.push(SettingsPatch {
            path: format!("notification.filter.{slug}.enabled"),
            value: serde_json::Value::Bool(true),
        });
        self.pending_settings_patches.push(SettingsPatch {
            path: format!("notification.filter.{slug}.show_toast"),
            value: serde_json::Value::Bool(false),
        });
        self.pending_settings_patches.push(SettingsPatch {
            path: format!("notification.filter.{slug}.save_history"),
            value: serde_json::Value::Bool(true),
        });
        self.pending_settings_patches.push(SettingsPatch {
            path: format!("notification.filter.{slug}.play_sound"),
            value: serde_json::Value::Bool(false),
        });
        let mut removed_ids = HashSet::new();
        self.notifications.items.retain(|n| {
            let muted = n.data.app_name.trim().eq_ignore_ascii_case(&app_norm);
            if muted {
                removed_ids.insert(n.id);
            }
            !muted
        });
        if !removed_ids.is_empty() {
            for id in &removed_ids {
                self.clear_toast_interaction_for(*id);
            }
        }
        self.toast_expanded_groups.remove(&app_norm);
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        self.mark_panel_dirty();
        true
    }

    pub(super) fn sync_notifications_from_config(&self, services: &mut BackendServices) -> bool {
        let rules = self
            .settings
            .config
            .notification
            .filters
            .iter()
            .map(|f| kaze_notification::notification_filter::FilterRule {
                name: f.name.clone(),
                enabled: f.enabled,
                match_token: f.r#match.clone(),
                match_content: f.match_content.clone(),
                show_toast: f.show_toast,
                save_history: f.save_history,
                play_sound: f.play_sound,
                bypass_dnd: f.bypass_dnd,
                allow_permanent: f.allow_permanent,
                override_duration: f.override_duration,
                allowed_urgencies: f
                    .allowed_urgencies
                    .iter()
                    .filter_map(|u| match u.to_ascii_lowercase().as_str() {
                        "low" => Some(kaze_notification::Urgency::Low),
                        "normal" => Some(kaze_notification::Urgency::Normal),
                        "critical" => Some(kaze_notification::Urgency::Critical),
                        _ => None,
                    })
                    .collect(),
            })
            .collect();
        services.notifications.set_filters(rules);
        services.notifications.keep_dismissed =
            self.settings.config.notification.keep_dismissed_in_history;
        services.deliver_migration_reminder()
    }

    pub(super) fn connected_focus(&self) -> Option<&str> {
        self.focused_output
            .as_deref()
            .filter(|name| self.output_sizes.contains_key(*name))
    }

    pub(super) fn sync_toast_outputs(&mut self, primary: Option<&str>) {
        if !self.settings.config.notification.follow_focused_output {
            self.toast_outputs.clear();
            return;
        }
        self.toast_outputs.retain(|id, name| {
            self.output_sizes.contains_key(name)
                && self.notifications.items.iter().any(|item| item.id == *id)
        });
        let Some(target) = self.connected_focus().or(primary).map(str::to_owned) else {
            return;
        };
        for item in &self.notifications.items {
            self.toast_outputs
                .entry(item.id)
                .or_insert_with(|| target.clone());
        }
    }

    pub(super) fn toast_visible(item: &Notification, dnd: bool) -> bool {
        !dnd || item.data.urgency == kaze_notification::Urgency::Critical
            || item.data.dnd_policy != kaze_notification::DndPolicy::Respect
    }

    pub(super) fn sync_toast_deadlines(&mut self, services: &mut BackendServices, now: Instant) {
        use kaze_notification::notification_manager::PauseReasons;
        let visible: HashSet<_> = self.toast_hits.values().map(|(id, _)| *id).collect();
        let replying = self.toast_reply_state.as_ref().map(|(id, _, _)| *id);
        let dragging = self.toast_drag.as_ref().map(|drag| drag.notif_id);
        for item in &mut self.notifications.items {
            if !self.managed_notifications.contains(&item.id) {
                continue;
            }
            let reasons = PauseReasons {
                hovered: self.hovered_toast_id == Some(item.id) || dragging == Some(item.id),
                replying: replying == Some(item.id),
                queued: !visible.is_empty()
                    && !visible.contains(&item.id)
                    && Self::toast_visible(item, self.notifications.dnd),
            };
            if services
                .notifications
                .set_pause_reasons(item.id, reasons, now)
                && reasons == PauseReasons::default()
            {
                item.expiry_time = services
                    .notifications
                    .all()
                    .iter()
                    .find(|n| n.id == item.id)
                    .and_then(|n| n.expiry_time);
                self.toast_paused_remaining.remove(&item.id);
            }
        }
    }

    pub(super) fn forward_notification_events(
        services: &mut BackendServices,
        map: &mut HashMap<u32, u32>,
        live: &LiveBackends,
    ) {
        use kaze_notification::notifications::NotificationEvent;
        for event in services.notifications.take_events() {
            match event {
                NotificationEvent::PlaySound if services.is_live() => {
                    live.request_notification_sound()
                }
                NotificationEvent::ExternalClose { id, reason, .. }
                    if map.remove(&id).is_some() =>
                {
                    live.close_notification(id, reason)
                }
                NotificationEvent::Action { id, key, token, .. } if map.contains_key(&id) => {
                    live.invoke_notification_action_full(id, key, String::new(), token)
                }
                NotificationEvent::Reply {
                    id, text, token, ..
                } if map.contains_key(&id) => {
                    live.invoke_notification_action_full(id, "inline-reply".into(), text, token)
                }
                _ => {}
            }
        }
    }

    pub fn sync_notifications_from_backend(&mut self, services: &BackendServices) {
        let items: Vec<Notification> = services.notifications.toast_candidates().cloned().collect();
        self.managed_notifications = items.iter().map(|item| item.id).collect();
        let now = Instant::now();
        let replying = self.toast_reply_state.as_ref().map(|(id, _, _)| *id);
        let dragging = self.toast_drag.as_ref().map(|d| d.notif_id);
        self.load_notification_snapshot(services.notifications.history());
        self.notifications.items = items
            .into_iter()
            .filter(|item| {
                self.live_mode
                    || (Some(item.id) == self.hovered_toast_id
                        || Some(item.id) == replying
                        || Some(item.id) == dragging
                        || self.toast_paused_remaining.contains_key(&item.id)
                        || item.expiry_time.is_none_or(|deadline| deadline > now))
            })
            .collect();
        if self.last_config_problem.is_some()
            && !self.notifications.items.iter().any(|item| item.id == 9950)
        {
            if let Some(problem_notif) = self
                .notification_history
                .iter()
                .find(|item| item.id == 9950 && item.expiry_time.is_none_or(|d| d > now))
                .cloned()
            {
                self.notifications.items.push(problem_notif);
            }
        }
        let active_ids: HashSet<u32> = self.notifications.items.iter().map(|i| i.id).collect();
        let active_apps: HashSet<String> = self
            .notifications
            .items
            .iter()
            .map(|i| i.data.app_name.trim().to_ascii_lowercase())
            .filter(|a| !a.is_empty())
            .collect();
        self.toast_paused_remaining
            .retain(|id, _| active_ids.contains(id));
        self.toast_expanded_ids.retain(|id| active_ids.contains(id));
        self.toast_scroll_accum
            .retain(|id, _| active_ids.contains(id));
        self.toast_expanded_groups
            .retain(|app| active_apps.contains(app));
        if self
            .hovered_toast_id
            .is_some_and(|id| !active_ids.contains(&id))
        {
            self.hovered_toast_id = None;
        }
        if self
            .toast_hover_hit
            .as_ref()
            .is_some_and(|(id, _)| !active_ids.contains(id))
        {
            self.toast_hover_hit = None;
        }
        if self
            .toast_drag
            .as_ref()
            .is_some_and(|d| !active_ids.contains(&d.notif_id))
        {
            self.toast_drag = None;
        }
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(id, _, _)| !active_ids.contains(id))
        {
            self.toast_reply_state = None;
        }
        self.sync_toast_outputs(None);
        self.sync_notification_storage_status(services);
        self.notifications.dnd = services.notifications.dnd();
        self.control_center.dnd = self.notifications.dnd;
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::Notifications)
            || self.panel_manager.active() == Some(&PanelId::ControlCenter)
        {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn prune_notification_history(&mut self) {
        if self.notification_history.len() > 100 {
            let excess = self.notification_history.len() - 100;
            self.notification_history.drain(..excess);
        }
        if !self.cc_expanded_notifications.is_empty() || self.cc_reply_state.is_some() {
            let valid_ids: HashSet<u32> = self.notification_history.iter().map(|n| n.id).collect();
            self.cc_expanded_notifications
                .retain(|id| valid_ids.contains(id));
            if self
                .cc_reply_state
                .as_ref()
                .is_some_and(|(id, _, _)| !valid_ids.contains(id))
            {
                self.cc_reply_state = None;
            }
        }
    }

    pub(super) fn load_notification_snapshot(
        &mut self,
        snapshot: &kaze_notification::notification_history_store::HistorySnapshot,
    ) {
        self.notification_history = snapshot
            .entries
            .iter()
            .map(|entry| entry.notification.clone())
            .collect();
        self.prune_notification_history();
    }

    pub(super) fn push_transient_notification(
        &mut self,
        id: u32,
        app_name: String,
        summary: String,
        body: String,
        ttl: Duration,
    ) {
        self.notifications.items.retain(|item| item.id != id);
        self.toast_paused_remaining.remove(&id);
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.toast_reply_state = None;
        }
        if self
            .cc_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.cc_reply_state = None;
        }
        let now = Instant::now();
        let received_wall_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let item = Notification {
            id,
            data: NotificationRequest {
                app_name,
                summary,
                body,
                ..NotificationRequest::default()
            },
            received_wall_ms,
            expiry_time: now.checked_add(ttl),
            ..Notification::default()
        };
        self.notifications.push(item);
        self.sync_toast_outputs(None);
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Notifications | PanelId::ControlCenter)
        ) {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn push_notification(
        &mut self,
        id: u32,
        app_name: String,
        summary: String,
        body: String,
    ) {
        self.notifications.items.retain(|item| item.id != id);
        self.toast_paused_remaining.remove(&id);
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.toast_reply_state = None;
        }
        if self
            .cc_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.cc_reply_state = None;
        }
        let received_wall_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let item = Notification {
            id,
            data: NotificationRequest {
                app_name,
                summary,
                body,
                ..NotificationRequest::default()
            },
            received_wall_ms,
            ..Notification::default()
        };
        if self.live_mode {
            self.pending_notification_ops
                .push(NotificationSyncOp::AddLocal(Box::new(item.clone())));
        }
        self.notifications.push(item);
        self.sync_toast_outputs(None);
        if let Some(pushed) = self.notifications.items.last().cloned() {
            self.notification_history.retain(|entry| entry.id != id);
            self.notification_history.push(pushed);
            self.prune_notification_history();
        }
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Notifications | PanelId::ControlCenter)
        ) {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn is_toast_interaction_paused(&self, notif_id: u32) -> bool {
        self.hovered_toast_id == Some(notif_id)
            || self
                .toast_reply_state
                .as_ref()
                .is_some_and(|(id, _, _)| *id == notif_id)
            || self
                .toast_drag
                .as_ref()
                .is_some_and(|d| d.notif_id == notif_id)
    }

    pub(super) fn pause_toast_expiry(&mut self, notif_id: u32, now: Instant) {
        if self.toast_paused_remaining.contains_key(&notif_id) {
            return;
        }
        if let Some(item) = self
            .notifications
            .items
            .iter()
            .find(|item| item.id == notif_id)
        {
            if let Some(deadline) = item.expiry_time {
                let rem = deadline.saturating_duration_since(now);
                self.toast_paused_remaining.insert(notif_id, rem);
            }
        }
    }

    pub(super) fn resume_toast_expiry(&mut self, notif_id: u32, now: Instant, min_grace: Duration) {
        if self.is_toast_interaction_paused(notif_id) {
            return;
        }
        let Some(rem) = self.toast_paused_remaining.remove(&notif_id) else {
            return;
        };
        let effective = rem.max(min_grace);
        if let Some(item) = self
            .notifications
            .items
            .iter_mut()
            .find(|item| item.id == notif_id)
        {
            if let Some(old_deadline) = item.expiry_time {
                let new_deadline = now + effective;
                if let Some(old_received) = item.received_time {
                    let total = old_deadline.saturating_duration_since(old_received);
                    item.received_time = new_deadline.checked_sub(total).or(Some(now));
                }
                item.expiry_time = Some(new_deadline);
            }
        }
    }

    pub(super) fn clear_toast_interaction_for(&mut self, notif_id: u32) {
        self.toast_paused_remaining.remove(&notif_id);
        self.toast_expanded_ids.remove(&notif_id);
        self.toast_scroll_accum.remove(&notif_id);
        if self.hovered_toast_id == Some(notif_id) {
            self.hovered_toast_id = None;
        }
        if self
            .toast_hover_hit
            .as_ref()
            .is_some_and(|(id, _)| *id == notif_id)
        {
            self.toast_hover_hit = None;
        }
        if self
            .toast_drag
            .as_ref()
            .is_some_and(|d| d.notif_id == notif_id)
        {
            self.toast_drag = None;
        }
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(id, _, _)| *id == notif_id)
        {
            self.toast_reply_state = None;
        }
    }

    pub(super) fn clear_all_toast_interactions(&mut self) {
        self.toast_paused_remaining.clear();
        self.hovered_toast_id = None;
        self.toast_hover_hit = None;
        self.toast_drag = None;
        self.toast_reply_state = None;
        self.toast_expanded_ids.clear();
        self.toast_expanded_groups.clear();
        self.toast_scroll_accum.clear();
    }

    pub(super) fn find_window_for_notification(&self, notif: &Notification) -> Option<String> {
        let mut keys: Vec<String> = Vec::new();
        if let Some(entry) = notif.data.desktop_entry.as_deref() {
            let trimmed = entry.trim();
            if !trimmed.is_empty() {
                keys.push(trimmed.to_ascii_lowercase());
            }
            let stripped = trimmed
                .strip_suffix(".desktop")
                .or_else(|| trimmed.strip_suffix(".DESKTOP"))
                .unwrap_or(trimmed);
            if !stripped.is_empty() {
                let stripped_lower = stripped.to_ascii_lowercase();
                if !keys.contains(&stripped_lower) {
                    keys.push(stripped_lower);
                }
                if let Some(last) = stripped.rsplit('.').next() {
                    if !last.is_empty() && last.len() < stripped.len() {
                        let last_lower = last.to_ascii_lowercase();
                        if !keys.contains(&last_lower) {
                            keys.push(last_lower);
                        }
                    }
                }
            }
        }
        let app = notif.data.app_name.trim();
        if !app.is_empty() {
            let app_lower = app.to_ascii_lowercase();
            if !keys.contains(&app_lower) {
                keys.push(app_lower);
            }
        }
        if keys.is_empty() {
            return None;
        }
        for key in &keys {
            if let Some(win) = self
                .running_windows
                .iter()
                .find(|w| w.app_id.trim().eq_ignore_ascii_case(key))
            {
                return Some(win.id.clone());
            }
        }
        for key in &keys {
            if let Some(win) = self.running_windows.iter().find(|w| {
                let app_id = w.app_id.trim();
                let app_base = app_id
                    .strip_suffix(".desktop")
                    .or_else(|| app_id.strip_suffix(".DESKTOP"))
                    .unwrap_or(app_id);
                app_base.eq_ignore_ascii_case(key)
                    || app_base
                        .rsplit('.')
                        .next()
                        .is_some_and(|seg| seg.eq_ignore_ascii_case(key))
            }) {
                return Some(win.id.clone());
            }
        }
        None
    }

    pub(super) fn expire_notifications(&mut self, now: Instant) -> Vec<u32> {
        let hovered = self.hovered_toast_id;
        let replying = self.toast_reply_state.as_ref().map(|(id, _, _)| *id);
        let dragging = self.toast_drag.as_ref().map(|d| d.notif_id);
        let mut expired = Vec::new();
        self.notifications.items.retain(|item| {
            if self.managed_notifications.contains(&item.id)
                || Some(item.id) == hovered
                || Some(item.id) == replying
                || Some(item.id) == dragging
                || self.toast_paused_remaining.contains_key(&item.id)
            {
                return true;
            }
            let keep = item.expiry_time.is_none_or(|deadline| deadline > now);
            if !keep {
                expired.push(item.id);
            }
            keep
        });
        let active_ids: HashSet<u32> = self.notifications.items.iter().map(|i| i.id).collect();
        let active_apps: HashSet<String> = self
            .notifications
            .items
            .iter()
            .map(|i| i.data.app_name.trim().to_ascii_lowercase())
            .filter(|a| !a.is_empty())
            .collect();
        self.toast_paused_remaining
            .retain(|id, _| active_ids.contains(id));
        self.toast_expanded_ids.retain(|id| active_ids.contains(id));
        self.toast_scroll_accum
            .retain(|id, _| active_ids.contains(id));
        self.toast_expanded_groups
            .retain(|app| active_apps.contains(app));
        let mut state_cleared = false;
        if self
            .hovered_toast_id
            .is_some_and(|id| !active_ids.contains(&id))
        {
            self.hovered_toast_id = None;
            state_cleared = true;
        }
        if self
            .toast_hover_hit
            .as_ref()
            .is_some_and(|(id, _)| !active_ids.contains(id))
        {
            self.toast_hover_hit = None;
            state_cleared = true;
        }
        if self
            .toast_drag
            .as_ref()
            .is_some_and(|d| !active_ids.contains(&d.notif_id))
        {
            self.toast_drag = None;
            state_cleared = true;
        }
        if self
            .toast_reply_state
            .as_ref()
            .is_some_and(|(id, _, _)| !active_ids.contains(id))
        {
            self.toast_reply_state = None;
            state_cleared = true;
        }
        if !expired.is_empty() || state_cleared {
            self.mark_toast_dirty();
        }
        expired
    }

    pub(super) fn sync_timer_island_activity(&mut self, now: Instant) {
        match &self.focus_timer {
            FocusTimerState::Idle => {
                self.island_activities.remove("timer");
            }
            FocusTimerState::Running {
                deadline,
                total_secs,
                label,
                ..
            } => {
                let rem = duration_ceil_secs(deadline.saturating_duration_since(now));
                let payload = serde_json::json!({
                    "state": "running",
                    "remaining": rem,
                    "total": total_secs,
                    "label": label,
                });
                self.island_activities
                    .insert("timer".to_owned(), payload.to_string());
            }
            FocusTimerState::Paused {
                remaining,
                total_secs,
                label,
                ..
            } => {
                let rem = duration_ceil_secs(*remaining);
                let payload = serde_json::json!({
                    "state": "paused",
                    "remaining": rem,
                    "total": total_secs,
                    "label": label,
                });
                self.island_activities
                    .insert("timer".to_owned(), payload.to_string());
            }
        }
    }

    pub(super) fn timer_status_snapshot(
        &self,
        now: Instant,
    ) -> crate::application_ui::TimerStatusSnapshot {
        match &self.focus_timer {
            FocusTimerState::Idle => crate::application_ui::TimerStatusSnapshot {
                state: "idle".to_owned(),
                remaining_secs: 0,
                total_secs: 0,
                label: String::new(),
                dnd_managed: false,
            },
            FocusTimerState::Running {
                deadline,
                total_secs,
                label,
                dnd_restore_off,
                ..
            } => crate::application_ui::TimerStatusSnapshot {
                state: "running".to_owned(),
                remaining_secs: duration_ceil_secs(deadline.saturating_duration_since(now)),
                total_secs: *total_secs,
                label: label.clone(),
                dnd_managed: *dnd_restore_off,
            },
            FocusTimerState::Paused {
                remaining,
                total_secs,
                label,
                dnd_restore_off,
            } => crate::application_ui::TimerStatusSnapshot {
                state: "paused".to_owned(),
                remaining_secs: duration_ceil_secs(*remaining),
                total_secs: *total_secs,
                label: label.clone(),
                dnd_managed: *dnd_restore_off,
            },
        }
    }

    pub(super) fn focus_timer_next_tick_ms(&self, now: Instant) -> Option<i32> {
        let FocusTimerState::Running { deadline, .. } = &self.focus_timer else {
            return None;
        };
        if now >= *deadline {
            return Some(0);
        }
        let rem_ms = u64::try_from(
            deadline
                .saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000),
        )
        .unwrap_or(u64::MAX);
        let next_boundary_ms = ((rem_ms - 1) % 1000) + 1;
        Some(next_boundary_ms.min(i32::MAX as u64) as i32)
    }

    pub(super) fn recording_next_tick_ms(&self, now: Instant) -> Option<i32> {
        let started = self.recording_started_at?;
        let elapsed_ms = now.saturating_duration_since(started).as_millis() as u64;
        let next_ms = 1000 - (elapsed_ms % 1000);
        Some(next_ms.clamp(1, 1000) as i32)
    }

    pub(super) fn tick_recording_activity(&mut self, now: Instant) {
        if let Some(started) = self.recording_started_at {
            let secs = now.saturating_duration_since(started).as_secs();
            if self.recording_last_secs != Some(secs) {
                self.recording_last_secs = Some(secs);
                self.mark_bar_dirty();
            }
        }
    }

    pub(super) fn mark_timer_surfaces_dirty(&mut self) {
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn start_focus_timer(&mut self, secs: u64, dnd: bool, label: String) {
        let secs = secs.clamp(1, 86_400);
        let clean_label: String = label.chars().filter(|c| !c.is_control()).take(32).collect();
        let prev_restore = match &self.focus_timer {
            FocusTimerState::Running {
                dnd_restore_off, ..
            }
            | FocusTimerState::Paused {
                dnd_restore_off, ..
            } => *dnd_restore_off,
            FocusTimerState::Idle => false,
        };
        let dnd_restore_off = if dnd {
            if !self.notifications.dnd {
                self.set_dnd_state(true, true);
                true
            } else {
                prev_restore
            }
        } else {
            if prev_restore {
                self.set_dnd_state(false, true);
            }
            false
        };
        let now = Instant::now();
        self.focus_timer = FocusTimerState::Running {
            deadline: now + Duration::from_secs(secs),
            total_secs: secs,
            label: clean_label,
            dnd_restore_off,
            last_displayed_secs: secs,
        };
        self.sync_timer_island_activity(now);
        self.mark_timer_surfaces_dirty();
    }

    pub(super) fn pause_focus_timer(&mut self) {
        let now = Instant::now();
        if let FocusTimerState::Running {
            deadline,
            total_secs,
            label,
            dnd_restore_off,
            ..
        } = &self.focus_timer
        {
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                let restore = *dnd_restore_off;
                self.focus_timer = FocusTimerState::Idle;
                if restore {
                    self.set_dnd_state(false, true);
                }
            } else {
                self.focus_timer = FocusTimerState::Paused {
                    remaining,
                    total_secs: *total_secs,
                    label: label.clone(),
                    dnd_restore_off: *dnd_restore_off,
                };
            }
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    pub(super) fn resume_focus_timer(&mut self) {
        let now = Instant::now();
        if let FocusTimerState::Paused {
            remaining,
            total_secs,
            label,
            dnd_restore_off,
        } = &self.focus_timer
        {
            let rem_secs = duration_ceil_secs(*remaining);
            self.focus_timer = FocusTimerState::Running {
                deadline: now + *remaining,
                total_secs: *total_secs,
                label: label.clone(),
                dnd_restore_off: *dnd_restore_off,
                last_displayed_secs: rem_secs,
            };
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    pub(super) fn toggle_focus_timer(&mut self) {
        match self.focus_timer {
            FocusTimerState::Running { .. } => self.pause_focus_timer(),
            FocusTimerState::Paused { .. } => self.resume_focus_timer(),
            FocusTimerState::Idle => {}
        }
    }

    pub(super) fn stop_focus_timer(&mut self) {
        let prev = std::mem::replace(&mut self.focus_timer, FocusTimerState::Idle);
        if let FocusTimerState::Running {
            dnd_restore_off: true,
            ..
        }
        | FocusTimerState::Paused {
            dnd_restore_off: true,
            ..
        } = prev
        {
            self.set_dnd_state(false, true);
        }
        self.island_activities.remove("timer");
        self.mark_timer_surfaces_dirty();
    }

    pub(super) fn extend_focus_timer(&mut self, add_secs: u64) {
        let now = Instant::now();
        let max_dur = Duration::from_secs(86_400);
        let changed = match &mut self.focus_timer {
            FocusTimerState::Running {
                deadline,
                total_secs,
                last_displayed_secs,
                ..
            } => {
                let current_rem = deadline.saturating_duration_since(now);
                let next_rem = current_rem
                    .saturating_add(Duration::from_secs(add_secs))
                    .min(max_dur);
                *deadline = now + next_rem;
                *total_secs = total_secs.saturating_add(add_secs).min(86_400);
                *last_displayed_secs = duration_ceil_secs(next_rem);
                true
            }
            FocusTimerState::Paused {
                remaining,
                total_secs,
                ..
            } => {
                *remaining = remaining
                    .saturating_add(Duration::from_secs(add_secs))
                    .min(max_dur);
                *total_secs = total_secs.saturating_add(add_secs).min(86_400);
                true
            }
            FocusTimerState::Idle => false,
        };
        if changed {
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    pub(super) fn tick_focus_timer(&mut self, now: Instant) -> Option<(String, bool)> {
        let finished = match &mut self.focus_timer {
            FocusTimerState::Running {
                deadline,
                last_displayed_secs,
                ..
            } => {
                if now >= *deadline {
                    true
                } else {
                    let rem = duration_ceil_secs(deadline.saturating_duration_since(now));
                    if rem != *last_displayed_secs {
                        *last_displayed_secs = rem;
                        self.sync_timer_island_activity(now);
                        self.mark_timer_surfaces_dirty();
                    }
                    false
                }
            }
            _ => false,
        };
        if !finished {
            return None;
        }
        let prev = std::mem::replace(&mut self.focus_timer, FocusTimerState::Idle);
        self.island_activities.remove("timer");
        self.mark_timer_surfaces_dirty();
        match prev {
            FocusTimerState::Running {
                label,
                dnd_restore_off,
                ..
            } => Some((label, dnd_restore_off)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;

    #[test]
    fn lock_dnd_only_restores_its_own_change() -> Result<(), String> {
        let mut state = ShellGuiState::default();
        let mut manager = kaze_notification::NotificationManager::default();
        state.settings.config.lockscreen.auto_dnd = true;
        state.sync_lock_dnd(true, &mut manager);
        assert!(manager.dnd() && state.notifications.dnd && state.lock_owns_dnd);
        state.settings.config.lockscreen.auto_dnd = false;
        state.sync_lock_dnd(true, &mut manager);
        assert!(!manager.dnd() && !state.lock_owns_dnd);
        state.settings.config.lockscreen.dnd = true;
        state.sync_lock_dnd(true, &mut manager);
        assert!(manager.dnd() && state.lock_owns_dnd);
        state.sync_lock_dnd(false, &mut manager);
        assert!(!manager.dnd() && !state.notifications.dnd);
        manager.set_dnd(true);
        state.sync_lock_dnd(true, &mut manager);
        state.sync_lock_dnd(false, &mut manager);
        assert!(manager.dnd());
        manager.set_dnd(false);
        state.sync_lock_dnd(true, &mut manager);
        state.locked = true;
        for enabled in [false, true] {
            manager.set_dnd(enabled);
            state.handle_action(&format!("dnd {enabled}"))?;
        }
        state.sync_lock_dnd(false, &mut manager);
        assert!(manager.dnd() && !state.lock_owns_dnd);
        Ok(())
    }

    #[test]
    fn focus_timer_submillisecond_avoids_busy_spin_and_premature_zero() {
        let mut state = ShellGuiState::new();
        let base = Instant::now();

        state.focus_timer = FocusTimerState::Running {
            deadline: base + Duration::from_micros(400),
            total_secs: 60,
            label: "Focus".to_owned(),
            dnd_restore_off: false,
            last_displayed_secs: 1,
        };
        assert_eq!(state.focus_timer_next_tick_ms(base), Some(1));
        assert_eq!(state.timer_status_snapshot(base).remaining_secs, 1);
        assert!(state.tick_focus_timer(base).is_none());

        state.focus_timer = FocusTimerState::Running {
            deadline: base + Duration::from_micros(1_000_400),
            total_secs: 60,
            label: "Focus".to_owned(),
            dnd_restore_off: false,
            last_displayed_secs: 2,
        };
        assert_eq!(state.focus_timer_next_tick_ms(base), Some(1));
        assert_eq!(state.timer_status_snapshot(base).remaining_secs, 2);

        state.focus_timer = FocusTimerState::Running {
            deadline: base,
            total_secs: 60,
            label: "Focus".to_owned(),
            dnd_restore_off: true,
            last_displayed_secs: 1,
        };
        assert_eq!(state.focus_timer_next_tick_ms(base), Some(0));
        let done = state.tick_focus_timer(base);
        assert_eq!(done, Some(("Focus".to_owned(), true)));
    }

    #[test]
    fn push_notifications_set_wall_time_dirty_surfaces_and_handle_max_ttl() {
        let mut state = ShellGuiState::new();
        state
            .toast_paused_remaining
            .insert(55, Duration::from_secs(2));
        state.dirty_surfaces.clear();
        state.dirty_all = false;

        state.push_notification(
            55,
            "App".to_owned(),
            "Summary".to_owned(),
            "Body".to_owned(),
        );
        assert!(!state.toast_paused_remaining.contains_key(&55));
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.notifications.items[0].received_wall_ms > 0);
        assert!(state.notification_history[0].received_wall_ms > 0);

        state.dirty_surfaces.clear();
        state
            .toast_paused_remaining
            .insert(56, Duration::from_secs(2));
        state.push_transient_notification(
            56,
            "App".to_owned(),
            "Transient".to_owned(),
            "Body".to_owned(),
            Duration::MAX,
        );
        assert!(!state.toast_paused_remaining.contains_key(&56));
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        let pushed = state
            .notifications
            .items
            .iter()
            .find(|n| n.id == 56)
            .expect("pushed transient");
        assert!(pushed.received_wall_ms > 0);
        assert!(pushed.expiry_time.is_none());
    }

    #[test]
    fn expire_and_sync_retain_active_reply_and_prune_stale_toast_state() {
        let mut state = ShellGuiState::new();
        let now = Instant::now();
        state.notifications.push(Notification {
            id: 10,
            data: NotificationRequest {
                app_name: "Chat".to_owned(),
                summary: "Msg".to_owned(),
                ..NotificationRequest::default()
            },
            expiry_time: Some(now),
            ..Notification::default()
        });
        state.notifications.push(Notification {
            id: 11,
            data: NotificationRequest {
                app_name: "Mail".to_owned(),
                summary: "Old".to_owned(),
                ..NotificationRequest::default()
            },
            expiry_time: Some(now),
            ..Notification::default()
        });
        state.toast_reply_state = Some((10, TextInput::new("hi"), "inline-reply".to_owned()));
        state.hovered_toast_id = Some(999);
        state
            .toast_paused_remaining
            .insert(999, Duration::from_secs(3));

        let expired = state.expire_notifications(now + Duration::from_secs(1));
        assert_eq!(expired, vec![11]);
        assert!(state.notifications.items.iter().any(|n| n.id == 10));
        assert!(state.toast_reply_state.is_some());
        assert!(state.hovered_toast_id.is_none());
        assert!(!state.toast_paused_remaining.contains_key(&999));

        let tmp_cfg = tempfile::tempdir().expect("tempdir");
        let mut services =
            BackendServices::new_headless(tmp_cfg.path()).expect("headless services");
        let past = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let reply_id = services.notifications.add_or_replace(
            NotificationRequest {
                app_name: "Chat".to_owned(),
                summary: "Replying".to_owned(),
                timeout: 1,
                ..NotificationRequest::default()
            },
            past,
            1_700_000_000_000,
        );
        let expired_id = services.notifications.add_or_replace(
            NotificationRequest {
                app_name: "Mail".to_owned(),
                summary: "Expired".to_owned(),
                timeout: 1,
                ..NotificationRequest::default()
            },
            past,
            1_700_000_000_000,
        );
        std::thread::sleep(Duration::from_millis(5));
        state.toast_reply_state = Some((reply_id, TextInput::new("draft"), "inline".to_owned()));
        state.sync_notifications_from_backend(&services);
        assert!(state.notifications.items.iter().any(|n| n.id == reply_id));
        assert!(!state.notifications.items.iter().any(|n| n.id == expired_id));
        assert!(state.toast_reply_state.is_some());

        services
            .notifications
            .close(reply_id, kaze_notification::CloseReason::Dismissed);
        state.sync_notifications_from_backend(&services);
        assert!(state.notifications.items.is_empty());
        assert!(state.toast_reply_state.is_none());
        assert!(state.hovered_toast_id.is_none());
        assert!(state.toast_paused_remaining.is_empty());

        state.dirty_surfaces.clear();
        state.toast_reply_state = Some((888, TextInput::new("stale"), "inline".to_owned()));
        assert!(state.expire_notifications(Instant::now()).is_empty());
        assert!(state.toast_reply_state.is_none());
        assert!(state.dirty_surfaces.contains("kaze-toast"));

        state.notification_history.clear();
        for id in 1..=105 {
            state.notification_history.push(Notification {
                id,
                ..Notification::default()
            });
        }
        state.cc_reply_state = Some((1, TextInput::new("old"), "inline".to_owned()));
        state.prune_notification_history();
        assert_eq!(state.notification_history.len(), 100);
        assert!(state.cc_reply_state.is_none());
    }

    #[test]
    fn manager_filters_history_and_toasts_independently_and_bypasses_dnd() {
        let root = tempfile::tempdir().expect("temp");
        let mut services = BackendServices::new_headless(root.path()).expect("services");
        let mut state = ShellGuiState::new();
        state.settings.config = Default::default();
        services.notifications.set_filters(vec![
            kaze_notification::notification_filter::FilterRule {
                enabled: true,
                match_token: "chat".into(),
                match_content: "silent".into(),
                show_toast: false,
                save_history: true,
                ..Default::default()
            },
        ]);
        services.notifications.set_dnd(true);
        for (summary, transient) in [("silent", false), ("urgent", true)] {
            services.notifications.add_or_replace(
                NotificationRequest {
                    app_name: "chat".into(),
                    summary: summary.into(),
                    transient,
                    dnd_policy: kaze_notification::DndPolicy::Bypass,
                    timeout: 300_000,
                    ..Default::default()
                },
                Instant::now(),
                1,
            );
        }
        state.sync_notifications_from_backend(&services);
        assert_eq!(state.notifications.items.len(), 1);
        assert_eq!(state.notifications.items[0].data.summary, "urgent");
        assert_eq!(state.notification_history.len(), 1);
        assert_eq!(state.notification_history[0].data.summary, "silent");
        state.render_surface_specs(1280, 720);
        assert!(!state.toast_hits.is_empty());
    }

    #[test]
    fn toggle_mute_notification_app_clears_removed_toast_state() {
        let mut state = ShellGuiState::new();
        state.push_notification(
            77,
            "Slack".to_owned(),
            "Ping".to_owned(),
            "Hello".to_owned(),
        );
        state.hovered_toast_id = Some(77);
        state
            .toast_paused_remaining
            .insert(77, Duration::from_secs(4));
        state.toast_reply_state = Some((77, TextInput::new("draft"), "reply".to_owned()));

        assert!(state.toggle_mute_notification_app("Slack"));
        assert!(state.notifications.items.is_empty());
        assert!(state.hovered_toast_id.is_none());
        assert!(!state.toast_paused_remaining.contains_key(&77));
        assert!(state.toast_reply_state.is_none());
    }

    #[test]
    fn external_notification_mutations_schedule_persistence_and_overflow_toasts_stay_paused(
    ) -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("active.key"), "cd".repeat(32))?;
        std::fs::write(
            root.path().join("config.toml"),
            format!(
                "[storage]\nkey_source = 'file'\nkey_file = '{}'\n[notification]\nmax_visible = 1\n",
                root.path().join("active.key").display()
            ),
        )?;
        let mut services =
            BackendServices::new_headless(root.path()).map_err(std::io::Error::other)?;
        services.ensure_storage_key_provider();
        let mut state = ShellGuiState::new();
        state.settings.config = Default::default();
        state.settings.config.notification.max_visible = 1;
        let mut dbus_to_mgr = HashMap::new();

        state.apply_live_events(
            vec![crate::live_backends::LiveBackendEvent::NotificationAdded {
                id: 10,
                reply: None,
                app_name: "Mail".into(),
                summary: "First".into(),
                body: "One".into(),
                icon: String::new(),
                icon_is_app_icon: false,
                image: None,
                image_bytes: None,
                actions: vec![("default".into(), "Open".into())],
                urgency: 1,
                transient: false,
                resident: false,
                category: String::new(),
                desktop_entry: String::new(),
                sender: ":1.10".into(),
                timeout_ms: 60_000,
            }],
            Some(&mut services),
            &mut dbus_to_mgr,
        );
        assert!(services.notification_history_changed());
        assert!(services.sync_encrypted_notification_history()?);
        assert!(!services.notification_history_changed());

        services.notifications.mark_seen();
        assert!(services.notification_history_changed());
        assert!(services.sync_encrypted_notification_history()?);

        let now = Instant::now();
        let first_id = dbus_to_mgr[&10];
        let second_id = services.notifications.add_or_replace(
            NotificationRequest {
                app_name: "Mail".into(),
                summary: "Second".into(),
                body: "Queued".into(),
                timeout: 60_000,
                ..Default::default()
            },
            now,
            2,
        );
        state.sync_notifications_from_backend(&services);
        state.render_surface_specs(1280, 720);
        assert_eq!(state.toast_hits.len(), 1);
        let visible_id = state.toast_hits.values().next().expect("visible").0;
        let queued_id = if visible_id == first_id {
            second_id
        } else {
            first_id
        };

        state.sync_toast_deadlines(&mut services, now + Duration::from_secs(1));
        assert!(services
            .notifications
            .all()
            .iter()
            .find(|n| n.id == queued_id)
            .and_then(|n| n.expiry_time)
            .is_none());

        services.notifications.expire(now + Duration::from_secs(70));
        assert!(services
            .notifications
            .all()
            .iter()
            .any(|n| n.id == queued_id));

        state.sync_notifications_from_backend(&services);
        state.render_surface_specs(1280, 720);
        state.sync_toast_deadlines(&mut services, now + Duration::from_secs(70));
        assert!(services
            .notifications
            .all()
            .iter()
            .find(|n| n.id == queued_id)
            .and_then(|n| n.expiry_time)
            .is_some());

        if visible_id == first_id {
            let expired_events = services.notifications.take_events();
            assert!(!expired_events.iter().any(|ev| matches!(
                ev,
                kaze_notification::notifications::NotificationEvent::ExternalClose { id, .. }
                    if *id == first_id
            )));
            assert!(services
                .notifications
                .invoke_action(first_id, "default", "", true));
            let invoked_events = services.notifications.take_events();
            assert!(invoked_events.iter().any(|ev| matches!(
                ev,
                kaze_notification::notifications::NotificationEvent::ExternalClose {
                    id,
                    reason: CloseReason::Expired,
                    ..
                } if *id == first_id
            )));
        }
        Ok(())
    }
}
