use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId(u64);

type Callback<T> = Arc<dyn Fn(&T) + Send + Sync>;

struct State<T> {
    value: T,
    slots: BTreeMap<SlotId, Callback<T>>,
}

pub struct Signal<T> {
    state: Arc<Mutex<State<T>>>,
}

impl<T: Clone + Send + 'static> Signal<T> {
    pub fn new(value: T) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                value,
                slots: BTreeMap::new(),
            })),
        }
    }
    pub fn get(&self) -> T {
        self.state
            .lock()
            .map(|state| state.value.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().value.clone())
    }
    pub fn set(&self, value: T) {
        let slots = if let Ok(mut state) = self.state.lock() {
            state.value = value.clone();
            state.slots.values().cloned().collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        for slot in slots {
            slot(&value);
        }
    }
    pub fn subscribe(&self, slot: impl Fn(&T) + Send + Sync + 'static) -> SlotId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = SlotId(NEXT.fetch_add(1, Ordering::Relaxed));
        if let Ok(mut state) = self.state.lock() {
            state.slots.insert(id, Arc::new(slot));
        }
        id
    }
    pub fn unsubscribe(&self, id: SlotId) -> bool {
        self.state
            .lock()
            .map(|mut state| state.slots.remove(&id).is_some())
            .unwrap_or(false)
    }
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}
