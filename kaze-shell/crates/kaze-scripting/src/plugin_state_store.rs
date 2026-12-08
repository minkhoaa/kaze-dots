use crate::script_arg::ScriptArg;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

type Watcher = Arc<dyn Fn(Arc<ScriptArg>) + Send + Sync>;

#[derive(Default)]
struct PluginState {
    values: HashMap<String, Arc<ScriptArg>>,
    watchers: HashMap<String, Vec<(u64, Watcher)>>,
}

#[derive(Default)]
pub struct PluginStateStore {
    plugins: Mutex<HashMap<String, PluginState>>,
}

impl PluginStateStore {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, PluginState>> {
        self.plugins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set(&self, plugin: &str, key: &str, value: ScriptArg) {
        let value = Arc::new(value);
        let callbacks = {
            let mut plugins = self.lock();
            let state = plugins.entry(plugin.to_owned()).or_default();
            state.values.insert(key.to_owned(), Arc::clone(&value));
            state.watchers.get(key).cloned().unwrap_or_default()
        };
        for (_, callback) in callbacks {
            callback(Arc::clone(&value));
        }
    }
    pub fn get(&self, plugin: &str, key: &str) -> Option<Arc<ScriptArg>> {
        self.lock().get(plugin)?.values.get(key).cloned()
    }
    pub fn watch(&self, plugin: &str, key: &str, token: u64, callback: Watcher) {
        self.lock()
            .entry(plugin.to_owned())
            .or_default()
            .watchers
            .entry(key.to_owned())
            .or_default()
            .push((token, callback));
    }
    pub fn remove_watchers(&self, token: u64) {
        for state in self.lock().values_mut() {
            state.watchers.retain(|_, callbacks| {
                callbacks.retain(|(id, _)| *id != token);
                !callbacks.is_empty()
            });
        }
    }
    pub fn clear(&self, plugin: &str) {
        self.lock().remove(plugin);
    }
}
