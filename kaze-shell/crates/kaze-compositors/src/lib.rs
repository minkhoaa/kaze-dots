#![deny(clippy::unwrap_used)]

pub mod compositor_detect;
pub mod compositor_event_subscriptions;
pub mod compositor_platform;
pub mod compositor_runtime;
pub mod dwl;
pub mod ext_workspace;
pub mod hyprland;
pub mod kde;
pub mod keyboard_backend;
pub mod keyboard_layout_poll_source;
pub mod labwc;
pub mod mango;
pub mod niri;
pub mod output_backend;
pub mod sway;
pub mod umbriel;
pub mod unix_socket;
pub mod wayland_workspaces;
pub mod workspace_alert_service;
pub mod workspace_backend;
pub mod workspace_poll_source;

mod wire;
