use crate::script_arg::ScriptArg;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

const MAX_KEYS_PER_PLUGIN: usize = 1024;
const MAX_KEY_BYTES: usize = 256;
const MAX_WATCHERS_PER_PLUGIN: usize = 256;
const MAX_BYTES_PER_PLUGIN: usize = 8 * 1024 * 1024;

type Watcher = Arc<dyn Fn(Arc<ScriptArg>) + Send + Sync>;

fn estimate_value_bytes(value: &ScriptArg) -> usize {
    match value {
        ScriptArg::Null | ScriptArg::Bool(_) => 8,
        ScriptArg::Number(_) => 16,
        ScriptArg::String(s) => s.len().saturating_add(16),
        ScriptArg::Array(items) => items.iter().fold(16usize, |acc, item| {
            acc.saturating_add(estimate_value_bytes(item))
        }),
        ScriptArg::Object(map) => map.iter().fold(16usize, |acc, (k, v)| {
            acc.saturating_add(k.len())
                .saturating_add(estimate_value_bytes(v))
                .saturating_add(16)
        }),
    }
}

#[derive(Default)]
struct PluginState {
    values: HashMap<String, Arc<ScriptArg>>,
    value_bytes: HashMap<String, usize>,
    total_bytes: usize,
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
        let entry_bytes = key.len().saturating_add(estimate_value_bytes(&value));
        let value = Arc::new(value);
        let callbacks = {
            let mut plugins = self.lock();
            let state = plugins.entry(plugin.to_owned()).or_default();
            if !state.values.contains_key(key) && state.values.len() >= MAX_KEYS_PER_PLUGIN {
                return Err("plugin state key limit exceeded");
            }
            let prev_bytes = state.value_bytes.get(key).copied().unwrap_or(0);
            let next_total = state
                .total_bytes
                .saturating_sub(prev_bytes)
                .saturating_add(entry_bytes);
            if next_total > MAX_BYTES_PER_PLUGIN {
                return Err("plugin state memory limit exceeded");
            }
            state.total_bytes = next_total;
            state.value_bytes.insert(key.to_owned(), entry_bytes);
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
