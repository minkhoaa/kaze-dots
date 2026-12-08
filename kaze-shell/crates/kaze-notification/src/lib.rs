#![deny(clippy::unwrap_used)]

pub mod notification;
pub mod notification_display_name;
pub mod notification_filter;
pub mod notification_history_store;
pub mod notification_image;
pub mod notification_manager;
pub mod notifications;
pub mod otp;

pub use notification::{
    CloseReason, DndPolicy, Notification, NotificationRequest, Origin, Urgency,
};
pub use notification_manager::NotificationManager;
pub use otp::extract_otp_code;
