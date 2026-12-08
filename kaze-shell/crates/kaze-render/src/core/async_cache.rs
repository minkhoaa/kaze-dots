use crate::core::Texture;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread;

#[derive(Clone, Debug)]
pub enum TextureState {
    Pending,
    Ready(Texture),
    Failed(String),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TextureKey {
    pub source: String,
    pub revision: u64,
    pub target_w: u32,
    pub target_h: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CacheLimits {
    pub max_entries: usize,
    pub max_bytes: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            max_entries: 48,
            max_bytes: 12 * 1024 * 1024,
        }
    }
}

struct CacheEntry {
    state: TextureState,
    last_used: u64,
}

struct CacheData {
    entries: HashMap<TextureKey, CacheEntry>,
    clock: u64,
    resident_bytes: usize,
    sender: Option<mpsc::Sender<LoadRequest>>,
}

struct CacheInner {
    limits: CacheLimits,
    data: Mutex<CacheData>,
}

struct LoadRequest {
    key: TextureKey,
    loader: Box<dyn FnOnce() -> Result<Texture, String> + Send + 'static>,
}

#[derive(Clone)]
pub struct AsyncTextureCache {
    inner: Arc<CacheInner>,
}

impl Default for AsyncTextureCache {
    fn default() -> Self {
        Self::with_limits(CacheLimits::default())
    }
}

impl AsyncTextureCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limits(limits: CacheLimits) -> Self {
        Self {
            inner: Arc::new(CacheInner {
                limits,
                data: Mutex::new(CacheData {
                    entries: HashMap::new(),
                    clock: 0,
                    resident_bytes: 0,
                    sender: None,
                }),
            }),
        }
    }

    pub fn acquire_or_request<F>(&self, key: TextureKey, loader_fn: F) -> TextureState
    where
        F: FnOnce() -> Result<Texture, String> + Send + 'static,
    {
        let Ok(mut data) = self.inner.data.lock() else {
            return TextureState::Failed("texture cache lock poisoned".to_owned());
        };
        data.clock = data.clock.wrapping_add(1);
        let clock = data.clock;
        if let Some(entry) = data.entries.get_mut(&key) {
            entry.last_used = clock;
            return entry.state.clone();
        }
        data.entries.insert(
            key.clone(),
            CacheEntry {
                state: TextureState::Pending,
                last_used: clock,
            },
        );
        let sender = match data.sender.as_ref() {
            Some(sender) => sender.clone(),
            None => {
                let (sender, receiver) = mpsc::channel::<LoadRequest>();
                let weak = Arc::downgrade(&self.inner);
                let spawned = thread::Builder::new()
                    .name("kaze-texture-loader".to_owned())
                    .spawn(move || worker_loop(weak, receiver));
                if spawned.is_err() {
                    data.entries.remove(&key);
                    return TextureState::Failed("texture worker could not start".to_owned());
                }
                data.sender = Some(sender.clone());
                sender
            }
        };
        if sender
            .send(LoadRequest {
                key: key.clone(),
                loader: Box::new(loader_fn),
            })
            .is_err()
        {
            if let Some(entry) = data.entries.get_mut(&key) {
                entry.state = TextureState::Failed("texture worker stopped".to_owned());
            }
        }
        data.entries.get(&key).map_or(
            TextureState::Failed("texture cache entry missing".to_owned()),
            |entry| entry.state.clone(),
        )
    }

    pub fn insert_prepared(&self, key: TextureKey, texture: Texture) {
        if let Ok(mut data) = self.inner.data.lock() {
            data.clock = data.clock.wrapping_add(1);
            let last_used = data.clock;
            if let Some(previous) = data.entries.remove(&key) {
                data.resident_bytes = data
                    .resident_bytes
                    .saturating_sub(texture_bytes(&previous.state));
            }
            data.resident_bytes = data.resident_bytes.saturating_add(texture.pixels.len());
            data.entries.insert(
                key,
                CacheEntry {
                    state: TextureState::Ready(texture),
                    last_used,
                },
            );
            evict_data(&mut data, self.inner.limits);
        }
    }

    pub fn invalidate_source(&self, source: &str) {
        if let Ok(mut data) = self.inner.data.lock() {
            let keys: Vec<_> = data
                .entries
                .keys()
                .filter(|key| key.source == source)
                .cloned()
                .collect();
            for key in keys {
                if let Some(entry) = data.entries.remove(&key) {
                    data.resident_bytes = data
                        .resident_bytes
                        .saturating_sub(texture_bytes(&entry.state));
                }
            }
        }
    }

    pub fn evict_over_budget(&self) {
        if let Ok(mut data) = self.inner.data.lock() {
            evict_data(&mut data, self.inner.limits);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut data) = self.inner.data.lock() {
            data.entries.clear();
            data.entries.shrink_to_fit();
            data.resident_bytes = 0;
        }
    }

    pub fn has_pending(&self, keys: &[TextureKey]) -> bool {
        self.inner.data.lock().is_ok_and(|data| {
            keys.iter().any(|key| {
                data.entries
                    .get(key)
                    .is_some_and(|entry| matches!(entry.state, TextureState::Pending))
            })
        })
    }

    pub fn pending_count(&self) -> usize {
        self.inner.data.lock().map_or(0, |data| {
            data.entries
                .values()
                .filter(|entry| matches!(entry.state, TextureState::Pending))
                .count()
        })
    }

    pub fn resident_bytes(&self) -> usize {
        self.inner.data.lock().map_or(0, |data| data.resident_bytes)
    }

    #[cfg(test)]
    fn worker_started(&self) -> bool {
        self.inner
            .data
            .lock()
            .is_ok_and(|data| data.sender.is_some())
    }
}

