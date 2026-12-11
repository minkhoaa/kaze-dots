use crate::notification_image::NotificationImageData;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Urgency {
    Low = 0,
    #[default]
    Normal = 1,
    Critical = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    ClosedByCall = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    External,
    Internal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DndPolicy {
    #[default]
    Respect,
    ShowToast,
    Bypass,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationRequest {
    #[serde(skip)]
    pub replaces_id: u32,
    pub origin: Origin,
    pub dnd_policy: DndPolicy,
    pub transient: bool,
    pub resident: bool,
    pub persist_in_history: bool,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    #[serde(skip)]
    pub sender: String,
    pub timeout: i32,
    pub urgency: Urgency,
    pub actions: Vec<String>,
    pub icon: Option<String>,
    pub icon_is_app_icon: bool,
    pub image_data: Option<NotificationImageData>,
    pub category: Option<String>,
    pub desktop_entry: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notification {
    pub id: u32,
    #[serde(flatten)]
    pub data: NotificationRequest,
    #[serde(skip)]
    pub received_time: Option<Instant>,
    #[serde(skip)]
    pub expiry_time: Option<Instant>,
    pub received_wall_ms: i64,
    pub expiry_wall_ms: i64,
}

impl Notification {
    pub fn has_action(&self, key: &str) -> bool {
        !key.is_empty()
            && self
                .data
                .actions
                .as_chunks::<2>()
                .0
                .iter()
                .any(|pair| pair[0] == key)
    }
}
