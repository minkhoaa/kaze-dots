use std::path::PathBuf;

use kaze_auth as _;
use kaze_calendar as _;
use kaze_capture as _;
use kaze_compositors as _;
use kaze_config::config_service::{ConfigPaths, ConfigService};
use kaze_dbus as _;
use kaze_hooks as _;
use kaze_idle as _;
use kaze_ipc as _;
use kaze_launcher as _;
use kaze_net as _;
use kaze_notification as _;
use kaze_pipewire as _;
use kaze_scripting as _;
use kaze_security as _;
use kaze_system as _;
use kaze_theme as _;
use kaze_wayland as _;

pub struct BackendServices {
    pub config: ConfigService,
    pub config_root: PathBuf,
    pub notifications: kaze_notification::NotificationManager,
    pub idle: kaze_idle::idle_manager::IdleManager,
    live: bool,
    services: Vec<&'static str>,
}

impl BackendServices {
    pub fn new_headless(config_root: impl Into<PathBuf>) -> Result<Self, String> {
        Self::build(config_root.into(), false)
    }

    pub fn new_live() -> Result<Self, String> {
        let paths = ConfigPaths::from_environment();
        Self::build(paths.config_dir, true)
    }

    fn build(config_root: PathBuf, live: bool) -> Result<Self, String> {
        let mut paths = if live {
            let mut paths = ConfigPaths::from_environment();
            paths.config_dir = config_root.clone();
            paths
        } else {
            ConfigPaths::new(&config_root, config_root.join("state"))
        };
        if !live {
            paths.system_dirs.clear();
        }
        let config = ConfigService::new(paths).map_err(|error| error.to_string())?;
        let services = vec![
            "config",
            "system",
            "ipc",
            "net",
            "security",
            "hooks",
            "wayland",
            "theme",
            "compositors",
            "dbus",
            "pipewire",
            "auth",
            "idle",
            "launcher",
            "notification",
            "calendar",
            "capture",
            "scripting",
        ];
        Ok(Self {
            config,
            config_root,
            notifications: kaze_notification::NotificationManager::default(),
            idle: kaze_idle::idle_manager::IdleManager::default(),
            live,
            services,
        })
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    pub fn initialized_service_names(&self) -> &[&'static str] {
        &self.services
    }
}

#[cfg(test)]
mod tests {
    use super::BackendServices;

    #[test]
    fn headless_services_initialize_without_live_backends() {
        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create temporary config root: {error}"),
        };
        let services = match BackendServices::new_headless(directory.path()) {
            Ok(services) => services,
            Err(error) => panic!("failed to construct headless services: {error}"),
        };
        assert!(!services.is_live());
        assert_eq!(services.initialized_service_names().len(), 18);
        assert_eq!(services.config.paths().config_dir, directory.path());
    }
}