fn worker_loop(inner: Weak<CacheInner>, receiver: mpsc::Receiver<LoadRequest>) {
    while let Ok(request) = receiver.recv() {
        let result = (request.loader)();
        let Some(inner) = inner.upgrade() else {
            break;
        };
        let Ok(mut data) = inner.data.lock() else {
            continue;
        };
        let Some(entry) = data.entries.get_mut(&request.key) else {
            continue;
        };
        if !matches!(entry.state, TextureState::Pending) {
            continue;
        }
        match result {
            Ok(texture) => {
                data.resident_bytes = data.resident_bytes.saturating_add(texture.pixels.len());
                if let Some(entry) = data.entries.get_mut(&request.key) {
                    entry.state = TextureState::Ready(texture);
                }
            }
            Err(error) => {
                if let Some(entry) = data.entries.get_mut(&request.key) {
                    entry.state = TextureState::Failed(error);
                }
            }
        }
        evict_data(&mut data, inner.limits);
    }
}

fn texture_bytes(state: &TextureState) -> usize {
    match state {
        TextureState::Ready(texture) => texture.pixels.len(),
        TextureState::Pending | TextureState::Failed(_) => 0,
    }
}

fn evict_data(data: &mut CacheData, limits: CacheLimits) {
    while data.entries.len() > limits.max_entries || data.resident_bytes > limits.max_bytes {
        let entry_limit_exceeded = data.entries.len() > limits.max_entries;
        let candidate = data
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry_limit_exceeded || !matches!(entry.state, TextureState::Pending)
            })
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone());
        let Some(key) = candidate else {
            break;
        };
        if let Some(entry) = data.entries.remove(&key) {
            data.resident_bytes = data
                .resident_bytes
                .saturating_sub(texture_bytes(&entry.state));
        }
    }
}

#[derive(Clone, Debug)]
pub struct FirstFrameGate {
    pub hold_enabled: bool,
    pub first_frame_committed: bool,
    pub deadline_ms: u64,
    started_at_ms: Option<u64>,
}

