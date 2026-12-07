use std::fmt;

use kaze_core::core::log::Logger;
use serde::{Deserialize, Serialize};

const LOG: Logger<'static> = Logger::new("hooks");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum HookKind {
    Started = 0,
    WallpaperChanged = 1,
    ColorsChanged = 2,
    ThemeModeChanged = 3,
    SessionLocked = 4,
    SessionUnlocked = 5,
    LoggingOut = 6,
    Rebooting = 7,
    ShuttingDown = 8,
    WifiEnabled = 9,
    WifiDisabled = 10,
    BluetoothEnabled = 11,
    BluetoothDisabled = 12,
    BatteryCharging = 13,
    BatteryDischarging = 14,
    BatteryPlugged = 15,
    BatteryPercentageChanged = 16,
    PowerProfileChanged = 17,
    OnDndChange = 18,
    OnLayoutChange = 19,
    #[default]
    #[serde(skip)]
    Count,
}

impl HookKind {
    pub const COUNT: usize = Self::Count as usize;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Started,
        Self::WallpaperChanged,
        Self::ColorsChanged,
        Self::ThemeModeChanged,
        Self::SessionLocked,
        Self::SessionUnlocked,
        Self::LoggingOut,
        Self::Rebooting,
        Self::ShuttingDown,
        Self::WifiEnabled,
        Self::WifiDisabled,
        Self::BluetoothEnabled,
        Self::BluetoothDisabled,
        Self::BatteryCharging,
        Self::BatteryDischarging,
        Self::BatteryPlugged,
        Self::BatteryPercentageChanged,
        Self::PowerProfileChanged,
        Self::OnDndChange,
        Self::OnLayoutChange,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::WallpaperChanged => "wallpaper_changed",
            Self::ColorsChanged => "colors_changed",
            Self::ThemeModeChanged => "theme_mode_changed",
            Self::SessionLocked => "session_locked",
            Self::SessionUnlocked => "session_unlocked",
            Self::LoggingOut => "logging_out",
            Self::Rebooting => "rebooting",
            Self::ShuttingDown => "shutting_down",
            Self::WifiEnabled => "wifi_enabled",
            Self::WifiDisabled => "wifi_disabled",
            Self::BluetoothEnabled => "bluetooth_enabled",
            Self::BluetoothDisabled => "bluetooth_disabled",
            Self::BatteryCharging => "battery_charging",
            Self::BatteryDischarging => "battery_discharging",
            Self::BatteryPlugged => "battery_plugged",
            Self::BatteryPercentageChanged => "battery_percentage_changed",
            Self::PowerProfileChanged => "power_profile_changed",
            Self::OnDndChange => "on_dnd_change",
            Self::OnLayoutChange => "on_layout_change",
            Self::Count => "unknown",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "dnd_changed" => Some(Self::OnDndChange),
            "layout_changed" => Some(Self::OnLayoutChange),
            _ => Self::ALL.into_iter().find(|kind| kind.key() == key),
        }
    }
}

impl fmt::Display for HookKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

pub const fn hook_kind_key(kind: HookKind) -> &'static str {
    kind.key()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvOverride {
    pub name: String,
    pub value: String,
}

