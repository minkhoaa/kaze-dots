use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompositorKind {
    Hyprland,
    Niri,
    Sway,
    Scroll,
    Labwc,
    Mango,
    Dwl,
    Umbriel,
    #[default]
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct CompositorCapabilities {
    pub workspaces: bool,
    pub toplevels: bool,
    pub window_focus: bool,
    pub window_close: bool,
    pub window_minimize: bool,
    pub window_fullscreen: bool,
    pub window_float: bool,
    pub window_pin: bool,
    pub window_preview: bool,
    pub session_exit: bool,
    pub dynamic_layout_rules: bool,
    pub overview_events: bool,
    pub output_management: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmAction {
    Workspace(i32),
    CycleWorkspace { output: String, forward: bool },
    Focus(String),
    Close(String),
    Minimize(String),
    Fullscreen,
    Floating,
    Pin,
    Exit,
}
