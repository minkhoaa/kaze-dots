use crate::script_arg::ScriptArg;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

const MAX_KEYS_PER_PLUGIN: usize = 1024;
const MAX_KEY_BYTES: usize = 256;
const MAX_WATCHERS_PER_PLUGIN: usize = 256;

type Watcher = Arc<dyn Fn(Arc<ScriptArg>) + Send + Sync>;

#[derive(Default)]
struct PluginState {
    values: HashMap<String, Arc<ScriptArg>>,
    watchers: HashMap<String, Vec<(u64, u64, Watcher)>>,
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
        let _ = self.try_set(plugin, key, value);
    }

    pub fn try_set(&self, plugin: &str, key: &str, value: ScriptArg) -> Result<(), &'static str> {
        if key.len() > MAX_KEY_BYTES {
            return Err("plugin state key too long");
        }
        let value = Arc::new(value);
        let callbacks = {
            let mut plugins = self.lock();
            let state = plugins.entry(plugin.to_owned()).or_default();
            if !state.values.contains_key(key) && state.values.len() >= MAX_KEYS_PER_PLUGIN {
                return Err("plugin state key limit exceeded");
            }
            state.values.insert(key.to_owned(), Arc::clone(&value));
            state.watchers.get(key).cloned().unwrap_or_default()
        };
        for (_, _, callback) in callbacks {
            callback(Arc::clone(&value));
        }
        Ok(())
    }

    pub fn get(&self, plugin: &str, key: &str) -> Option<Arc<ScriptArg>> {
        self.lock().get(plugin)?.values.get(key).cloned()
    }

    pub fn watch(&self, plugin: &str, key: &str, token: u64, callback: Watcher) {
        let _ = self.try_watch_with_id(plugin, key, token, 0, callback);
    }

    pub fn try_watch_with_id(
        &self,
        plugin: &str,
        key: &str,
        token: u64,
        watcher_id: u64,
        callback: Watcher,
    ) -> Result<(), &'static str> {
        if key.len() > MAX_KEY_BYTES {
            return Err("plugin state key too long");
        }
        let mut plugins = self.lock();
        let state = plugins.entry(plugin.to_owned()).or_default();
        let total_watchers: usize = state.watchers.values().map(Vec::len).sum();
        if total_watchers >= MAX_WATCHERS_PER_PLUGIN {
            return Err("plugin state watcher limit exceeded");
        }
        state
            .watchers
            .entry(key.to_owned())
            .or_default()
            .push((token, watcher_id, callback));
        Ok(())
    }

    pub fn remove_watcher(&self, token: u64, watcher_id: u64) {
        for state in self.lock().values_mut() {
            state.watchers.retain(|_, callbacks| {
                callbacks.retain(|(id, wid, _)| *id != token || *wid != watcher_id);
                !callbacks.is_empty()
            });
        }
    }

    pub fn remove_watchers(&self, token: u64) {
        for state in self.lock().values_mut() {
            state.watchers.retain(|_, callbacks| {
                callbacks.retain(|(id, _, _)| *id != token);
                !callbacks.is_empty()
            });
        }
    }

    pub fn clear(&self, plugin: &str) {
        self.lock().remove(plugin);
    }
}