impl EnvOverride {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HooksConfig {
    pub commands: [Vec<String>; HookKind::COUNT],
}

impl Default for HooksConfig {
    fn default() -> Self {
        Self {
            commands: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl HooksConfig {
    pub fn commands_for(&self, kind: HookKind) -> &[String] {
        self.commands.get(kind.index()).map_or(&[], Vec::as_slice)
    }

    pub fn commands_for_mut(&mut self, kind: HookKind) -> Option<&mut Vec<String>> {
        self.commands.get_mut(kind.index())
    }

    pub fn set_commands(&mut self, kind: HookKind, commands: Vec<String>) {
        if let Some(slot) = self.commands_for_mut(kind) {
            *slot = commands;
        }
    }

    pub fn add_command(&mut self, kind: HookKind, command: impl Into<String>) {
        if let Some(slot) = self.commands_for_mut(kind) {
            slot.push(command.into());
        }
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, command: &str, env: &[EnvOverride]) -> bool;
}

pub struct FnCommandRunner<F>(pub F);

impl<F> CommandRunner for FnCommandRunner<F>
where
    F: Fn(&str, &[EnvOverride]) -> bool + Send + Sync,
{
    fn run(&self, command: &str, env: &[EnvOverride]) -> bool {
        (self.0)(command, env)
    }
}

pub struct HookManager {
    config: HooksConfig,
    runner: Option<Box<dyn CommandRunner>>,
    blocking_runner: Option<Box<dyn CommandRunner>>,
}

impl Default for HookManager {
    fn default() -> Self {
        Self::new()
    }
}

impl HookManager {
    pub fn new() -> Self {
        Self {
            config: HooksConfig::default(),
            runner: None,
            blocking_runner: None,
        }
    }

    pub fn set_command_runner<R: CommandRunner + 'static>(&mut self, runner: R) {
        self.runner = Some(Box::new(runner));
    }

    pub fn set_command_runner_fn<F>(&mut self, runner: F)
    where
        F: Fn(&str, &[EnvOverride]) -> bool + Send + Sync + 'static,
    {
        self.set_command_runner(FnCommandRunner(runner));
    }

    pub fn clear_command_runner(&mut self) {
        self.runner = None;
    }

    pub fn set_blocking_command_runner<R: CommandRunner + 'static>(&mut self, runner: R) {
        self.blocking_runner = Some(Box::new(runner));
    }

    pub fn set_blocking_command_runner_fn<F>(&mut self, runner: F)
    where
        F: Fn(&str, &[EnvOverride]) -> bool + Send + Sync + 'static,
    {
        self.set_blocking_command_runner(FnCommandRunner(runner));
    }

    pub fn clear_blocking_command_runner(&mut self) {
        self.blocking_runner = None;
    }

    pub fn reload(&mut self, config: HooksConfig) {
        self.config = config;
    }

    pub fn config(&self) -> &HooksConfig {
        &self.config
    }

    pub fn fire(&self, kind: HookKind) {
        self.fire_with_env(kind, &[]);
    }

    pub fn fire_blocking(&self, kind: HookKind) -> bool {
        let runner = self.blocking_runner.as_deref().or(self.runner.as_deref());
        self.fire_with_runner(kind, runner, &[])
    }

    pub fn fire_with_env(&self, kind: HookKind, env: &[EnvOverride]) {
        let _ = self.fire_with_runner(kind, self.runner.as_deref(), env);
    }

    pub fn fire_pairs(&self, kind: HookKind, env: &[(&str, String)]) {
        let overrides: Vec<EnvOverride> = env
            .iter()
            .map(|(name, value)| EnvOverride::new(*name, value.clone()))
            .collect();
        self.fire_with_env(kind, &overrides);
    }

    fn fire_with_runner(
        &self,
        kind: HookKind,
        runner: Option<&dyn CommandRunner>,
        env: &[EnvOverride],
    ) -> bool {
        let Some(runner) = runner else {
            return false;
        };
        if kind == HookKind::Count {
            return false;
        }
        let cmds = self.config.commands_for(kind);
        if cmds.is_empty() {
            return true;
        }
        let name = hook_kind_key(kind);
        LOG.debug(format_args!(
            "hook '{name}' running {} command(s)",
            cmds.len()
        ));
        let mut ok = true;
        for cmd in cmds {
            if !runner.run(cmd, env) {
                LOG.warn(format_args!("hook '{name}' command failed: {cmd}"));
                ok = false;
            }
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn fires_hook_with_env_overrides() {
        let mut hooks = HookManager::new();
        let mut config = HooksConfig::default();
        config.set_commands(
            HookKind::WallpaperChanged,
            vec!["record-wallpaper-hook".to_owned()],
        );
        hooks.reload(config);

        let captured_commands = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured_env = Arc::new(Mutex::new(Vec::<EnvOverride>::new()));
        let cmds_ref = Arc::clone(&captured_commands);
        let env_ref = Arc::clone(&captured_env);

        hooks.set_command_runner_fn(move |command, env| {
            cmds_ref
                .lock()
                .expect("commands lock")
                .push(command.to_owned());
            *env_ref.lock().expect("env lock") = env.to_vec();
            true
        });

        hooks.fire_pairs(
            HookKind::WallpaperChanged,
            &[
                (
                    "KAZE_SHELL_WALLPAPER_PATH",
                    "/tmp/kaze-shell test/wallpaper.png".to_owned(),
                ),
                ("KAZE_SHELL_WALLPAPER_CONNECTOR", "DP-1".to_owned()),
            ],
        );

        let commands = captured_commands.lock().expect("commands lock");
        assert_eq!(commands.as_slice(), ["record-wallpaper-hook"]);
        let env = captured_env.lock().expect("env lock");
        assert_eq!(
            env.as_slice(),
            [
                EnvOverride::new(
                    "KAZE_SHELL_WALLPAPER_PATH",
                    "/tmp/kaze-shell test/wallpaper.png"
                ),
                EnvOverride::new("KAZE_SHELL_WALLPAPER_CONNECTOR", "DP-1"),
            ]
        );
    }

    #[test]
    fn blocking_runner_falls_back_to_default_and_reports_failures() {
        let mut hooks = HookManager::new();
        let mut config = HooksConfig::default();
        config.set_commands(
            HookKind::LoggingOut,
            vec!["step1".to_owned(), "step2".to_owned()],
        );
        hooks.reload(config);

        assert!(!hooks.fire_blocking(HookKind::LoggingOut));

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_ref = Arc::clone(&seen);
        hooks.set_command_runner_fn(move |cmd, _| {
            seen_ref.lock().expect("seen lock").push(cmd.to_owned());
            cmd != "step1"
        });
        assert!(!hooks.fire_blocking(HookKind::LoggingOut));
        assert_eq!(
            seen.lock().expect("seen lock").as_slice(),
            ["step1", "step2"]
        );

        let blocking_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let blocking_ref = Arc::clone(&blocking_seen);
        hooks.set_blocking_command_runner_fn(move |cmd, _| {
            blocking_ref
                .lock()
                .expect("blocking lock")
                .push(cmd.to_owned());
            true
        });
        assert!(hooks.fire_blocking(HookKind::LoggingOut));
        assert_eq!(
            blocking_seen.lock().expect("blocking lock").as_slice(),
            ["step1", "step2"]
        );
        assert!(hooks.fire_blocking(HookKind::Started));
        hooks.clear_blocking_command_runner();
        assert!(!hooks.fire_blocking(HookKind::LoggingOut));
        assert_eq!(
            seen.lock().expect("seen lock").as_slice(),
            ["step1", "step2", "step1", "step2"]
        );
        hooks.clear_command_runner();
        assert!(!hooks.fire_blocking(HookKind::Started));
    }

    #[test]
    fn reload_replaces_commands_and_repeated_fires_forward_raw_input() {
        let mut hooks = HookManager::new();
        let mut config = HooksConfig::default();
        let kind = HookKind::BatteryPercentageChanged;
        config.add_command(kind, "old-command");
        config.add_command(HookKind::Started, "old-startup-command");
        hooks.reload(config);

        let calls = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&calls);
        hooks.set_command_runner_fn(move |command, env| {
            captured
                .lock()
                .expect("calls lock")
                .push((command.to_owned(), env.to_vec()));
            true
        });

        let raw_command = "notify '${KAZE_SHELL_BATTERY_PERCENT}'";
        let mut config = HooksConfig::default();
        config.add_command(kind, raw_command);
        hooks.reload(config);

        let env = [EnvOverride::new("KAZE_SHELL_BATTERY_PERCENT", "80")];
        hooks.fire(HookKind::Started);
        hooks.fire_with_env(kind, &env);
        hooks.fire_with_env(kind, &env);
        assert_eq!(
            calls.lock().expect("calls lock").as_slice(),
            [
                (raw_command.to_owned(), env.to_vec()),
                (raw_command.to_owned(), env.to_vec()),
            ]
        );
    }

    #[test]
    fn count_is_rejected_even_with_a_runner_installed() {
        let mut hooks = HookManager::new();
        hooks.set_blocking_command_runner_fn(|_, _| panic!("sentinel must not run"));
        assert!(!hooks.fire_blocking(HookKind::Count));
        assert_eq!(HookKind::Count.key(), "unknown");
        assert_eq!(HookKind::from_key("unknown"), None);
    }

    #[test]
    fn hook_kind_keys_round_trip() {
        for kind in HookKind::ALL {
            assert_eq!(HookKind::from_key(kind.key()), Some(kind));
            assert_eq!(hook_kind_key(kind), kind.key());
        }
        assert_eq!(HookKind::from_key("does_not_exist"), None);
    }
}
