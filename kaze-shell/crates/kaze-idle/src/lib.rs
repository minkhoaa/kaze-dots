#![deny(clippy::unwrap_used)]

pub mod idle_grace_overlay;
pub mod idle_inhibitor;
pub mod idle_manager;
pub mod idle_session;
pub mod plugin_idle_watches;
pub mod wayland_idle;
pub mod wayland_overlay;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Notification {
    Heartbeat(u64),
    Behavior {
        index: usize,
        generation: u64,
    },
    Plugin {
        host: u64,
        watch: i32,
        generation: u64,
    },
}

pub trait IdleNotifier {
    fn arm(&mut self, notification: Notification, timeout_ms: u32, input_only: bool) -> bool;
    fn disarm(&mut self, notification: Notification);
}
