#![deny(clippy::unwrap_used)]

pub mod battery_hook_state;
pub mod hook_manager;

pub use battery_hook_state::{BatteryHookEvent, BatteryHookState, BatteryState, UPowerState};
pub use hook_manager::{
    hook_kind_key, CommandRunner, EnvOverride, FnCommandRunner, HookKind, HookManager, HooksConfig,
};
