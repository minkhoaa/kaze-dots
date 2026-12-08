use crate::{
    plugin_layer_config::PluginLayerCommand,
    script_arg::{ScriptArg, ScriptArgs, ScriptCallbackArgs},
    ui::ui_tree::UiTreeNode,
};
use kaze_config::widget_setting_value::WidgetSettings;
use std::{path::PathBuf, time::Duration};

pub type ScriptSettings = WidgetSettings;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptPointerContext {
    pub x: f32,
    pub y: f32,
    pub serial: u32,
    pub time: u32,
    pub surface_generation: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptSnapshot {
    pub is_vertical: bool,
    pub output_name: String,
    pub bar_name: String,
    pub focused_output_name: String,
    pub pointer_context: Option<ScriptPointerContext>,
    pub activation_token: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptColorPatch {
    pub role: String,
    pub mode: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptImagePatch {
    pub path: String,
    pub watch: bool,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptTooltipPatch {
    pub clear: bool,
    pub text: String,
    pub rows: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptLauncherResult {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub glyph: String,
    pub icon: String,
    pub badge: String,
    pub category: String,
    pub presentation: String,
    pub query: Option<String>,
    pub score: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptLauncherResultSet {
    pub query: String,
    pub results: Vec<ScriptLauncherResult>,
}

macro_rules! script_patch {
    ($($field:ident: $ty:ty),+ $(,)?) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct ScriptPatch { $(pub $field: Option<$ty>),+ }
        impl ScriptPatch {
            pub fn is_empty(&self) -> bool { $(self.$field.is_none())&&+ }
            pub fn merge(&mut self, other: Self) { $(if other.$field.is_some() { self.$field = other.$field; })+ }
        }
    };
}

script_patch! {
    text: String, glyph: String, image: ScriptImagePatch, tooltip: ScriptTooltipPatch,
    font_family: String, font_baseline: String, text_color: ScriptColorPatch, glyph_color: ScriptColorPatch,
    visible: bool, update_interval_ms: u32, label: String, icon_on: String, icon_off: String,
    active: bool, enabled: bool, launcher_results: ScriptLauncherResultSet, launcher_query: String,
    ui_tree: UiTreeNode, wants_second_ticks: bool, needs_frame_tick: bool, request_close: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptSideEffect {
    Log(String),
    Notify {
        error: bool,
        title: String,
        body: String,
        options: Option<ScriptArg>,
    },
    CopyToClipboard {
        text: String,
        mime_type: String,
    },
    Layer {
        id: String,
        command: PluginLayerCommand,
    },
    HostRequest {
        method: &'static str,
        args: ScriptArgs,
        callback: Option<u64>,
    },
    HttpStream {
        request: ScriptArg,
        on_line: u64,
        on_close: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptContextMenuRequest {
    pub items: ScriptArg,
    pub on_activate: String,
    pub context: Option<ScriptArg>,
    pub max_visible: usize,
    pub pointer: ScriptPointerContext,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScriptExitReason {
    #[default]
    Reload,
    Disable,
    Uninstall,
    Shutdown,
}

impl ScriptExitReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reload => "reload",
            Self::Disable => "disable",
            Self::Uninstall => "uninstall",
            Self::Shutdown => "shutdown",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScriptCallOptions {
    pub coalesce: bool,
    pub droppable: bool,
    pub coalesce_key: String,
}

#[derive(Debug)]
pub enum ScriptEventKind {
    Load {
        source: String,
        chunk_name: String,
        settings: ScriptSettings,
    },
    Call {
        function: String,
        args: ScriptArgs,
    },
    Callback {
        host_id: u64,
        key: u64,
        args: ScriptCallbackArgs,
        once: bool,
    },
    SettingsChanged(ScriptSettings),
    Stop {
        reason: ScriptExitReason,
        signal: i32,
    },
}

#[derive(Debug)]
pub struct ScriptEvent {
    pub generation: u64,
    pub kind: ScriptEventKind,
    pub snapshot: ScriptSnapshot,
    pub budget: Duration,
    pub options: ScriptCallOptions,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptResult {
    pub generation: u64,
    pub host_id: u64,
    pub patch: ScriptPatch,
    pub side_effects: Vec<ScriptSideEffect>,
    pub context_menu: Option<ScriptContextMenuRequest>,
    pub timed_out: bool,
    pub has_on_ipc: Option<bool>,
    pub has_update: Option<bool>,
    pub module_paths: Option<Vec<PathBuf>>,
    pub unhealthy: bool,
    pub callback_name: String,
    pub error: Option<String>,
}

impl ScriptResult {
    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}
