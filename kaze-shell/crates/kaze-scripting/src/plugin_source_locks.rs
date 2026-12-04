use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

type LockMap = HashMap<String, Weak<Mutex<()>>>;

pub fn source_lock(name: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<LockMap>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.retain(|_, lock| lock.strong_count() != 0);
    if let Some(lock) = locks.get(name).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(name.to_string(), Arc::downgrade(&lock));
    lock
}