impl Default for FirstFrameGate {
    fn default() -> Self {
        Self {
            hold_enabled: true,
            first_frame_committed: false,
            deadline_ms: 50,
            started_at_ms: None,
        }
    }
}

impl FirstFrameGate {
    pub fn new(hold_enabled: bool) -> Self {
        Self {
            hold_enabled,
            ..Self::default()
        }
    }

    pub fn should_hold(&mut self, has_visible_pending: bool, now_ms: u64) -> bool {
        if !self.hold_enabled || self.first_frame_committed || !has_visible_pending {
            return false;
        }
        let started_at = *self.started_at_ms.get_or_insert(now_ms);
        now_ms.saturating_sub(started_at) < self.deadline_ms
    }

    pub fn mark_committed(&mut self) {
        self.first_frame_committed = true;
    }

    pub fn remaining_hold_ms(&self, now_ms: u64) -> Option<u64> {
        if !self.hold_enabled || self.first_frame_committed {
            return None;
        }
        let started_at = self.started_at_ms?;
        let elapsed = now_ms.saturating_sub(started_at);
        (elapsed < self.deadline_ms).then_some(self.deadline_ms - elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::{AsyncTextureCache, CacheLimits, FirstFrameGate, TextureKey};
    use crate::core::Texture;
    use std::thread;
    use std::time::Duration;

    fn key(name: &str) -> TextureKey {
        TextureKey {
            source: name.to_owned(),
            revision: 0,
            target_w: 1,
            target_h: 1,
        }
    }

    fn texture(value: u8) -> Texture {
        Texture {
            width: 1,
            height: 1,
            pixels: std::sync::Arc::new(vec![value; 4]),
        }
    }

    #[test]
    fn least_recently_used_ready_entry_is_evicted() {
        let cache = AsyncTextureCache::with_limits(CacheLimits {
            max_entries: 2,
            max_bytes: 64,
        });
        let a = key("a");
        let b = key("b");
        let c = key("c");
        cache.insert_prepared(a.clone(), texture(1));
        cache.insert_prepared(b.clone(), texture(2));
        assert!(matches!(
            cache.acquire_or_request(a.clone(), || Err("unused".to_owned())),
            super::TextureState::Ready(_)
        ));
        cache.insert_prepared(c, texture(3));
        assert_eq!(cache.resident_bytes(), 8);
        assert!(matches!(
            cache.acquire_or_request(a, || Err("unused".to_owned())),
            super::TextureState::Ready(_)
        ));
        assert!(matches!(
            cache.acquire_or_request(b, || Err("unused".to_owned())),
            super::TextureState::Pending
        ));
        cache.clear();
        assert_eq!(cache.resident_bytes(), 0);
        assert_eq!(cache.pending_count(), 0);
    }

    #[test]
    fn first_frame_gate_holds_for_at_most_fifty_ms_and_can_opt_out() {
        let mut gate = FirstFrameGate::default();
        assert!(gate.should_hold(true, 100));
        assert_eq!(gate.remaining_hold_ms(100), Some(50));
        assert!(gate.should_hold(true, 149));
        assert!(!gate.should_hold(true, 150));
        assert_eq!(gate.remaining_hold_ms(150), None);
        gate.mark_committed();
        assert!(!gate.should_hold(true, 101));

        let mut lockscreen_gate = FirstFrameGate::new(false);
        assert!(!lockscreen_gate.should_hold(true, 100));
        assert_eq!(lockscreen_gate.remaining_hold_ms(100), None);
    }

    #[test]
    fn worker_is_not_started_until_an_async_request() {
        let cache = AsyncTextureCache::new();
        assert!(!cache.worker_started());
        drop(cache);
        let cache = AsyncTextureCache::new();
        let _ = cache.acquire_or_request(key("a"), || Ok(texture(4)));
        for _ in 0..100 {
            if cache.pending_count() == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(cache.worker_started());
    }
}
