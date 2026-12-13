#![deny(clippy::unwrap_used)]

pub mod atomic_file;
pub mod cli;
pub mod color_spec;
pub mod config_credentials;
pub mod config_export;
pub mod config_limits;
pub mod config_merge;
pub mod config_migrations;
pub mod config_origins;
pub mod config_overrides;
pub mod config_poll_source;
pub mod config_service;
pub mod config_types;
pub mod config_validate;
pub mod schema;
pub mod state_store;
pub mod toml_util;
pub mod widget_config;
pub mod widget_setting_value;

pub use config_merge::expand_config_path;
pub use config_service::{ConfigPaths, ConfigService};
pub use config_types::Config;
