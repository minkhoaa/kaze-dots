use crate::{IdleNotifier, Notification};
use std::collections::BTreeMap;

struct Watch {
    timeout_ms: u32,
    ignore_inhibitors: bool,
    notification: Option<Notification>,
    idle: bool,
    suppressed: bool,
    delivery: Box<dyn FnMut(bool)>,
}

#[derive(Default)]
pub struct PluginIdleWatches {
    watches: BTreeMap<(u64, i32), Watch>,
    generation: u64,
    inhibited: bool,
    sleeping: bool,
}

impl PluginIdleWatches {
    fn arm(&mut self, key: (u64, i32), notifier: &mut impl IdleNotifier) {
        let Some(watch) = self.watches.get_mut(&key) else {
            return;
        };
        if let Some(old) = watch.notification.take() {
            notifier.disarm(old);
        }
        watch.suppressed = false;
        if self.sleeping {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let token = Notification::Plugin {
            host: key.0,
            watch: key.1,
            generation: self.generation,
        };
        if (watch.ignore_inhibitors && notifier.arm(token, watch.timeout_ms, true))
            || notifier.arm(token, watch.timeout_ms, false)
        {
            watch.notification = Some(token);
        }
    }

    pub fn watch(
        &mut self,
        key: (u64, i32),
        timeout_ms: u32,
        ignore_inhibitors: bool,
        delivery: impl FnMut(bool) + 'static,
        notifier: &mut impl IdleNotifier,
    ) {
        self.unwatch(key, notifier);
        self.watches.insert(
            key,
            Watch {
                timeout_ms,
                ignore_inhibitors,
                notification: None,
                idle: false,
                suppressed: false,
                delivery: Box::new(delivery),
            },
        );
        self.arm(key, notifier);
    }

    pub fn unwatch(&mut self, key: (u64, i32), notifier: &mut impl IdleNotifier) {
        if let Some(watch) = self.watches.remove(&key) {
            if let Some(token) = watch.notification {
                notifier.disarm(token);
            }
        }
    }

    pub fn release(&mut self, owner: u64, notifier: &mut impl IdleNotifier) {
        self.watches.retain(|(host, _), watch| {
            if *host != owner {
                return true;
            }
            if let Some(token) = watch.notification {
                notifier.disarm(token);
            }
            false
        });
    }

    pub fn capabilities_changed(&mut self, notifier: &mut impl IdleNotifier) {
        let keys: Vec<_> = self.watches.keys().copied().collect();
        for key in keys {
            self.arm(key, notifier);
        }
    }

    pub fn prepare_for_sleep(&mut self, sleeping: bool, notifier: &mut impl IdleNotifier) {
        if self.sleeping == sleeping {
            return;
        }
        self.sleeping = sleeping;
        if sleeping {
            for watch in self.watches.values_mut() {
                Self::report(watch, false);
            }
        }
        self.capabilities_changed(notifier);
    }

    pub fn set_inhibited(&mut self, inhibited: bool, notifier: &mut impl IdleNotifier) {
        if self.inhibited == inhibited {
            return;
        }
        self.inhibited = inhibited;
        let mut rearm = vec![];
        for (&key, watch) in &mut self.watches {
            if watch.ignore_inhibitors {
                continue;
            }
            if inhibited && watch.idle {
                watch.suppressed = true;
                Self::report(watch, false);
            } else if !inhibited && watch.suppressed {
                rearm.push(key);
            }
        }
        for key in rearm {
            self.arm(key, notifier);
        }
    }

    pub fn notification(&mut self, notification: Notification, idle: bool) {
        let Notification::Plugin { host, watch, .. } = notification else {
            return;
        };
        let Some(watch) = self.watches.get_mut(&(host, watch)) else {
            return;
        };
        if watch.notification != Some(notification) {
            return;
        }
        watch.suppressed = idle && !watch.ignore_inhibitors && self.inhibited;
        if !watch.suppressed {
            Self::report(watch, idle);
        }
    }

    fn report(watch: &mut Watch, idle: bool) {
        if watch.idle != idle {
            watch.idle = idle;
            (watch.delivery)(idle);
        }
    }
}
