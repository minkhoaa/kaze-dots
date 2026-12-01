#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ComponentId, ControlState, ElevationLevel,
    ForegroundRole, IconSize, TypeRole, MARK_CONTRAST, MIN_TARGET, TEXT_CONTRAST, TRACK,
};
use kaze_core::{
    Anchor, AppState, Color, DirtyFlags, EdgeInsets, HitTarget, IconKind, IpcResult, KazeExtension,
    KeyboardMode, Layer, NotificationItem, NotificationUrgency, PaintCmd, PointerButton, Rect,
    ShellAction, ShellContext, Spring, SurfaceSpec, SystemEvent, TextAlign,
};
use kaze_ui::primitives::{
    draw_badge, draw_button, draw_hairline, draw_icon, draw_panel, draw_progress, draw_text,
    Button, Content, Control,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

const SURFACE_ID: &str = "notify:stack";
const NAMESPACE: &str = "kaze-notify";
const EXPIRE_TIMER_PREFIX: &str = "notify:expire:";

// Freedesktop Desktop Notifications Specification v1.2 close reasons
const REASON_EXPIRED: u32 = 1;
const REASON_DISMISSED: u32 = 2;
const REASON_CLOSED_BY_CALL: u32 = 3;
const REASON_UNDEFINED: u32 = 4;

/// Notification daemon extension (`org.freedesktop.Notifications` consumer):
/// manages stacked `kaze-notify` popups, `replaces_id` / synchronous tag updates,
/// urgency styling, DND filtering, one-shot expiry timers, and an in-memory ring-buffer history.
///
/// When no popup is visible, `surfaces()` returns `Vec::new()` so `kaze-ui` immediately
/// drops the Wayland layer surface and frees its SHM `SlotPool` down to 0 KiB.
#[derive(Debug, Clone)]
struct TimerBookkeeping {
    started_at: Instant,
    total_ms: u64,
    remaining_ms: u64,
}

struct ToastMotion {
    y: Spring,
    opacity: Spring,
    paint: Option<PaintCmd>, // Local card geometry, no live input or notification actions.
}

#[derive(Default)]
struct ToastStack {
    cards: HashMap<u32, ToastMotion>,
    previous_height: u32,
}

impl ToastStack {
    fn step(&mut self, dt: f32) {
        self.cards.retain(|_, card| {
            card.y.step(dt);
            card.opacity.step(dt);
            card.opacity.target != 0.0 || !card.opacity.is_settled()
        });
    }

    fn animating(&self) -> bool {
        self.cards
            .values()
            .any(|card| !card.y.is_settled() || !card.opacity.is_settled())
    }
}

pub struct NotifyExtension {
    visible: Vec<NotificationItem>,
    history: VecDeque<NotificationItem>,
    cached_spec: Option<SurfaceSpec>,
    timers: HashMap<u32, TimerBookkeeping>,
    hovered_card_id: Option<u32>,
    hovered_target: Option<String>,
    expanded_groups: HashSet<String>,
    now_override: Option<Instant>,
    stack: ToastStack,
}

impl Default for NotifyExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl NotifyExtension {
    pub fn new() -> Self {
        Self {
            visible: Vec::new(),
            history: VecDeque::new(),
            cached_spec: None,
            timers: HashMap::new(),
            hovered_card_id: None,
            hovered_target: None,
            expanded_groups: HashSet::new(),
            now_override: None,
            stack: ToastStack::default(),
        }
    }

    fn current_time(&self) -> Instant {
        self.now_override.unwrap_or_else(Instant::now)
    }

    pub fn visible_items(&self) -> &[NotificationItem] {
        &self.visible
    }

    pub fn history_items(&self) -> &VecDeque<NotificationItem> {
        &self.history
    }

    fn timer_id(id: u32) -> String {
        format!("{EXPIRE_TIMER_PREFIX}{id}")
    }

    fn sync_counts(&self, state: &mut AppState) {
        state.active_notifications = self.visible.len();
        state.history_notifications = self.history.len();
        state.notification_history = self.history.iter().cloned().collect();
    }

    fn rebuild(&mut self, state: &mut AppState) {
        self.sync_counts(state);
        self.expanded_groups
            .retain(|app| self.visible.iter().any(|item| item.app_name == *app));
        let now = self.current_time();
        self.cached_spec = build_notify_surface(
            state,
            &self.visible,
            &self.timers,
            (self.hovered_card_id, self.hovered_target.as_deref()),
            &self.expanded_groups,
            now,
            &mut self.stack,
        );
    }

    fn record_history(&mut self, item: &NotificationItem, limit: usize) {
        if item.transient || limit == 0 {
            return;
        }
        if let Some(pos) = self.history.iter().position(|h| {
            h.id == item.id || (item.sync_tag.is_some() && h.sync_tag == item.sync_tag)
        }) {
            self.history.remove(pos);
        }
        self.history.push_front(item.clone());
        while self.history.len() > limit {
            self.history.pop_back();
        }
    }

    fn schedule_expiry(&mut self, item: &NotificationItem, ctx: &mut ShellContext) {
        let timer_id = Self::timer_id(item.id);
        let timeout_ms: Option<u64> =
            if item.urgency == NotificationUrgency::Critical || item.expire_timeout_ms == 0 {
                None
            } else if item.expire_timeout_ms > 0 {
                Some((item.expire_timeout_ms as u64).max(250))
            } else {
                // expire_timeout_ms < 0: server default.
                match item.urgency {
                    NotificationUrgency::Critical => None,
                    NotificationUrgency::Low => {
                        Some(ctx.state.config.notifications.low_timeout_ms.max(500))
                    }
                    NotificationUrgency::Normal => {
                        Some(ctx.state.config.notifications.default_timeout_ms.max(500))
                    }
                }
            };

        let now = self.current_time();
        match timeout_ms {
            Some(after_ms) => {
                self.timers.insert(
                    item.id,
                    TimerBookkeeping {
                        started_at: now,
                        total_ms: after_ms,
                        remaining_ms: after_ms,
                    },
                );
                if self.hovered_card_id != Some(item.id) {
                    ctx.push_action(ShellAction::ScheduleTimer {
                        id: timer_id,
                        after_ms,
                    });
                }
            }
            None => {
                self.timers.remove(&item.id);
                ctx.push_action(ShellAction::CancelTimer { id: timer_id });
            }
        }
    }

    fn pause_hover(
        &mut self,
        next_id: Option<u32>,
        target: Option<String>,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        let target_changed = self.hovered_target != target;
        self.hovered_target = target;
        if self.hovered_card_id == next_id {
            if target_changed {
                self.rebuild(ctx.state);
                return DirtyFlags::NOTIFY;
            }
            return DirtyFlags::NONE;
        }
        let now = self.current_time();
        if let Some(prev_id) = self.hovered_card_id.take() {
            if let Some(tb) = self.timers.get_mut(&prev_id) {
                if tb.remaining_ms > 0 {
                    tb.started_at = now;
                    ctx.push_action(ShellAction::ScheduleTimer {
                        id: Self::timer_id(prev_id),
                        after_ms: tb.remaining_ms.max(250),
                    });
                }
            }
        }
        if let Some(id) = next_id {
            if let Some(tb) = self.timers.get_mut(&id) {
                let elapsed = now.saturating_duration_since(tb.started_at).as_millis() as u64;
                tb.remaining_ms = tb.remaining_ms.saturating_sub(elapsed).max(250);
                ctx.push_action(ShellAction::CancelTimer {
                    id: Self::timer_id(id),
                });
            }
            self.hovered_card_id = Some(id);
        }
        self.rebuild(ctx.state);
        DirtyFlags::NOTIFY
    }

    fn handle_received(&mut self, item: &NotificationItem, ctx: &mut ShellContext) -> DirtyFlags {
        let cfg = ctx.state.config.notifications.clone();
        self.record_history(item, cfg.history_limit);

        if !cfg.enabled || ctx.state.session_locked || ctx.state.preparing_for_sleep {
            self.sync_counts(ctx.state);
            return DirtyFlags::NONE;
        }

        // DND suppresses low/normal popups; critical notifications always bypass DND.
        if ctx.state.dnd && item.urgency != NotificationUrgency::Critical {
            if !item.transient {
                ctx.state.unread_notifications = ctx.state.unread_notifications.saturating_add(1);
            }
            self.sync_counts(ctx.state);
            return DirtyFlags::NONE;
        }

        // When Dynamic Island absorbs notifications, low/normal toasts render inside the Island
        // instead of opening a separate top-right stack; critical alerts remain standalone & prominent.
        if ctx.state.island_absorbs_notify() && item.urgency != NotificationUrgency::Critical {
            if !item.transient {
                ctx.state.unread_notifications = ctx.state.unread_notifications.saturating_add(1);
            }
            self.sync_counts(ctx.state);
            return DirtyFlags::NONE;
        }

        let existing_idx = self.visible.iter().position(|n| {
            n.id == item.id || (item.sync_tag.is_some() && n.sync_tag == item.sync_tag)
        });

        if let Some(idx) = existing_idx {
            let old_id = self.visible[idx].id;
            if old_id != item.id {
                ctx.push_action(ShellAction::CancelTimer {
                    id: Self::timer_id(old_id),
                });
                ctx.push_action(ShellAction::NotifyClosed {
                    id: old_id,
                    reason: REASON_UNDEFINED,
                });
            }
            self.timers.remove(&old_id);
            self.visible[idx] = item.clone();
        } else {
            self.visible.insert(0, item.clone());
            if !item.transient {
                ctx.state.unread_notifications = ctx.state.unread_notifications.saturating_add(1);
            }
            // Enforce max_visible stack size, preferring to evict oldest non-critical first.
            while self.visible.len() > cfg.max_visible {
                let evict_idx = self
                    .visible
                    .iter()
                    .rposition(|n| n.urgency != NotificationUrgency::Critical)
                    .unwrap_or(self.visible.len() - 1);
                let evicted = self.visible.remove(evict_idx);
                self.timers.remove(&evicted.id);
                ctx.push_action(ShellAction::CancelTimer {
                    id: Self::timer_id(evicted.id),
                });
                ctx.push_action(ShellAction::NotifyClosed {
                    id: evicted.id,
                    reason: REASON_EXPIRED,
                });
            }
        }

        if self.visible.iter().any(|visible| visible.id == item.id) {
            self.schedule_expiry(item, ctx);
        }
        self.rebuild(ctx.state);
        DirtyFlags::NOTIFY
    }

    fn dismiss_by_id(
        &mut self,
        id: u32,
        reason: u32,
        decrement_unread: bool,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        let Some(pos) = self.visible.iter().position(|n| n.id == id) else {
            return DirtyFlags::NONE;
        };
        let removed = self.visible.remove(pos);
        self.timers.remove(&removed.id);
        if self.hovered_card_id == Some(removed.id) {
            self.hovered_card_id = None;
            self.hovered_target = None;
        }
        ctx.push_action(ShellAction::CancelTimer {
            id: Self::timer_id(removed.id),
        });
        ctx.push_action(ShellAction::NotifyClosed {
            id: removed.id,
            reason,
        });
        if decrement_unread && !removed.transient {
            ctx.state.unread_notifications = ctx.state.unread_notifications.saturating_sub(1);
        }
        self.rebuild(ctx.state);
        DirtyFlags::NOTIFY | DirtyFlags::LAYOUT
    }

    fn clear_popups(&mut self, reason: u32, ctx: &mut ShellContext) {
        for item in self.visible.drain(..) {
            ctx.push_action(ShellAction::CancelTimer {
                id: Self::timer_id(item.id),
            });
            ctx.push_action(ShellAction::NotifyClosed {
                id: item.id,
                reason,
            });
        }
        self.visible.shrink_to_fit();
        self.timers = HashMap::new();
        self.hovered_card_id = None;
        self.hovered_target = None;
        self.expanded_groups.clear();
    }

    fn clear_all(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        let had_any = !self.visible.is_empty() || !self.history.is_empty();
        self.clear_popups(REASON_DISMISSED, ctx);
        self.history = VecDeque::new();
        ctx.state.unread_notifications = 0;
        self.rebuild(ctx.state);
        if had_any {
            DirtyFlags::NOTIFY | DirtyFlags::LAYOUT
        } else {
            DirtyFlags::NONE
        }
    }

    fn dismiss_history_by_id(&mut self, id: u32, ctx: &mut ShellContext) -> DirtyFlags {
        let before = self.history.len();
        self.history.retain(|n| n.id != id);
        let removed_history = self.history.len() != before;
        let vis_dirty = self.dismiss_by_id(id, REASON_DISMISSED, true, ctx);
        self.sync_counts(ctx.state);
        if removed_history {
            vis_dirty | DirtyFlags::NOTIFY
        } else {
            vis_dirty
        }
    }

    fn invoke_action(&mut self, id: u32, key: Option<&str>, ctx: &mut ShellContext) -> DirtyFlags {
        let Some(item) = self.visible.iter().find(|item| item.id == id) else {
            return DirtyFlags::NONE;
        };
        let action = match key {
            Some(key) => item.actions.iter().find(|action| action.key == key),
            None => item
                .actions
                .iter()
                .find(|action| action.key == "default")
                .or_else(|| item.actions.first()),
        };
        let Some(action) = action else {
            return DirtyFlags::NONE;
        };
        ctx.push_action(ShellAction::NotifyActionInvoked {
            id,
            action_key: action.key.clone(),
        });
        if item.resident {
            DirtyFlags::NONE
        } else {
            self.dismiss_by_id(id, REASON_DISMISSED, true, ctx)
        }
    }

    fn handle_click(
        &mut self,
        target_id: &str,
        button: PointerButton,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        if let Some(app_key) = target_id.strip_prefix("notify:group:") {
            match button {
                PointerButton::Left => {
                    if !self.expanded_groups.insert(app_key.to_string()) {
                        self.expanded_groups.remove(app_key);
                    }
                    self.rebuild(ctx.state);
                    return DirtyFlags::NOTIFY | DirtyFlags::LAYOUT;
                }
                PointerButton::Right => {
                    let ids: Vec<u32> = self
                        .visible
                        .iter()
                        .filter(|n| {
                            n.app_name == app_key && n.urgency != NotificationUrgency::Critical
                        })
                        .map(|n| n.id)
                        .collect();
                    let mut dirty = DirtyFlags::NONE;
                    for id in ids {
                        dirty |= self.dismiss_by_id(id, REASON_DISMISSED, true, ctx);
                    }
                    return dirty;
                }
                PointerButton::Middle => return DirtyFlags::NONE,
            }
        }
        if let Some(rest) = target_id.strip_prefix("notify:action:") {
            let Some((id_str, action_key)) = rest.split_once(':') else {
                return DirtyFlags::NONE;
            };
            let Ok(id) = id_str.parse::<u32>() else {
                return DirtyFlags::NONE;
            };
            match button {
                PointerButton::Left => return self.invoke_action(id, Some(action_key), ctx),
                PointerButton::Right => {
                    return self.dismiss_by_id(id, REASON_DISMISSED, true, ctx);
                }
                PointerButton::Middle => return DirtyFlags::NONE,
            }
        }

        if let Some(id_str) = target_id.strip_prefix("notify:dismiss:") {
            let Ok(id) = id_str.parse::<u32>() else {
                return DirtyFlags::NONE;
            };
            if button == PointerButton::Left {
                return self.dismiss_by_id(id, REASON_DISMISSED, true, ctx);
            }
            return DirtyFlags::NONE;
        }
        if let Some(id_str) = target_id.strip_prefix("notify:card:") {
            let Ok(id) = id_str.parse::<u32>() else {
                return DirtyFlags::NONE;
            };
            match button {
                PointerButton::Left => return self.invoke_action(id, None, ctx),
                PointerButton::Right => {
                    return self.dismiss_by_id(id, REASON_DISMISSED, true, ctx);
                }
                PointerButton::Middle => return DirtyFlags::NONE,
            }
        }

        DirtyFlags::NONE
    }
}

impl KazeExtension for NotifyExtension {
    fn id(&self) -> &'static str {
        "notify"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        self.sync_counts(ctx.state);
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SURFACE_ID && self.cached_spec.is_some() => {
                self.stack.step(*dt_secs);
                self.rebuild(ctx.state);
                DirtyFlags::NOTIFY
            }
            SystemEvent::SessionLockRequested
            | SystemEvent::LockWorkerCommitted
            | SystemEvent::PrepareForSleep(true)
                if self.cached_spec.is_some() =>
            {
                self.clear_popups(REASON_UNDEFINED, ctx);
                self.rebuild(ctx.state);
                DirtyFlags::NOTIFY | DirtyFlags::LAYOUT
            }
            SystemEvent::NotificationReceived(item) => self.handle_received(item, ctx),
            SystemEvent::NotificationCloseRequested { id } => {
                self.dismiss_by_id(*id, REASON_CLOSED_BY_CALL, true, ctx)
            }
            SystemEvent::NotificationDismissHistory { id } => self.dismiss_history_by_id(*id, ctx),
            SystemEvent::NotificationClearAll => self.clear_all(ctx),
            SystemEvent::TimerFired { id } => {
                if let Some(raw_id) = id.strip_prefix(EXPIRE_TIMER_PREFIX) {
                    if let Ok(notif_id) = raw_id.parse::<u32>() {
                        // Expired popups leave unread_notifications intact until dismissed or cleared.
                        if self.timers.contains_key(&notif_id)
                            && self.hovered_card_id != Some(notif_id)
                        {
                            return self.dismiss_by_id(notif_id, REASON_EXPIRED, false, ctx);
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID =>
            {
                let target = self.cached_spec.as_ref().and_then(|spec| {
                    spec.hit_targets
                        .iter()
                        .find(|hit| hit.rect.contains(*x, *y))
                });
                let hovered = target.and_then(|hit| {
                    hit.id
                        .strip_prefix("notify:card:")
                        .or_else(|| hit.id.strip_prefix("notify:dismiss:"))
                        .or_else(|| {
                            hit.id
                                .strip_prefix("notify:action:")
                                .and_then(|r| r.split(':').next())
                        })
                        .and_then(|s| s.parse::<u32>().ok())
                        .or_else(|| {
                            let app = hit.id.strip_prefix("notify:group:")?;
                            self.visible
                                .iter()
                                .find(|item| {
                                    item.app_name == app
                                        && item.urgency != NotificationUrgency::Critical
                                })
                                .map(|item| item.id)
                        })
                });
                if hovered == self.hovered_card_id
                    && target.map(|hit| hit.id.as_str()) == self.hovered_target.as_deref()
                {
                    return DirtyFlags::NONE;
                }
                self.pause_hover(hovered, target.map(|hit| hit.id.clone()), ctx)
            }
            SystemEvent::PointerLeave { surface_id } if surface_id == SURFACE_ID => {
                self.pause_hover(None, None, ctx)
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => self.handle_click(target_id, *button, ctx),
            SystemEvent::SurfaceClosed { surface_id } if surface_id == SURFACE_ID => {
                self.clear_popups(REASON_UNDEFINED, ctx);
                self.rebuild(ctx.state);
                DirtyFlags::NOTIFY
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LayoutPresetChanged(_) => {
                if !ctx.state.config.notifications.enabled {
                    return self.clear_all(ctx);
                }
                while self.visible.len() > ctx.state.config.notifications.max_visible {
                    if let Some(evicted) = self.visible.pop() {
                        self.timers.remove(&evicted.id);
                        ctx.push_action(ShellAction::CancelTimer {
                            id: Self::timer_id(evicted.id),
                        });
                        ctx.push_action(ShellAction::NotifyClosed {
                            id: evicted.id,
                            reason: REASON_EXPIRED,
                        });
                    }
                }
                while self.history.len() > ctx.state.config.notifications.history_limit {
                    self.history.pop_back();
                }
                if self.cached_spec.is_some() || !self.visible.is_empty() {
                    self.rebuild(ctx.state);
                    DirtyFlags::NOTIFY | DirtyFlags::THEME
                } else {
                    self.sync_counts(ctx.state);
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, _args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "notify-count" => IpcResult::Handled {
                ok: true,
                message: format!(
                    "active={} unread={} history={}",
                    self.visible.len(),
                    ctx.state.unread_notifications,
                    self.history.len()
                ),
                dirty: DirtyFlags::NONE,
            },
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn resolve_notify_anchor(position: &str, ox: i32, oy: i32) -> (Anchor, EdgeInsets) {
    match position {
        "top_left" => (
            Anchor::TOP | Anchor::LEFT,
            EdgeInsets {
                top: oy,
                left: ox,
                ..EdgeInsets::default()
            },
        ),
        "top_center" | "top" => (
            Anchor::TOP,
            EdgeInsets {
                top: oy,
                ..EdgeInsets::default()
            },
        ),
        "bottom_left" => (
            Anchor::BOTTOM | Anchor::LEFT,
            EdgeInsets {
                bottom: oy,
                left: ox,
                ..EdgeInsets::default()
            },
        ),
        "bottom_right" => (
            Anchor::BOTTOM | Anchor::RIGHT,
            EdgeInsets {
                bottom: oy,
                right: ox,
                ..EdgeInsets::default()
            },
        ),
        "bottom_center" | "bottom" => (
            Anchor::BOTTOM,
            EdgeInsets {
                bottom: oy,
                ..EdgeInsets::default()
            },
        ),
        _ => (
            Anchor::TOP | Anchor::RIGHT,
            EdgeInsets {
                top: oy,
                right: ox,
                ..EdgeInsets::default()
            },
        ),
    }
}

/// Estimates wrapped line count conservatively (accounting for wide Unicode/Emoji glyphs)
/// so stacked card heights never clip descenders or Vietnamese diacritics.
fn estimate_lines(text: &str, inner_width: f32, font_size: f32, max_lines: u8) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let chars_per_line = (inner_width / (font_size * 0.58)).floor().max(10.0) as usize;
    let mut lines = 0usize;
    for paragraph in text.split('\n') {
        let len = paragraph.chars().count();
        let para_lines = if len == 0 {
            1
        } else {
            len.div_ceil(chars_per_line)
        };
        lines = lines.saturating_add(para_lines);
        if lines >= usize::from(max_lines) {
            return u32::from(max_lines);
        }
    }
    (lines as u32).clamp(1, u32::from(max_lines))
}

fn build_notify_surface(
    state: &AppState,
    visible: &[NotificationItem],
    timers: &HashMap<u32, TimerBookkeeping>,
    (hovered_id, hovered_target): (Option<u32>, Option<&str>),
    expanded_groups: &HashSet<String>,
    now: Instant,
    stack: &mut ToastStack,
) -> Option<SurfaceSpec> {
    if visible.is_empty() || !state.config.notifications.enabled {
        *stack = ToastStack::default();
        return None;
    }

    let cfg = &state.config.notifications;
    let tokens = &state.design;
    let panel_role = BackgroundRole::Panel;
    let fill = tokens.color(ColorRole::Background(panel_role));
    let foreground = |role, threshold| tokens.foreground_for(role, fill, threshold);
    let on_surface = foreground(
        ColorRole::Foreground(ForegroundRole::Primary),
        TEXT_CONTRAST,
    );
    let secondary = foreground(
        ColorRole::Foreground(ForegroundRole::Secondary),
        TEXT_CONTRAST,
    );
    let muted = foreground(ColorRole::Foreground(ForegroundRole::Muted), TEXT_CONTRAST);

    let mut display_items = Vec::new();
    let mut seen_groups = HashSet::new();
    for item in visible {
        let group = if cfg.group_by_app
            && !item.app_name.is_empty()
            && item.urgency != NotificationUrgency::Critical
        {
            visible
                .iter()
                .filter(|other| {
                    other.app_name == item.app_name
                        && other.urgency != NotificationUrgency::Critical
                })
                .count()
        } else {
            1
        };
        if group < 2 {
            display_items.push((item, None));
        } else {
            let expanded = expanded_groups.contains(&item.app_name);
            if seen_groups.insert(&item.app_name) {
                display_items.push((item, Some((group, expanded))));
            } else if expanded {
                display_items.push((item, None));
            }
        }
    }

    let is_bottom = cfg.position.starts_with("bottom");
    if is_bottom == cfg.newest_on_edge {
        display_items.reverse();
    }

    let card_w = cfg.width.clamp(220, 640) as f32;
    let gap = cfg.gap.max(0) as f32;
    let radius = tokens.geometry.panel_radius.0;
    let panel_inset = tokens.geometry.panel_inset.0;
    let item_gap = 10.0;
    let expiry_h = 2.0;
    let close_size = tokens
        .components
        .metrics(ComponentId::CompactIconButton)
        .height
        .0;
    let badge_metrics = tokens.components.metrics(ComponentId::LabelBadge);
    let action_metrics = tokens.components.metrics(ComponentId::PillButton);
    let icon_size = tokens.icons.style(IconSize::Px24).slot.0;
    let text_x = panel_inset + icon_size + item_gap;
    let content_w = card_w - text_x - panel_inset;
    let label_sm = tokens.typography.style(TypeRole::LabelSm);
    let title = tokens.typography.style(TypeRole::TitleMd);
    let body = tokens.typography.style(TypeRole::BodyMd);
    let tabular = tokens.typography.style(TypeRole::MonoTabular);
    let font_scale = state.effective_font_scale;
    let app_h = label_sm.line_height.0 * font_scale;
    let meta_h = app_h.max(badge_metrics.height.0);
    let card_pad_y = panel_inset.max(14.0);
    let (anchor, _) = resolve_notify_anchor(&cfg.position, cfg.offset_x, cfg.offset_y);
    let anchored_side = anchor.intersects(Anchor::LEFT | Anchor::RIGHT);
    let slide = if anchored_side {
        (cfg.offset_x.max(0) as f32).min(panel_inset)
    } else {
        panel_inset
    };
    let resting_x = if anchor.contains(Anchor::RIGHT) {
        0.0
    } else {
        slide
    };
    let direction = if anchor.contains(Anchor::LEFT) {
        -1.0
    } else {
        1.0
    };
    let slide_x =
        |opacity: f32| (resting_x + direction * slide * (1.0 - opacity.clamp(0.0, 1.0))).round();
    let layer_w = card_w + if anchored_side { slide } else { 2.0 * slide };

    let mut cards = Vec::with_capacity(display_items.len());
    let mut hit_targets = Vec::with_capacity(display_items.len() * 3);
    let mut input_regions = Vec::with_capacity(display_items.len());
    let mut next_y = 0.0;
    for (&id, card) in &mut stack.cards {
        if !display_items.iter().any(|(item, _)| item.id == id) {
            card.opacity.set_target(0.0);
        }
    }

    for (idx, (item, group_info)) in display_items.iter().enumerate() {
        if idx > 0 {
            next_y += gap;
        }
        let motion = stack.cards.entry(item.id).or_insert_with(|| ToastMotion {
            y: tokens.motion.snappy.spring(next_y, false),
            opacity: tokens.motion.snappy.spring(0.0, true),
            paint: None,
        });
        motion.y.set_target(next_y);
        motion.opacity.set_target(1.0);
        let pos_y = motion.y.value.max(0.0).round();
        let pos_x = slide_x(motion.opacity.value);
        let mut commands = Vec::with_capacity(20);
        let hit_start = hit_targets.len();
        let critical = item.urgency == NotificationUrgency::Critical;
        let role = match item.urgency {
            NotificationUrgency::Low => AccentRole::Info,
            NotificationUrgency::Normal => AccentRole::Accent,
            NotificationUrgency::Critical => AccentRole::Danger,
        };
        let mark = foreground(ColorRole::Accent(role, AccentPart::Mark), MARK_CONTRAST);
        let icon_ink = if item.urgency == NotificationUrgency::Low {
            muted
        } else {
            mark
        };
        let show_meta = !item.app_name.is_empty() || critical || group_info.is_some();
        let summary_text = if item.summary.trim().is_empty() {
            item.app_name.as_str()
        } else {
            item.summary.as_str()
        };
        let header_w = content_w - close_size - item_gap;
        let summary_w = if show_meta { content_w } else { header_w };
        let summary_lines =
            estimate_lines(summary_text, summary_w, title.size_px.0 * font_scale, 2).max(1);
        let summary_h = summary_lines as f32 * title.line_height.0 * font_scale;
        let body_max = if matches!(group_info, Some((_, true))) {
            4
        } else {
            2
        };
        let body_lines = estimate_lines(
            item.body.trim(),
            content_w,
            body.size_px.0 * font_scale,
            body_max,
        );
        let body_h = body_lines as f32 * body.line_height.0 * font_scale;

        let visible_actions: Vec<_> = item
            .actions
            .iter()
            .filter(|a| a.key != "default" && !a.label.trim().is_empty())
            .take(3)
            .collect();
        let actions_h = if visible_actions.is_empty() {
            0.0
        } else {
            action_metrics.height.0
        };

        let timeout_frac: Option<f32> = if cfg.show_progress_bar {
            timers.get(&item.id).and_then(|tb| {
                let rem = if hovered_id == Some(item.id) {
                    tb.remaining_ms
                } else {
                    let elapsed = now.saturating_duration_since(tb.started_at).as_millis() as u64;
                    tb.remaining_ms.saturating_sub(elapsed)
                };
                (tb.total_ms > 0).then(|| (rem as f32 / tb.total_ms as f32).clamp(0.0, 1.0))
            })
        } else {
            None
        };
        let value_pct = if cfg.show_progress_bar {
            item.progress_value.map(|v| v.min(100))
        } else {
            None
        };
        let prog_h = value_pct.map_or(0.0, |_| tabular.line_height.0 * font_scale);
        let meta_gap = 4.0;
        let body_gap = 4.0;
        let mut inner_h = summary_h;
        if show_meta {
            inner_h += meta_h.max(close_size) + meta_gap;
        }
        if body_h > 0.0 {
            inner_h += body_gap + body_h;
        }
        if prog_h > 0.0 {
            inner_h += body_gap + prog_h;
        }
        if actions_h > 0.0 {
            inner_h += item_gap + actions_h;
        }
        let card_top_pad = card_pad_y
            + if timeout_frac.is_some() {
                expiry_h
            } else {
                0.0
            };
        let card_h = (card_top_pad + inner_h.max(icon_size) + card_pad_y).ceil();
        let card_rect = Rect::new(0.0, 0.0, card_w, card_h);
        draw_panel(
            &mut commands,
            tokens,
            card_rect,
            radius,
            ElevationLevel::Level1,
        );
        if critical {
            let line_y = radius.max(panel_inset);
            draw_hairline(
                &mut commands,
                Rect::new(1.0, line_y, 0.0, card_h - 2.0 * line_y),
                true,
                mark,
            );
        }
        if let Some(frac) = timeout_frac {
            let x = radius.max(panel_inset);
            draw_progress(
                &mut commands,
                tokens,
                Rect::new(x, 4.0, card_w - 2.0 * x, expiry_h),
                frac,
                role,
            );
        }

        let icon_rect = Rect::new(panel_inset, card_top_pad, icon_size, icon_size);
        if item.app_icon.trim().is_empty() {
            draw_icon(
                &mut commands,
                icon_rect,
                IconKind::Bell,
                icon_ink,
                false,
                None,
            );
        } else {
            commands.push(PaintCmd::theme_icon(
                icon_rect,
                item.app_icon.trim(),
                icon_ink,
                Some(IconKind::Bell),
            ));
        }
        let control_state = |id: &str| ControlState {
            hovered: hovered_target == Some(id),
            ..ControlState::default()
        };
        let close_rect = Rect::new(
            card_w - panel_inset - close_size,
            card_top_pad,
            close_size,
            close_size,
        );
        let close_id = format!("notify:dismiss:{}", item.id);
        let close_layout = draw_button(
            &mut commands,
            tokens,
            Control::new(close_rect, panel_role).with_state(control_state(&close_id)),
            Button::CompactIcon,
            Content {
                text: "",
                icon: Some(IconKind::Close),
            },
        );

        let mut row_y = card_top_pad;
        if show_meta {
            let meta_row_h = meta_h.max(close_size);
            let badge_w = if critical || group_info.is_some() {
                76.0
            } else {
                0.0
            };
            let app_label = if item.app_name.is_empty() {
                "Alert"
            } else {
                item.app_name.as_str()
            };
            let app_w = if badge_w > 0.0 {
                header_w - badge_w - item_gap
            } else {
                header_w
            };
            let app_ink = if critical {
                foreground(ColorRole::Accent(role, AccentPart::Ink), TEXT_CONTRAST)
            } else {
                secondary
            };
            draw_text(
                &mut commands,
                tokens,
                Rect::new(text_x, row_y + (meta_row_h - app_h) * 0.5, app_w, app_h),
                app_label,
                app_ink,
                TypeRole::LabelSm,
                TextAlign::Left,
                1,
            );
            let badge_x = close_rect.x - item_gap - badge_w;
            let badge_rect = Rect::new(
                badge_x,
                row_y + (meta_row_h - badge_metrics.height.0) * 0.5,
                badge_w,
                badge_metrics.height.0,
            );
            if critical {
                draw_badge(&mut commands, tokens, badge_rect, "CRITICAL", role);
            } else if let Some((count, expanded)) = group_info {
                let label = if *expanded {
                    "Show less".to_string()
                } else {
                    format!("+{} more", count - 1)
                };
                let id = format!("notify:group:{}", item.app_name);
                let button_rect = Rect::new(badge_rect.x, badge_rect.y, badge_rect.w, MIN_TARGET.0);
                let layout = draw_button(
                    &mut commands,
                    tokens,
                    Control::new(button_rect, panel_role).with_state(control_state(&id)),
                    Button::Ghost,
                    Content {
                        text: &label,
                        icon: None,
                    },
                );
                if *expanded {
                    hit_targets.extend(layout.hit_target(id));
                }
            }
            row_y += meta_row_h + meta_gap;
        }
        draw_text(
            &mut commands,
            tokens,
            Rect::new(text_x, row_y, summary_w, summary_h),
            summary_text,
            on_surface,
            TypeRole::TitleMd,
            TextAlign::Left,
            2,
        );
        row_y += summary_h;

        if body_h > 0.0 {
            row_y += body_gap;
            draw_text(
                &mut commands,
                tokens,
                Rect::new(text_x, row_y, content_w, body_h),
                item.body.trim(),
                muted,
                TypeRole::BodyMd,
                TextAlign::Left,
                body_max,
            );
            row_y += body_h;
        }

        if let Some(pct) = value_pct {
            row_y += body_gap;
            let pct_w = (tabular.size_px.0 * font_scale * 3.0).min(content_w * 0.5);
            let track_w = content_w - pct_w - item_gap;
            draw_progress(
                &mut commands,
                tokens,
                Rect::new(text_x, row_y + (prog_h - TRACK.0) * 0.5, track_w, TRACK.0),
                f32::from(pct) / 100.0,
                role,
            );
            draw_text(
                &mut commands,
                tokens,
                Rect::new(text_x + track_w + item_gap, row_y, pct_w, prog_h),
                format!("{pct}%"),
                muted,
                TypeRole::MonoTabular,
                TextAlign::Right,
                1,
            );
            row_y += prog_h;
        }

        if !visible_actions.is_empty() {
            row_y += item_gap;
            let count = visible_actions.len() as f32;
            let btn_w = (content_w - item_gap * (count - 1.0)) / count;
            for (btn_idx, act) in visible_actions.iter().enumerate() {
                let bx = text_x + btn_idx as f32 * (btn_w + item_gap);
                let btn_rect = Rect::new(bx, row_y, btn_w, actions_h);
                let id = format!("notify:action:{}:{}", item.id, act.key);
                let layout = draw_button(
                    &mut commands,
                    tokens,
                    Control::new(btn_rect, panel_role).with_state(control_state(&id)),
                    Button::Pill,
                    Content {
                        text: &act.label,
                        icon: None,
                    },
                );
                hit_targets.extend(layout.hit_target(id));
            }
        }

        hit_targets.extend(close_layout.hit_target(close_id));
        if matches!(group_info, Some((_, false))) {
            hit_targets.push(HitTarget {
                rect: card_rect,
                id: format!("notify:group:{}", item.app_name),
            });
        } else {
            hit_targets.push(HitTarget {
                rect: card_rect,
                id: format!("notify:card:{}", item.id),
            });
        }

        let rect = Rect::new(pos_x, pos_y, card_w, card_h);
        for hit in &mut hit_targets[hit_start..] {
            hit.rect.x += rect.x;
            hit.rect.y += rect.y;
        }
        let current_hits = hit_targets.len() - hit_start;
        hit_targets.rotate_right(current_hits);
        input_regions.push(rect);
        let paint = PaintCmd::TransformedGroup {
            rect,
            scale: 1.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            opacity: motion.opacity.value,
            commands,
        };
        motion.paint = Some(paint.clone());
        cards.push(paint);
        next_y += card_h;
    }
    for motion in stack
        .cards
        .values()
        .filter(|card| card.opacity.target == 0.0)
    {
        if let Some(mut paint) = motion.paint.clone() {
            if let PaintCmd::TransformedGroup { rect, opacity, .. } = &mut paint {
                *opacity = motion.opacity.value;
                rect.x = slide_x(*opacity);
            }
            cards.insert(0, paint);
        }
    }
    let animating = stack.animating();
    let target_height = next_y.ceil() as u32;
    let total_h = if animating {
        target_height.max(stack.previous_height)
    } else {
        target_height
    };
    stack.previous_height = total_h;
    let (anchor, margin) = resolve_notify_anchor(
        &cfg.position,
        cfg.offset_x.max(0) - if anchored_side { slide as i32 } else { 0 },
        cfg.offset_y.max(0),
    );
    Some(SurfaceSpec {
        id: SURFACE_ID.to_string(),
        namespace: if cfg.group_by_app {
            "kaze-notify-group"
        } else {
            NAMESPACE
        }
        .into(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::None,
        anchor,
        exclusive_zone: 0,
        width: layer_w.ceil() as u32,
        height: total_h,
        margin,
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands: cards,
        hit_targets,
        animating,
        input_regions: Some(input_regions),
        ime_cursor_rect: None,
        track_pointer_motion: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::surface::DesignPaint;
    use kaze_core::{Config, NotificationAction};

    fn card_commands(spec: &SurfaceSpec) -> &[PaintCmd] {
        match spec.commands.first().expect("card group") {
            PaintCmd::TransformedGroup { commands, .. } => commands,
            _ => panic!("expected toast paint group"),
        }
    }

    #[test]
    fn removing_a_toast_drops_its_hits_before_its_visual_and_lock_keeps_history() {
        let mut state = AppState::new(Config::default());
        let mut ext = NotifyExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        let frame = SystemEvent::FrameTick {
            surface_id: SURFACE_ID.into(),
            dt_secs: 1.0 / 60.0,
        };
        for id in [1, 2] {
            ext.on_event(
                &SystemEvent::NotificationReceived(sample_notif(
                    id,
                    NotificationUrgency::Normal,
                    "toast",
                )),
                &mut ctx,
            );
        }
        for _ in 0..60 {
            ext.on_event(&frame, &mut ctx);
        }
        assert!(!ext.surfaces()[0].animating);
        ext.on_event(&SystemEvent::NotificationCloseRequested { id: 2 }, &mut ctx);
        let s = &ext.surfaces()[0];
        assert_eq!(s.commands.len(), 2);
        assert!(!s.hit_targets.iter().any(|hit| hit.id.ends_with(":2")));
        for _ in 0..60 {
            ext.on_event(&frame, &mut ctx);
        }
        assert_eq!(ext.surfaces()[0].commands.len(), 1);
        assert!(!ext.surfaces()[0].animating);
        ext.on_event(&SystemEvent::SessionLockRequested, &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert_eq!(ext.history_items().len(), 2);
    }

    fn sample_notif(id: u32, urgency: NotificationUrgency, summary: &str) -> NotificationItem {
        NotificationItem {
            id,
            app_name: "kaze-test".into(),
            summary: summary.into(),
            body: "N\u{1ed9}i dung ti\u{1ebf}ng Vi\u{1ec7}t c\u{f3} d\u{1ea5}u \u{1f514}".into(),
            app_icon: String::new(),
            urgency,
            actions: Vec::new(),
            expire_timeout_ms: -1,
            resident: false,
            transient: false,
            sync_tag: None,
            timestamp_epoch_secs: 1_700_000_000,
            progress_value: None,
        }
    }

    #[test]
    fn starts_empty_shows_stack_and_frees_surface_on_expiry() {
        let mut state = AppState::new(Config::default());
        let mut ext = NotifyExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        assert!(ext.surfaces().is_empty());

        let n1 = sample_notif(
            1,
            NotificationUrgency::Normal,
            "Xin ch\u{e0}o Vi\u{1ec7}t Nam",
        );
        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(&SystemEvent::NotificationReceived(n1), &mut ctx);
            assert!(dirty.contains(DirtyFlags::NOTIFY));
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::ScheduleTimer { id, after_ms: 5000 } if id == "notify:expire:1"
            )));
        }
        assert_eq!(state.active_notifications, 1);
        assert_eq!(state.unread_notifications, 1);
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-notify");
        assert_eq!(specs[0].layer, Layer::Overlay);

        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(
                &SystemEvent::TimerFired {
                    id: "notify:expire:1".into(),
                },
                &mut ctx,
            );
            assert!(dirty.contains(DirtyFlags::NOTIFY));
            assert!(ctx.actions.contains(&ShellAction::NotifyClosed {
                id: 1,
                reason: REASON_EXPIRED,
            }));
        }
        assert!(ext.surfaces().is_empty());
        assert_eq!(state.active_notifications, 0);
        assert_eq!(state.history_notifications, 1);
    }

    #[test]
    fn dnd_suppresses_normal_but_critical_ignores_explicit_timeout() {
        let mut state = AppState::new(Config::default());
        state.config.island.absorb_notify = Some(true);
        state.dnd = true;
        let mut ext = NotifyExtension::new();

        let normal = sample_notif(10, NotificationUrgency::Normal, "Muted message");
        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(&SystemEvent::NotificationReceived(normal), &mut ctx);
            assert!(dirty.is_empty());
            assert!(ctx.actions.is_empty());
        }
        assert!(ext.surfaces().is_empty());
        assert_eq!(ext.history_items().len(), 1);
        assert_eq!(state.unread_notifications, 1);

        let mut crit = sample_notif(
            11,
            NotificationUrgency::Critical,
            "Pin y\u{1ebf}u 5% \u{26a0}\u{fe0f}",
        );
        crit.expire_timeout_ms = 250;
        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(&SystemEvent::NotificationReceived(crit), &mut ctx);
            assert!(dirty.contains(DirtyFlags::NOTIFY));
            assert!(ctx.actions.contains(&ShellAction::CancelTimer {
                id: "notify:expire:11".into(),
            }));
            assert!(
                !ctx.actions
                    .iter()
                    .any(|a| matches!(a, ShellAction::ScheduleTimer { .. })),
                "critical notification must ignore a client-specified timeout"
            );
            ext.on_event(
                &SystemEvent::TimerFired {
                    id: "notify:expire:11".into(),
                },
                &mut ctx,
            );
        }
        assert_eq!(ext.visible_items().len(), 1);
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert!(card_commands(&specs[0]).iter().any(|cmd| matches!(cmd,
            PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "CRITICAL")));
    }

    #[test]
    fn explicit_island_absorption_keeps_normal_toasts_out_of_the_layer_stack() {
        let mut state = AppState::new(Config::default());
        assert!(!state.island_always_visible());
        state.config.island.absorb_notify = Some(true);
        let mut ext = NotifyExtension::new();
        ext.on_event(
            &SystemEvent::NotificationReceived(sample_notif(
                1,
                NotificationUrgency::Normal,
                "Hello",
            )),
            &mut ShellContext::new(&mut state),
        );
        assert!(ext.surfaces().is_empty());
        assert_eq!(state.unread_notifications, 1);
    }

    #[test]
    fn replaces_id_and_sync_tag_update_card_in_place() {
        let mut state = AppState::new(Config::default());
        let mut ext = NotifyExtension::new();

        let mut n1 = sample_notif(5, NotificationUrgency::Normal, "Step 1");
        n1.sync_tag = Some("kaze-display".into());
        let mut n2 = sample_notif(5, NotificationUrgency::Normal, "Step 2");
        n2.sync_tag = Some("kaze-display".into());
        let mut n3 = sample_notif(6, NotificationUrgency::Normal, "Step 3");
        n3.sync_tag = Some("kaze-display".into());

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationReceived(n1), &mut ctx);
            ext.on_event(&SystemEvent::NotificationReceived(n2), &mut ctx);
            ext.on_event(&SystemEvent::NotificationReceived(n3), &mut ctx);
        }
        assert_eq!(ext.visible_items().len(), 1);
        assert_eq!(ext.visible_items()[0].id, 6);
        assert_eq!(ext.visible_items()[0].summary, "Step 3");
        assert_eq!(ext.history_items().len(), 1);
    }

    #[test]
    fn left_click_invokes_default_action_and_clear_all_closes_stack() {
        let mut state = AppState::new(Config::default());
        let mut ext = NotifyExtension::new();

        let mut n1 = sample_notif(
            20,
            NotificationUrgency::Normal,
            "C\u{f3} tin nh\u{1eaf}n m\u{1edb}i",
        );
        n1.actions = vec![
            NotificationAction {
                key: "default".into(),
                label: "M\u{1edf}".into(),
            },
            NotificationAction {
                key: "reply".into(),
                label: "Tr\u{1ea3} l\u{1edd}i".into(),
            },
        ];
        let n2 = sample_notif(21, NotificationUrgency::Low, "Background done");

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationReceived(n1), &mut ctx);
            ext.on_event(&SystemEvent::NotificationReceived(n2), &mut ctx);
        }
        assert_eq!(ext.visible_items().len(), 2);

        // Left click card 20 triggers default action and closes it.
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "notify:card:20".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert!(ctx.actions.contains(&ShellAction::NotifyActionInvoked {
                id: 20,
                action_key: "default".into(),
            }));
            assert!(ctx.actions.contains(&ShellAction::NotifyClosed {
                id: 20,
                reason: REASON_DISMISSED,
            }));
        }
        assert_eq!(ext.visible_items().len(), 1);

        // Clear all dismisses remaining popup and resets unread counter.
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationClearAll, &mut ctx);
            assert!(ctx.actions.contains(&ShellAction::NotifyClosed {
                id: 21,
                reason: REASON_DISMISSED,
            }));
        }
        assert!(ext.surfaces().is_empty());
        assert_eq!(state.unread_notifications, 0);
    }

    #[test]
    fn action_without_default_is_clickable_and_right_click_dismisses_resident() {
        let mut state = AppState::new(Config::default());
        let mut ext = NotifyExtension::new();
        let mut item = sample_notif(1, NotificationUrgency::Normal, "New message");
        item.resident = true;
        item.actions.push(NotificationAction {
            key: "open".into(),
            label: "Open".into(),
        });
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(&SystemEvent::NotificationReceived(item), &mut ctx);
        let spec = ext.surfaces().pop().expect("notification");
        let card = spec.hit_targets.last().expect("card target");
        assert_eq!(card.id, "notify:card:1");
        assert_eq!(spec.hit_targets[0].id, "notify:action:1:open");
        ctx.actions.clear();
        ext.handle_click(&card.id, PointerButton::Left, &mut ctx);
        assert_eq!(
            ctx.actions,
            [ShellAction::NotifyActionInvoked {
                id: 1,
                action_key: "open".into()
            }]
        );
        ext.handle_click(&card.id, PointerButton::Right, &mut ctx);
        assert!(ctx.actions.contains(&ShellAction::NotifyClosed {
            id: 1,
            reason: REASON_DISMISSED
        }));
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn history_ring_buffer_caps_at_configured_limit() {
        let mut cfg = Config::default();
        cfg.notifications.history_limit = 5;
        cfg.notifications.max_visible = 3;
        let mut state = AppState::new(cfg);
        let mut ext = NotifyExtension::new();

        for id in 1..=12u32 {
            let n = sample_notif(id, NotificationUrgency::Normal, &format!("Msg {id}"));
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationReceived(n), &mut ctx);
        }

        assert_eq!(ext.visible_items().len(), 3);
        assert_eq!(ext.history_items().len(), 5);
        assert_eq!(ext.history_items()[0].id, 12);
        assert_eq!(ext.history_items()[4].id, 8);
    }

    #[test]
    fn group_by_app_newest_on_edge_progress_bar_and_hover_pause() {
        use std::time::Duration;
        let mut cfg = Config::default();
        cfg.island.enabled = true;
        cfg.notifications.group_by_app = true;
        cfg.notifications.position = "bottom_right".into();
        cfg.notifications.newest_on_edge = true;
        cfg.notifications.show_progress_bar = true;

        let mut state = AppState::new(cfg);
        let t0 = Instant::now();
        let mut ext = NotifyExtension::new();
        ext.now_override = Some(t0);

        let mut n1 = sample_notif(1, NotificationUrgency::Normal, "First");
        n1.app_name = "chat".into();
        n1.progress_value = Some(40);
        let mut n2 = sample_notif(2, NotificationUrgency::Normal, "Second");
        n2.app_name = "chat".into();
        let n3 = sample_notif(3, NotificationUrgency::Normal, "Latest other");

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationReceived(n1), &mut ctx);
            ext.on_event(&SystemEvent::NotificationReceived(n2), &mut ctx);
            ext.on_event(&SystemEvent::NotificationReceived(n3), &mut ctx);
        }

        // Grouped chat (+1 more) + n3 => 2 top-level cards, newest (n3) at bottom for bottom_right newest_on_edge
        let spec = ext.surfaces();
        let card_targets: Vec<&HitTarget> = spec[0]
            .hit_targets
            .iter()
            .filter(|t| t.id.starts_with("notify:card:") || t.id.starts_with("notify:group:"))
            .collect();
        assert_eq!(card_targets.len(), 2);
        assert_eq!(card_targets[0].id, "notify:card:3");
        assert_eq!(card_targets[1].id, "notify:group:chat");

        assert_eq!(spec[0].namespace, "kaze-notify-group");
        // Expand group in place on click -> renders 3 cards.
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "notify:group:chat".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
        }
        assert_eq!(
            ext.surfaces()[0]
                .hit_targets
                .iter()
                .filter(|t| t.id.starts_with("notify:card:"))
                .count(),
            3
        );

        assert_eq!(ext.surfaces()[0].namespace, spec[0].namespace);
        assert_eq!(ext.surfaces()[0].id, spec[0].id);

        // Hover pauses timer and leave resumes with remaining duration
        let card3_rect = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|t| t.id == "notify:card:3")
            .expect("card 3")
            .rect;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.now_override = Some(t0 + Duration::from_millis(1200));
            ext.on_event(
                &SystemEvent::PointerEnter {
                    surface_id: SURFACE_ID.into(),
                    x: card3_rect.x + 10.0,
                    y: card3_rect.y + 10.0,
                },
                &mut ctx,
            );
            assert!(ctx.actions.contains(&ShellAction::CancelTimer {
                id: "notify:expire:3".into(),
            }));
            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerLeave {
                    surface_id: SURFACE_ID.into(),
                },
                &mut ctx,
            );
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::ScheduleTimer { id, after_ms }
                    if id == "notify:expire:3" && *after_ms <= 3800 && *after_ms >= 3700
            )));
        }
    }

    #[test]
    fn toast_fits_its_surface_and_only_critical_has_a_semantic_edge() {
        let mut state = AppState::new(Config::default());
        let width = state.config.notifications.width;
        state.config.notifications.offset_x = 12;
        state.config.notifications.offset_y = 12;
        let tokens = &state.design;
        let error = tokens.foreground_for(
            ColorRole::Accent(AccentRole::Danger, AccentPart::Mark),
            tokens.color(ColorRole::Background(BackgroundRole::Panel)),
            MARK_CONTRAST,
        );
        for urgency in [NotificationUrgency::Normal, NotificationUrgency::Critical] {
            let mut ext = NotifyExtension::new();
            ext.on_event(
                &SystemEvent::NotificationReceived(sample_notif(1, urgency, "New message")),
                &mut ShellContext::new(&mut state),
            );
            let spec = ext.surfaces().pop().expect("notify surface");
            assert_eq!(spec.margin.top, 12);
            assert_eq!(spec.margin.right, 0);
            let card = spec.input_regions.as_ref().expect("input regions")[0];
            assert_eq!(card.w, width as f32);
            assert!(card.x + card.w <= spec.width as f32);
            let has_error_edge = card_commands(&spec).iter().any(|cmd| {
                matches!(cmd, PaintCmd::Design(DesignPaint::Hairline { vertical: true, color, .. }) if *color == error)
            });
            assert_eq!(has_error_edge, urgency == NotificationUrgency::Critical);
        }
    }

    #[test]
    fn renders_icon_close_button_and_splits_timeout_from_progress_value() {
        let mut state = AppState::new(Config::default());
        state.config.notifications.show_progress_bar = true;
        let mut ext = NotifyExtension::new();
        let mut n = sample_notif(42, NotificationUrgency::Normal, "Downloading");
        n.app_icon = "firefox".into();
        n.progress_value = Some(65);
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::NotificationReceived(n), &mut ctx);
        }
        let spec = ext.surfaces().pop().expect("notify surface");
        let commands = card_commands(&spec);
        assert!(commands
            .iter()
            .any(|c| matches!(c, PaintCmd::ThemeIcon { name, .. } if name == "firefox")));
        assert!(commands.iter().any(|c| matches!(
            c,
            PaintCmd::Design(DesignPaint::Icon {
                kind: IconKind::Close,
                ..
            })
        )));
        assert!(commands
            .iter()
            .any(|c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, style, .. }) if text == "65%" && style.tabular_nums)));
        assert!(spec.hit_targets.iter().any(|h| h.id == "notify:dismiss:42"));

        let mut ctx = ShellContext::new(&mut state);
        ext.handle_click("notify:dismiss:42", PointerButton::Left, &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert!(ctx.actions.contains(&ShellAction::NotifyClosed {
            id: 42,
            reason: REASON_DISMISSED,
        }));
    }
}
