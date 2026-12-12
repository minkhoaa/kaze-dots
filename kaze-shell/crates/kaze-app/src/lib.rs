#![deny(clippy::unwrap_used)]

pub mod application;
pub mod application_events;
pub mod application_ipc;
pub mod application_plugins;
pub mod application_poll_sources;
pub mod application_services;
pub mod application_ui;
pub mod build_info;
pub mod cli_dispatch;
pub mod clipboard_archive;
pub mod deferred_call_poll_source;
pub mod greeter_runtime;
pub mod live_backends;
pub mod live_compositor;
pub mod live_features;
pub mod live_media_net;
pub mod live_runtime;
pub mod live_services;
pub mod live_session;
pub mod main_loop;
pub mod motion;
pub mod parity_bridge;
pub mod shell_gui;
pub mod shell_identity;
pub mod shell_library;
pub mod single_instance_lock;
pub mod timer_poll_source;

pub use application::Application;
pub use main_loop::MainLoop;
pub use single_instance_lock::SingleInstanceLock;
