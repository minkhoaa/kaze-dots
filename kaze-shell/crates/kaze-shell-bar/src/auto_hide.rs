use kaze_config::config_types::BarConfig;
use kaze_render::animation::Easing;

use crate::widget::BarSnapshot;
use crate::widgets_shell::window_matches_workspace;

pub fn resolve_bar_layer(layer: &str, attached_panel_open: bool) -> &'static str {
    match layer {
        "overlay" => "overlay",
        "auto" if attached_panel_open => "overlay",
        _ => "top",
    }
}

pub fn edge_distance(bar: &BarConfig) -> i32 {
    kaze_config::schema::ranges::bar_thickness(bar.thickness)
        .saturating_add(bar.margin_edge.max(0))
        .saturating_add(bar.margin_opposite_edge.max(0))
}

pub fn exclusive_zone(bar: &BarConfig, shown: bool, layer_margin: i32) -> i32 {
    if !bar.reserve_space
        || (bar.auto_hide || bar.smart_auto_hide) && bar.auto_hide_reserve_space && !shown
    {
        0
    } else {
        edge_distance(bar)
            .saturating_sub(layer_margin.max(0))
            .max(0)
    }
}

pub fn effective_auto_hide_delay_ms(config: &BarConfig) -> u64 {
    if config.auto_hide || config.smart_auto_hide {
        config.auto_hide_delay_ms.max(0) as u64
    } else {
        0
    }
}

