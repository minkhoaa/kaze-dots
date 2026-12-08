use serde::{Deserialize, Serialize};

use crate::hook_manager::{EnvOverride, HookKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum BatteryState {
    #[default]
    Unknown = 0,
    Charging = 1,
    Discharging = 2,
    Empty = 3,
    FullyCharged = 4,
    PendingCharge = 5,
    PendingDischarge = 6,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UPowerState {
    pub percentage: f64,
    pub energy_rate: f64,
    pub state: BatteryState,
    pub time_to_empty: i64,
    pub time_to_full: i64,
    pub energy: f64,
    pub is_present: bool,
    pub on_battery: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatteryHookEvent {
    pub kind: HookKind,
    pub env: Vec<EnvOverride>,
}

fn battery_state_hook(state: BatteryState) -> Option<HookKind> {
    match state {
        BatteryState::Charging => Some(HookKind::BatteryCharging),
        BatteryState::Discharging => Some(HookKind::BatteryDischarging),
        BatteryState::FullyCharged | BatteryState::PendingCharge => Some(HookKind::BatteryPlugged),
        BatteryState::Unknown | BatteryState::Empty | BatteryState::PendingDischarge => None,
    }
}

const fn battery_state_hook_value(state: BatteryState) -> &'static str {
    match state {
        BatteryState::Charging => "charging",
        BatteryState::Discharging => "discharging",
        BatteryState::Empty => "empty",
        BatteryState::FullyCharged => "fully_charged",
        BatteryState::PendingCharge => "pending_charge",
        BatteryState::PendingDischarge => "pending_discharge",
        BatteryState::Unknown => "unknown",
    }
}

fn normalized_battery_percent(percentage: f64) -> i32 {
    if !percentage.is_finite() {
        return 0;
    }
    percentage.round().clamp(0.0, 100.0) as i32
}

#[derive(Clone, Debug, Default)]
pub struct BatteryHookState {
    initialized: bool,
    last_state_hook: Option<HookKind>,
    last_percent: Option<i32>,
}

impl BatteryHookState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self, state: &UPowerState) {
        self.initialized = true;
        self.last_state_hook = battery_state_hook(state.state);
        self.last_percent = state
            .is_present
            .then(|| normalized_battery_percent(state.percentage));
    }

    pub fn update(&mut self, state: &UPowerState) -> Vec<BatteryHookEvent> {
        let mut events = Vec::new();
        if !self.initialized {
            self.reset(state);
            return events;
        }

        if !state.is_present {
            self.last_state_hook = None;
            self.last_percent = None;
            return events;
        }

        if let Some(state_hook) = battery_state_hook(state.state) {
            if self.last_state_hook != Some(state_hook) {
                events.push(BatteryHookEvent {
                    kind: state_hook,
                    env: Vec::new(),
                });
            }
            self.last_state_hook = Some(state_hook);
        }

        let percent = normalized_battery_percent(state.percentage);
        if self
            .last_percent
            .replace(percent)
            .is_some_and(|previous| previous != percent)
        {
            events.push(BatteryHookEvent {
                kind: HookKind::BatteryPercentageChanged,
                env: vec![
                    EnvOverride::new(
                        "KAZE_SHELL_BATTERY_STATE",
                        battery_state_hook_value(state.state),
                    ),
                    EnvOverride::new("KAZE_SHELL_BATTERY_PERCENT", percent.to_string()),
                ],
            });
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery_state(state: BatteryState, percentage: f64, is_present: bool) -> UPowerState {
        UPowerState {
            percentage,
            state,
            is_present,
            ..UPowerState::default()
        }
    }

    fn env_value<'a>(event: &'a BatteryHookEvent, key: &str) -> Option<&'a str> {
        event
            .env
            .iter()
            .find(|entry| entry.name == key)
            .map(|entry| entry.value.as_str())
    }

    #[test]
    fn battery_state_transitions_and_percentage_events() {
        let mut hooks = BatteryHookState::new();
        hooks.reset(&battery_state(BatteryState::Charging, 50.0, true));

        assert!(hooks
            .update(&battery_state(BatteryState::Unknown, 50.0, true))
            .is_empty());
        assert!(hooks
            .update(&battery_state(BatteryState::Charging, 50.0, true))
            .is_empty());

        let events = hooks.update(&battery_state(BatteryState::Discharging, 50.0, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryDischarging);
        assert!(events[0].env.is_empty());

        assert!(hooks
            .update(&battery_state(BatteryState::PendingDischarge, 50.0, true))
            .is_empty());
        assert!(hooks
            .update(&battery_state(BatteryState::Discharging, 50.0, true))
            .is_empty());

        let events = hooks.update(&battery_state(BatteryState::Charging, 50.0, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryCharging);
        assert!(events[0].env.is_empty());

        let events = hooks.update(&battery_state(BatteryState::Charging, 51.0, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryPercentageChanged);
        assert_eq!(
            env_value(&events[0], "KAZE_SHELL_BATTERY_STATE"),
            Some("charging")
        );
        assert_eq!(
            env_value(&events[0], "KAZE_SHELL_BATTERY_PERCENT"),
            Some("51")
        );

        let events = hooks.update(&battery_state(BatteryState::FullyCharged, 100.0, true));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, HookKind::BatteryPlugged);
        assert!(events[0].env.is_empty());
        assert_eq!(events[1].kind, HookKind::BatteryPercentageChanged);
        assert_eq!(
            env_value(&events[1], "KAZE_SHELL_BATTERY_STATE"),
            Some("fully_charged")
        );
        assert_eq!(
            env_value(&events[1], "KAZE_SHELL_BATTERY_PERCENT"),
            Some("100")
        );
        assert!(hooks
            .update(&battery_state(BatteryState::PendingCharge, 100.0, true))
            .is_empty());

        let events = hooks.update(&battery_state(BatteryState::Charging, 100.0, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryCharging);
        assert!(events[0].env.is_empty());

        assert!(hooks
            .update(&battery_state(BatteryState::Unknown, 0.0, false))
            .is_empty());
        let events = hooks.update(&battery_state(BatteryState::Discharging, 40.0, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryDischarging);
        assert!(events[0].env.is_empty());
    }

    #[test]
    fn first_update_initializes_silently_and_clamps_non_finite() {
        let mut hooks = BatteryHookState::new();
        assert!(hooks
            .update(&battery_state(BatteryState::Charging, f64::NAN, true))
            .is_empty());
        let events = hooks.update(&battery_state(BatteryState::Charging, 150.4, true));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, HookKind::BatteryPercentageChanged);
        assert_eq!(
            env_value(&events[0], "KAZE_SHELL_BATTERY_PERCENT"),
            Some("100")
        );
    }

    #[test]
    fn percentage_events_follow_rounded_clamped_changes() {
        let mut hooks = BatteryHookState::new();
        hooks.reset(&battery_state(BatteryState::Empty, 1.49, true));
        assert!(hooks
            .update(&battery_state(BatteryState::Empty, 1.1, true))
            .is_empty());

        let events = hooks.update(&battery_state(BatteryState::Empty, 1.5, true));
        assert_eq!(
            events,
            [BatteryHookEvent {
                kind: HookKind::BatteryPercentageChanged,
                env: vec![
                    EnvOverride::new("KAZE_SHELL_BATTERY_STATE", "empty"),
                    EnvOverride::new("KAZE_SHELL_BATTERY_PERCENT", "2"),
                ],
            }]
        );

        let events = hooks.update(&battery_state(BatteryState::Unknown, -4.0, true));
        assert_eq!(
            events,
            [BatteryHookEvent {
                kind: HookKind::BatteryPercentageChanged,
                env: vec![
                    EnvOverride::new("KAZE_SHELL_BATTERY_STATE", "unknown"),
                    EnvOverride::new("KAZE_SHELL_BATTERY_PERCENT", "0"),
                ],
            }]
        );
        assert!(hooks
            .update(&battery_state(BatteryState::Unknown, f64::INFINITY, true))
            .is_empty());
    }

    #[test]
    fn absent_reset_seeds_the_state_hook_but_not_the_percentage() {
        let mut hooks = BatteryHookState::new();
        hooks.reset(&battery_state(BatteryState::FullyCharged, 100.0, false));
        assert!(hooks
            .update(&battery_state(BatteryState::PendingCharge, 97.0, true))
            .is_empty());
        let events = hooks.update(&battery_state(BatteryState::PendingCharge, 96.0, true));
        assert_eq!(
            events,
            [BatteryHookEvent {
                kind: HookKind::BatteryPercentageChanged,
                env: vec![
                    EnvOverride::new("KAZE_SHELL_BATTERY_STATE", "pending_charge"),
                    EnvOverride::new("KAZE_SHELL_BATTERY_PERCENT", "96"),
                ],
            }]
        );
    }
}
