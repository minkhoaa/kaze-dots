use crate::{CloseReason, Notification};
use serde::{Deserialize, Serialize};

pub const MAX_HISTORY_ENTRIES: usize = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub notification: Notification,
    #[serde(default)]
    pub active: bool,
    #[serde(default = "default_seen")]
    pub seen: bool,
    pub close_reason: Option<CloseReason>,
    #[serde(default)]
    pub event_serial: u64,
}

fn default_seen() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationEvent {
    Added(u32),
    Updated(u32),
    Closed {
        id: u32,
        reason: CloseReason,
    },
    Action {
        id: u32,
        key: String,
        token: String,
        sender: String,
    },
    Reply {
        id: u32,
        text: String,
        token: String,
        sender: String,
    },
    ExternalClose {
        id: u32,
        reason: CloseReason,
        sender: String,
    },
    PlaySound,
    HistoryChanged,
    DndChanged(bool),
}