pub fn wants_pinned_visible(
    snapshot: &BarSnapshot,
    overview_open: bool,
    monitor_name: Option<&str>,
) -> bool {
    if overview_open {
        return true;
    }
    snapshot
        .workspaces
        .iter()
        .filter(|ws| {
            ws.active
                && monitor_name
                    .filter(|m| !m.is_empty())
                    .is_none_or(|m| ws.monitor.is_empty() || ws.monitor == m)
        })
        .all(|active| {
            if !snapshot.windows_known && active.occupied {
                return false;
            }
            !snapshot.windows.iter().any(|w| {
                !w.minimized
                    && window_matches_workspace(
                        w,
                        snapshot.window_workspaces.get(&w.id).map(String::as_str),
                        active,
                    )
            })
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoHideController {
    pub hovered: bool,
    pub revealed: bool,
    pub reveal_deadline_ms: Option<u64>,
    pub hide_deadline_ms: Option<u64>,
    pub peek_debounce_until: Option<u64>,
    pending_peek_duration_ms: u64,
    pub peek_until: Option<u64>,
    pub slide_progress: f32,
    slide_linear: f32,
}

impl Default for AutoHideController {
    fn default() -> Self {
        Self {
            hovered: false,
            revealed: false,
            reveal_deadline_ms: None,
            hide_deadline_ms: None,
            peek_debounce_until: None,
            pending_peek_duration_ms: 0,
            peek_until: None,
            slide_progress: 0.0,
            slide_linear: 0.0,
        }
    }
}

impl AutoHideController {
    pub fn new(revealed: bool) -> Self {
        let progress = if revealed { 1.0 } else { 0.0 };
        Self {
            hovered: false,
            revealed,
            reveal_deadline_ms: None,
            hide_deadline_ms: None,
            peek_debounce_until: None,
            pending_peek_duration_ms: 0,
            peek_until: None,
            slide_progress: progress,
            slide_linear: progress,
        }
    }

    pub fn on_enter(&mut self) -> bool {
        self.on_enter_with_delay(0, 0)
    }

    pub fn on_enter_with_delay(&mut self, now_ms: u64, reveal_delay_ms: u64) -> bool {
        let was_hovered = self.hovered;
        self.hovered = true;
        self.hide_deadline_ms = None;
        if self.revealed || reveal_delay_ms == 0 {
            self.reveal_deadline_ms = None;
            let changed = !self.revealed;
            self.revealed = true;
            changed
        } else {
            if !was_hovered && self.reveal_deadline_ms.is_none() {
                self.reveal_deadline_ms = Some(now_ms.saturating_add(reveal_delay_ms));
            }
            false
        }
    }

    pub fn on_leave(&mut self, now_ms: u64, delay_ms: u64) -> bool {
        self.hovered = false;
        self.reveal_deadline_ms = None;
        if delay_ms == 0 {
            self.hide_deadline_ms = None;
            let changed = self.revealed;
            self.revealed = false;
            changed
        } else {
            self.hide_deadline_ms = Some(now_ms.saturating_add(delay_ms));
            false
        }
    }

    pub fn trigger_peek(&mut self, now_ms: u64, duration_ms: u64) -> bool {
        if duration_ms == 0 {
            return false;
        }
        self.peek_debounce_until = None;
        self.pending_peek_duration_ms = 0;
        let was_peeking = self.is_peeking(now_ms);
        let deadline = now_ms.saturating_add(duration_ms);
        self.peek_until = Some(self.peek_until.map_or(deadline, |prev| prev.max(deadline)));
        !was_peeking
    }

    pub fn schedule_peek(&mut self, now_ms: u64, debounce_ms: u64, duration_ms: u64) -> bool {
        if duration_ms == 0 {
            return false;
        }
        if debounce_ms == 0 || self.is_peeking(now_ms) {
            return self.trigger_peek(now_ms, duration_ms);
        }
        self.peek_debounce_until = Some(now_ms.saturating_add(debounce_ms));
        self.pending_peek_duration_ms = duration_ms;
        false
    }

    pub fn is_peeking(&self, now_ms: u64) -> bool {
        self.peek_until.is_some_and(|until| now_ms < until)
    }

    pub fn poll_deadline(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        if let Some(deadline) = self.reveal_deadline_ms {
            if now_ms >= deadline && self.hovered {
                self.reveal_deadline_ms = None;
                changed |= !self.revealed;
                self.revealed = true;
            }
        }
        if let Some(deadline) = self.hide_deadline_ms {
            if now_ms >= deadline && !self.hovered {
                self.hide_deadline_ms = None;
                changed |= self.revealed;
                self.revealed = false;
            }
        }
        if let Some(deadline) = self.peek_debounce_until {
            if now_ms >= deadline {
                self.peek_debounce_until = None;
                let duration_ms = std::mem::take(&mut self.pending_peek_duration_ms);
                changed |= self.trigger_peek(now_ms, duration_ms);
            }
        }
        if let Some(until) = self.peek_until {
            if now_ms >= until {
                self.peek_until = None;
                changed = true;
            }
        }
        changed
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        [
            self.reveal_deadline_ms,
            self.hide_deadline_ms,
            self.peek_debounce_until,
            self.peek_until,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn is_visible(&self, auto_hide: bool, smart_keep: bool, panel_open: bool) -> bool {
        !auto_hide || smart_keep || panel_open || self.revealed || self.peek_until.is_some()
    }

    pub fn is_visible_at(
        &self,
        now_ms: u64,
        auto_hide: bool,
        smart_keep: bool,
        panel_open: bool,
    ) -> bool {
        !auto_hide || smart_keep || panel_open || self.revealed || self.is_peeking(now_ms)
    }

    pub fn is_slide_animating(&self, target_visible: bool) -> bool {
        let target = if target_visible { 1.0 } else { 0.0 };
        (self.slide_linear - target).abs() > 0.0001 || (self.slide_progress - target).abs() > 0.0001
    }

    pub fn tick_slide(&mut self, target_visible: bool, dt_ms: f32, duration_ms: f32) -> bool {
        let target = if target_visible { 1.0 } else { 0.0 };
        if !self.is_slide_animating(target_visible) {
            self.slide_linear = target;
            self.slide_progress = target;
            return false;
        }
        if !duration_ms.is_finite() || duration_ms <= 0.0 || !dt_ms.is_finite() {
            self.slide_linear = target;
            self.slide_progress = target;
            return true;
        }
        let step = (dt_ms.max(0.0) / duration_ms).clamp(0.0, 1.0);
        if target_visible {
            self.slide_linear = (self.slide_linear + step).min(1.0);
        } else {
            self.slide_linear = (self.slide_linear - step).max(0.0);
        }
        if (self.slide_linear - target).abs() <= 0.0001 {
            self.slide_linear = target;
            self.slide_progress = target;
        } else {
            let t = self.slide_linear.clamp(0.0, 1.0);
            self.slide_progress = if target_visible {
                Easing::EmphasizedDecel.sample(t)
            } else {
                1.0 - Easing::EmphasizedAccel.sample(1.0 - t)
            };
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_switch_peek_triggers_and_expires() {
        let mut ctrl = AutoHideController::default();
        assert!(!ctrl.is_visible(true, false, false));
        assert!(ctrl.trigger_peek(1_000, 1_500));
        assert!(!ctrl.trigger_peek(1_200, 500));
        assert!(ctrl.is_peeking(1_500));
        assert!(ctrl.is_visible(true, false, false));
        assert!(ctrl.is_visible_at(2_000, true, false, false));
        assert_eq!(ctrl.next_deadline_ms(), Some(2_500));
        assert!(!ctrl.poll_deadline(2_499));
        assert!(ctrl.poll_deadline(2_500));
        assert!(!ctrl.is_peeking(2_500));
        assert!(!ctrl.is_visible(true, false, false));
    }

    #[test]
    fn slide_animation_interpolates_and_stops_at_endpoints() {
        let mut ctrl = AutoHideController::default();
        assert_eq!(ctrl.slide_progress, 0.0);
        assert!(ctrl.is_slide_animating(true));

        assert!(ctrl.tick_slide(true, 90.0, 180.0));
        assert!(ctrl.slide_progress > 0.0 && ctrl.slide_progress < 1.0);
        assert!(ctrl.is_slide_animating(true));

        assert!(ctrl.tick_slide(true, 90.0, 180.0));
        assert_eq!(ctrl.slide_progress, 1.0);
        assert!(!ctrl.is_slide_animating(true));
        assert!(!ctrl.tick_slide(true, 16.0, 180.0));

        assert!(ctrl.is_slide_animating(false));
        assert!(ctrl.tick_slide(false, 60.0, 180.0));
        let mid = ctrl.slide_progress;
        assert!(mid > 0.0 && mid < 1.0);
        assert!(ctrl.tick_slide(false, 120.0, 180.0));
        assert_eq!(ctrl.slide_progress, 0.0);
        assert!(!ctrl.is_slide_animating(false));
        assert!(!ctrl.tick_slide(false, 16.0, 180.0));
    }

    #[test]
    fn asymmetric_m3_curves_are_monotonic_and_hit_endpoints() {
        let mut ctrl = AutoHideController::new(false);
        let mut prev = ctrl.slide_progress;
        for _ in 0..20 {
            if !ctrl.tick_slide(true, 15.0, 220.0) {
                break;
            }
            assert!(ctrl.slide_progress >= prev);
            assert!(ctrl.slide_progress <= 1.0);
            prev = ctrl.slide_progress;
        }
        assert_eq!(ctrl.slide_progress, 1.0);
        let mut prev_hide = ctrl.slide_progress;
        for _ in 0..20 {
            if !ctrl.tick_slide(false, 15.0, 220.0) {
                break;
            }
            assert!(ctrl.slide_progress <= prev_hide);
            assert!(ctrl.slide_progress >= 0.0);
            prev_hide = ctrl.slide_progress;
        }
        assert_eq!(ctrl.slide_progress, 0.0);
    }

    #[test]
    fn enter_reveal_delay_and_debounced_workspace_peek_honor_deadlines() {
        let mut ctrl = AutoHideController::default();
        assert!(!ctrl.on_enter_with_delay(100, 120));
        assert!(!ctrl.revealed);
        assert_eq!(ctrl.next_deadline_ms(), Some(220));
        assert!(!ctrl.poll_deadline(219));
        assert!(ctrl.poll_deadline(220));
        assert!(ctrl.revealed);
        assert!(ctrl.on_leave(250, 0));
        assert!(!ctrl.revealed);

        assert!(!ctrl.schedule_peek(1_000, 80, 450));
        assert!(!ctrl.is_peeking(1_050));
        assert_eq!(ctrl.next_deadline_ms(), Some(1_080));
        assert!(ctrl.poll_deadline(1_080));
        assert!(ctrl.is_peeking(1_080));
        assert_eq!(ctrl.next_deadline_ms(), Some(1_530));
        assert!(ctrl.poll_deadline(1_530));
        assert!(!ctrl.is_peeking(1_530));
    }
}
