use crate::{
    plugin_state_store::PluginStateStore,
    script_arg::{ScriptArg, ScriptCallbackArgs},
    script_io_pool::ScriptIoPool,
    script_runtime_types::{
        ScriptContextMenuRequest, ScriptPatch, ScriptSettings, ScriptSideEffect, ScriptSnapshot,
    },
};
use std::{
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

pub type ScriptSnapshotValues = BTreeMap<String, ScriptArg>;
pub type ScriptCompletion = Arc<dyn Fn(u64, u64, ScriptCallbackArgs, bool) + Send + Sync>;

#[derive(Clone, Default)]
pub struct ScriptApiContext {
    pub state: Arc<PluginStateStore>,
    pub io: Option<ScriptIoPool>,
    pub allow_processes: bool,
    pub allow_environment: bool,
    values: Arc<RwLock<ScriptSnapshotValues>>,
}

impl ScriptApiContext {
    pub fn set_values(&self, values: ScriptSnapshotValues) {
        *self
            .values
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = values;
    }
    pub fn snapshot(&self) -> ScriptSnapshotValues {
        self.values
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[derive(Default)]
pub(crate) struct Invocation {
    pub settings: ScriptSettings,
    pub snapshot: ScriptSnapshot,
    pub values: ScriptSnapshotValues,
    pub patch: ScriptPatch,
    pub effects: Vec<ScriptSideEffect>,
    pub context_menu: Option<ScriptContextMenuRequest>,
    pub added_callbacks: Vec<u64>,
    pub added_process_streams: Vec<u64>,
    pub added_state_watchers: Vec<u64>,
    pub stopped_http_lines: Vec<u64>,
}
