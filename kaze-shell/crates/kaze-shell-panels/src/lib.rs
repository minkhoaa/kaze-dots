#![deny(clippy::unwrap_used)]

pub mod calendar_panel;
pub mod clipboard_panel;
pub mod control_center;
pub mod desktop;
pub mod greeter;
pub mod launcher_panel;
pub mod notification_toast;
pub mod osd;
pub mod overview;
pub mod panel_manager;
pub mod parity_extras;
pub mod parity_panels;
pub mod switcher;
pub mod wallpaper_panel;
pub mod wallpaper_scan;

pub use panel_manager::{PanelId, PanelManager};
