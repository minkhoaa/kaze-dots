use std::collections::BTreeMap;

use bitflags::bitflags;

bitflags! {
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Changes: u16 {
        const WORKSPACES = 1;
        const WINDOWS = 2;
        const OUTPUTS = 4;
        const KEYBOARD = 8;
        const OVERVIEW = 16;
        const AUDIO = 32;
        const CONNECTION = 64;
        const MAPPING = 128;
    }
}

type Listener = (Changes, Box<dyn FnMut(Changes)>);

#[derive(Default)]
pub struct Subscriptions {
    next: u64,
    listeners: BTreeMap<u64, Listener>,
}

impl Subscriptions {
    pub fn subscribe(&mut self, interest: Changes, callback: impl FnMut(Changes) + 'static) -> u64 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        self.listeners.insert(id, (interest, Box::new(callback)));
        id
    }

    pub fn unsubscribe(&mut self, id: u64) -> bool {
        self.listeners.remove(&id).is_some()
    }

    pub fn notify(&mut self, changes: Changes) {
        for (interest, callback) in self.listeners.values_mut() {
            let matched = *interest & changes;
            if !matched.is_empty() {
                callback(matched);
            }
        }
    }
}
