#![deny(clippy::unwrap_used)]

pub mod app_provider;
pub mod desktop_launch;
pub mod dmenu_cli;
pub mod dmenu_ipc;
pub mod dmenu_provider;
pub mod dmenu_socket_path;
pub mod dmenu_stdin_provider;
pub mod fuzzy_match;
pub mod launcher_provider;
pub mod math_provider;
pub mod panel_catalog;
pub mod panel_provider;
pub mod plugin_launcher_provider;
pub mod session_provider;
pub mod usage_tracker;
pub mod wallpaper_provider;
pub mod window_provider;

pub use kaze_system::desktop_entry::DesktopEntry;
