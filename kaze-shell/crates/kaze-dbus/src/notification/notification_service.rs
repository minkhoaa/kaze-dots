use super::notification_dbus_host::NotificationDbusHost;
use crate::{get, Properties};
use kaze_core::util::file_utils::read_regular_file_bounded;
use serde::Serialize;
use std::{
    collections::{btree_map::Entry, BTreeMap},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{watch, Mutex},
    task::JoinHandle,
    time::Instant,
};
use zbus::{
    connection::Builder,
    fdo,
    message::Header,
    object_server::SignalEmitter,
    zvariant::{DynamicType, OwnedValue, Structure, Value},
    Connection,
};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.Notifications.Error")]
pub enum Error {
    NotFound(String),
    InvalidAction(String),
    AccessDenied(String),
    LimitsExceeded(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    ClosedByCall = 3,
    Undefined = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    pub width: i32,
    pub height: i32,
    pub row_stride: i32,
    pub has_alpha: bool,
    pub channels: i32,
    pub bytes: Vec<u8>,
}

impl ImageData {
    pub fn from_hints(hints: &Properties) -> Option<Self> {
        ["image-data", "image_data", "icon_data"]
            .into_iter()
            .find_map(|key| {
                let raw = hints.get(key)?.try_clone().ok()?;
                let structure = Structure::try_from(raw).ok()?;
                let (width, height, row_stride, has_alpha, bits, channels, bytes) =
                    <(i32, i32, i32, bool, i32, i32, Vec<u8>)>::try_from(structure).ok()?;
                let row_bytes = width.checked_mul(channels)?;
                if !(1..=4096).contains(&width)
                    || !(1..=4096).contains(&height)
                    || channels != if has_alpha { 4 } else { 3 }
                    || bits != 8
                    || row_stride < row_bytes
                    || bytes.len() > 64 * 1024 * 1024
                {
                    return None;
                }
                let required = row_stride.checked_mul(height - 1)?.checked_add(row_bytes)?;
                if bytes.len() < usize::try_from(required).ok()? {
                    return None;
                }
                Some(Self {
                    width,
                    height,
                    row_stride,
                    has_alpha,
                    channels,
                    bytes,
                })
            })
    }
}

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: u32,
    pub sender: String,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub icon: String,
    pub icon_is_app_icon: bool,
    pub actions: Vec<(String, String)>,
    pub image: Option<Arc<ImageData>>,
    pub image_bytes: Option<Arc<Vec<u8>>>,
    pub urgency: u8,
    pub transient: bool,
    pub resident: bool,
    pub category: String,
    pub desktop_entry: String,
    pub timeout_ms: i32,
    pub deadline: Option<Instant>,
}

const MAX_IMAGE_PATH_BYTES: u64 = 16 * 1024 * 1024;

fn decode_file_uri(raw: &str) -> Option<String> {
    if raw.starts_with('/') {
        return Some(raw.to_owned());
    }
    let rest = raw
        .strip_prefix("file://localhost/")
        .or_else(|| raw.strip_prefix("file:///"))?;
    let mut out = String::with_capacity(rest.len() + 1);
    out.push('/');
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut decoded = Vec::with_capacity(bytes.len());
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                decoded.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let text = String::from_utf8(decoded).ok()?;
    if text.contains('\0') {
        return None;
    }
    out.push_str(&text);
    Some(out)
}

fn snapshot_image_path(raw: &str) -> Option<Vec<u8>> {
    let path_str = decode_file_uri(raw)?;
    let bytes =
        read_regular_file_bounded(Path::new(&path_str), MAX_IMAGE_PATH_BYTES, false).ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

fn truncate(value: &str) -> &str {
    &value[..value.floor_char_boundary(1024)]
}

fn sanitize_body(mut text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    while !text.is_empty() {
        if let Some(tag) = text.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
            let name = tag.0.trim().to_ascii_lowercase();
            if matches!(name.as_str(), "br" | "br/" | "br /") {
                plain.push('\n');
                text = tag.1;
                continue;
            }
            if matches!(
                name.as_str(),
                "b" | "/b" | "i" | "/i" | "u" | "/u" | "/br" | "/a"
            ) || name.starts_with("a href=")
                || name.starts_with("img src=")
            {
                text = tag.1;
                continue;
            }
        }
        if let Some((rest, decoded)) = [
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&amp;", '&'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .into_iter()
        .find_map(|(entity, decoded)| text.strip_prefix(entity).map(|rest| (rest, decoded)))
        {
            plain.push(decoded);
            text = rest;
        } else if let Some(ch) = text.chars().next() {
            plain.push(ch);
            text = &text[ch.len_utf8()..];
        }
    }
    plain
}

impl Notification {
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ingest(
        sender: &str,
        app_name: &str,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[String],
        hints: &Properties,
        timeout_ms: i32,
    ) -> Self {
        let url = ["image_path", "image-path"]
            .into_iter()
            .find_map(|key| get::<&str>(hints, key));
        let image = ImageData::from_hints(hints).map(Arc::new);
        let image_bytes = if image.is_none() {
            url.and_then(snapshot_image_path).map(Arc::new)
        } else {
            None
        };
        Self::ingest_parts(
            sender,
            app_name,
            app_icon,
            summary,
            body,
            actions,
            hints,
            timeout_ms,
            url,
            image,
            image_bytes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn ingest_async(
        sender: &str,
        app_name: &str,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[String],
        hints: &Properties,
        timeout_ms: i32,
    ) -> Self {
        let url = ["image_path", "image-path"]
            .into_iter()
            .find_map(|key| get::<&str>(hints, key));
        let image = ImageData::from_hints(hints).map(Arc::new);
        let image_bytes = if image.is_none() {
            if let Some(raw) = url {
                let raw_owned = raw.to_owned();
                tokio::task::spawn_blocking(move || snapshot_image_path(&raw_owned))
                    .await
                    .ok()
                    .flatten()
                    .map(Arc::new)
            } else {
                None
            }
        } else {
            None
        };
        Self::ingest_parts(
            sender,
            app_name,
            app_icon,
            summary,
            body,
            actions,
            hints,
            timeout_ms,
            url,
            image,
            image_bytes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn ingest_parts(
        sender: &str,
        app_name: &str,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[String],
        hints: &Properties,
        timeout_ms: i32,
        url: Option<&str>,
        image: Option<Arc<ImageData>>,
        image_bytes: Option<Arc<Vec<u8>>>,
    ) -> Self {
        Self {
            id: 0,
            sender: sender.into(),
            app_name: truncate(app_name).into(),
            summary: truncate(summary).into(),
            body: sanitize_body(truncate(body)),
            icon: truncate(url.unwrap_or(app_icon)).into(),
            icon_is_app_icon: url.is_none()
                && image.is_none()
                && !app_icon.is_empty()
                && !app_icon.contains("://"),
            actions: actions
                .as_chunks::<2>()
                .0
                .iter()
                .take(64)
                .filter_map(|pair| {
                    let key = truncate(&pair[0]);
                    let label = truncate(&pair[1]);
                    (!key.is_empty()).then(|| {
                        (
                            key.into(),
                            if label.trim().is_empty() {
                                "Open"
                            } else {
                                label
                            }
                            .into(),
                        )
                    })
                })
                .collect(),
            image,
            image_bytes,
            urgency: get::<u8>(hints, "urgency").filter(|n| *n < 3).unwrap_or(1),
            transient: get(hints, "transient").unwrap_or(false),
            resident: get(hints, "resident").unwrap_or(false),
            category: truncate(get(hints, "category").unwrap_or("")).into(),
            desktop_entry: truncate(get(hints, "desktop-entry").unwrap_or("")).into(),
            timeout_ms: timeout_ms.max(-1),
            deadline: None,
        }
    }

    pub(crate) async fn emit<B: Serialize + DynamicType>(
        &self,
        connection: &Connection,
        signal: &str,
        body: &B,
    ) -> zbus::Result<()> {
        connection
            .emit_signal(Some(self.sender.as_str()), PATH, NAME, signal, body)
            .await
    }
}

#[derive(Default)]
struct State {
    next: u32,
    entries: BTreeMap<u32, Notification>,
}

pub enum ManagedEvent {
    Notify(Box<Notification>, u32, tokio::sync::oneshot::Sender<u32>),
    Close(u32),
}

type Manager = Arc<dyn Fn(ManagedEvent) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct NotificationStore {
    manager: Option<Manager>,
    state: Arc<Mutex<State>>,
    changes: watch::Sender<u64>,
    default_timeout: Duration,
}

impl NotificationStore {
    pub(crate) fn new(default_timeout: Duration) -> Self {
        Self {
            state: Arc::default(),
            manager: None,
            changes: watch::channel(0).0,
            default_timeout,
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn updated(&self) {
        self.changes
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub(crate) async fn put(
        &self,
        mut notification: Notification,
        requested: u32,
        adopt: bool,
    ) -> Result<u32, Error> {
        let timeout = match notification.timeout_ms {
            0 => None,
            n if n > 0 => Some(Duration::from_millis(n.unsigned_abs().into())),
            _ => Some(self.default_timeout),
        };
        notification.deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        let mut state = self.state.lock().await;
        let replacing = requested != 0
            && state
                .entries
                .get(&requested)
                .is_some_and(|item| item.sender == notification.sender);
        if !replacing && state.entries.len() >= 1024 {
            return Err(Error::LimitsExceeded(
                "Active notification limit exceeded".into(),
            ));
        }
        let bytes: usize = state
            .entries
            .values()
            .filter(|item| !replacing || item.id != requested)
            .fold(0usize, |acc, item| {
                acc.saturating_add(item.image.as_ref().map_or(0, |img| img.bytes.len()))
                    .saturating_add(item.image_bytes.as_ref().map_or(0, |b| b.len()))
            });
        if let Some(image) = notification.image.as_ref() {
            if bytes.saturating_add(image.bytes.len()) > 128 * 1024 * 1024 {
                notification.image = None;
            }
        }
        if let Some(file_bytes) = notification.image_bytes.as_ref() {
            if bytes.saturating_add(file_bytes.len()) > 128 * 1024 * 1024 {
                notification.image_bytes = None;
            }
        }
        if let Some(manager) = &self.manager {
            notification.deadline = None;
            let (reply, result) = tokio::sync::oneshot::channel();
            drop(state);
            manager(ManagedEvent::Notify(
                Box::new(notification.clone()),
                if replacing { requested } else { 0 },
                reply,
            ));
            let id = result
                .await
                .map_err(|_| Error::LimitsExceeded("Notification manager unavailable".into()))?;
            let mut state = self.state.lock().await;
            if replacing || !state.entries.contains_key(&id) {
                notification.id = id;
                state.entries.insert(id, notification);
                self.updated();
            }
            return Ok(id);
        }
        if replacing || (adopt && requested != 0) {
            notification.id = requested;
            state.entries.insert(requested, notification);
        } else {
            loop {
                state.next = state.next.wrapping_add(1).max(1);
                let id = state.next;
                if let Entry::Vacant(entry) = state.entries.entry(id) {
                    notification.id = id;
                    entry.insert(notification);
                    self.updated();
                    return Ok(id);
                }
            }
        }
        self.updated();
        Ok(requested)
    }

    pub(crate) async fn all(&self) -> Vec<Notification> {
        self.state.lock().await.entries.values().cloned().collect()
    }

    pub(crate) async fn remove(
        &self,
        id: u32,
        sender: Option<&str>,
    ) -> Result<Notification, Error> {
        let mut state = self.state.lock().await;
        let Entry::Occupied(entry) = state.entries.entry(id) else {
            return Err(Error::NotFound("Unknown notification".into()));
        };
        if sender.is_some_and(|sender| sender != entry.get().sender) {
            return Err(Error::AccessDenied(
                "Notification belongs to another peer".into(),
            ));
        }
        let record = entry.remove();
        if sender.is_some() {
            if let Some(manager) = &self.manager {
                manager(ManagedEvent::Close(id));
            }
        }
        self.updated();
        Ok(record)
    }

    pub(crate) async fn next_deadline(&self) -> Option<Instant> {
        self.state
            .lock()
            .await
            .entries
            .values()
            .filter_map(|item| item.deadline)
            .min()
    }

    pub(crate) async fn take_expired(&self, now: Instant) -> Vec<Notification> {
        let mut state = self.state.lock().await;
        let ids: Vec<_> = state
            .entries
            .values()
            .filter(|item| item.deadline.is_some_and(|deadline| deadline <= now))
            .map(|item| item.id)
            .collect();
        let expired: Vec<_> = ids
            .into_iter()
            .filter_map(|id| state.entries.remove(&id))
            .collect();
        if !expired.is_empty() {
            self.updated();
        }
        expired
    }
}

#[derive(Clone)]
struct Interface(NotificationStore);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: Properties,
        expire_timeout: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<u32, Error> {
        let sender = sender(&header)?;
        let item = Notification::ingest_async(
            sender,
            app_name,
            app_icon,
            summary,
            body,
            &actions,
            &hints,
            expire_timeout,
        )
        .await;
        self.0.put(item, replaces_id, false).await
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(), Error> {
        let item = self.0.remove(id, Some(sender(&header)?)).await?;
        item.emit(
            connection,
            "NotificationClosed",
            &(id, CloseReason::ClosedByCall as u32),
        )
        .await?;
        Ok(())
    }

    async fn invoke_action(
        &self,
        id: u32,
        action_key: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(), Error> {
        invoke(
            &self.0,
            connection,
            id,
            action_key,
            "",
            None,
            Some(sender(&header)?),
        )
        .await
    }

    async fn get_notifications(
        &self,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<Vec<Properties>, Error> {
        let sender = sender(&header)?;
        self.0
            .all()
            .await
            .into_iter()
            .filter(|item| item.sender == sender)
            .map(|item| {
                let actions: Vec<_> = item
                    .actions
                    .into_iter()
                    .flat_map(|(key, label)| [key, label])
                    .collect();
                let strings = [
                    ("app_name", item.app_name),
                    ("summary", item.summary),
                    ("body", item.body),
                    ("icon", item.icon),
                    ("category", item.category),
                    ("desktop_entry", item.desktop_entry),
                ];
                let mut result = Properties::from([
                    ("id".into(), OwnedValue::from(item.id)),
                    ("timeout".into(), OwnedValue::from(item.timeout_ms)),
                    ("urgency".into(), OwnedValue::from(item.urgency)),
                ]);
                for (key, text) in strings {
                    result.insert(key.into(), own(Value::from(text))?);
                }
                result.insert("actions".into(), own(Value::from(actions))?);
                Ok(result)
            })
            .collect()
    }

    fn get_capabilities(&self) -> Vec<&'static str> {
        vec![
            "actions",
            "activation-token",
            "body",
            "inline-reply",
            "persistence",
        ]
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("kaze-shell", "kaze-shell", env!("CARGO_PKG_VERSION"), "1.2")
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn activation_token(
        emitter: &SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn notification_replied(
        emitter: &SignalEmitter<'_>,
        id: u32,
        text: &str,
    ) -> zbus::Result<()>;
}

fn own(value: Value<'_>) -> Result<OwnedValue, Error> {
    OwnedValue::try_from(value).map_err(|error| Error::Bus(error.into()))
}

pub(crate) fn sender<'a>(header: &'a Header<'_>) -> Result<&'a str, Error> {
    header
        .sender()
        .map(|name| name.as_str())
        .ok_or_else(|| Error::AccessDenied("Missing sender".into()))
}

async fn invoke(
    store: &NotificationStore,
    connection: &Connection,
    id: u32,
    action: &str,
    token: &str,
    reply: Option<&str>,
    sender: Option<&str>,
) -> Result<(), Error> {
    let dest = {
        let state = store.state.lock().await;
        let item = state
            .entries
            .get(&id)
            .ok_or_else(|| Error::NotFound("Unknown notification".into()))?;
        if sender.is_some_and(|name| name != item.sender) {
            return Err(Error::AccessDenied(
                "Notification belongs to another peer".into(),
            ));
        }
        if !item.actions.iter().any(|(key, _)| key == action)
            || (action == "inline-reply" && reply.is_none_or(str::is_empty))
        {
            return Err(Error::InvalidAction("Action is unavailable".into()));
        }
        item.sender.clone()
    };
    if !token.is_empty() {
        connection
            .emit_signal(
                Some(dest.as_str()),
                PATH,
                NAME,
                "ActivationToken",
                &(id, token),
            )
            .await?;
    }
    match reply {
        Some(text) => {
            connection
                .emit_signal(
                    Some(dest.as_str()),
                    PATH,
                    NAME,
                    "NotificationReplied",
                    &(id, text),
                )
                .await?
        }
        None => {
            connection
                .emit_signal(
                    Some(dest.as_str()),
                    PATH,
                    NAME,
                    "ActionInvoked",
                    &(id, action),
                )
                .await?
        }
    }
    Ok(())
}

pub struct NotificationService {
    connection: Connection,
    store: NotificationStore,
    expiration: Option<JoinHandle<()>>,
}

impl NotificationService {
    pub async fn start(builder: Builder<'_>, timeout: Duration) -> zbus::Result<Self> {
        Self::start_with_replacement(builder, timeout, false).await
    }

    pub async fn start_on(connection: Connection, timeout: Duration) -> zbus::Result<Self> {
        Self::start_on_with_replacement(connection, timeout, false).await
    }

    pub async fn start_on_with_replacement(
        connection: Connection,
        timeout: Duration,
        replace_existing: bool,
    ) -> zbus::Result<Self> {
        Self::register(
            connection,
            NotificationStore::new(timeout),
            replace_existing,
        )
        .await
    }

    pub async fn start_managed(
        connection: Connection,
        manager: impl Fn(ManagedEvent) + Send + Sync + 'static,
    ) -> zbus::Result<Self> {
        let mut store = NotificationStore::new(Duration::ZERO);
        store.manager = Some(Arc::new(manager));
        Self::register(connection, store, false).await
    }

    pub async fn stop(self) -> zbus::Result<()> {
        let release = self.connection.release_name(NAME).await;
        self.connection
            .object_server()
            .remove::<Interface, _>(PATH)
            .await?;
        release.map(|_| ())
    }

    async fn register(
        connection: Connection,
        store: NotificationStore,
        replace_existing: bool,
    ) -> zbus::Result<Self> {
        if !connection
            .object_server()
            .at(PATH, Interface(store.clone()))
            .await?
        {
            let _ = connection
                .object_server()
                .remove::<Interface, _>(PATH)
                .await;
            connection
                .object_server()
                .at(PATH, Interface(store.clone()))
                .await?;
        }
        let mut flags = fdo::RequestNameFlags::AllowReplacement.into();
        if replace_existing {
            flags |= fdo::RequestNameFlags::ReplaceExisting;
        }
        if let Err(error) = connection.request_name_with_flags(NAME, flags).await {
            let _ = connection
                .object_server()
                .remove::<Interface, _>(PATH)
                .await;
            return Err(error);
        }
        let expiration = store.manager.is_none().then(|| {
            tokio::spawn(super::notification_poll_source::expire(
                store.clone(),
                connection.clone(),
                store.subscribe(),
            ))
        });
        Ok(Self {
            connection,
            store,
            expiration,
        })
    }

    pub async fn start_with_replacement(
        builder: Builder<'_>,
        timeout: Duration,
        replace_existing: bool,
    ) -> zbus::Result<Self> {
        let store = NotificationStore::new(timeout);
        let connection = builder
            .serve_at(PATH, Interface(store.clone()))?
            .allow_name_replacements(true)
            .replace_existing_names(replace_existing)
            .name(NAME)?
            .build()
            .await?;
        let expiration = tokio::spawn(super::notification_poll_source::expire(
            store.clone(),
            connection.clone(),
            store.subscribe(),
        ));
        Ok(Self {
            connection,
            store,
            expiration: Some(expiration),
        })
    }

    pub async fn notifications(&self) -> Vec<Notification> {
        self.store.all().await
    }

    pub async fn close(&self, id: u32, reason: CloseReason) -> Result<(), Error> {
        let item = self.store.remove(id, None).await?;
        item.emit(&self.connection, "NotificationClosed", &(id, reason as u32))
            .await?;
        Ok(())
    }

    pub async fn action(&self, id: u32, action_key: &str, token: &str) -> Result<(), Error> {
        invoke(
            &self.store,
            &self.connection,
            id,
            action_key,
            token,
            None,
            None,
        )
        .await
    }

    pub async fn reply(&self, id: u32, text: &str, token: &str) -> Result<(), Error> {
        invoke(
            &self.store,
            &self.connection,
            id,
            "inline-reply",
            token,
            Some(text),
            None,
        )
        .await
    }
}

impl NotificationDbusHost for NotificationService {
    fn connection(&self) -> &Connection {
        &self.connection
    }
    fn subscribe(&self) -> watch::Receiver<u64> {
        self.store.subscribe()
    }
}

impl Drop for NotificationService {
    fn drop(&mut self) {
        if let Some(expiration) = &self.expiration {
            expiration.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_data_validates_dimensions_and_stride() -> Result<(), Error> {
        let item = |stride, bytes: Vec<u8>| {
            own(Value::from((2i32, 2i32, stride, true, 8i32, 4i32, bytes)))
        };
        let mut hints = Properties::from([("image-data".into(), item(10i32, vec![1; 18])?)]);
        assert_eq!(
            ImageData::from_hints(&hints).map(|image| image.row_stride),
            Some(10)
        );
        hints.insert("image-data".into(), item(10i32, vec![1; 17])?);
        assert!(ImageData::from_hints(&hints).is_none());
        assert_eq!(
            sanitize_body("<B>Test</B><br />&lt;ok&gt; <x>"),
            "Test\n<ok> <x>"
        );
        Ok(())
    }

    #[test]
    fn snapshots_image_path_file_bytes_on_ingest() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let img = dir.path().join("snap.png");
        let payload = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
        std::fs::write(&img, &payload)?;
        let url = format!("file://{}", img.display());
        let hints = Properties::from([(
            "image-path".into(),
            own(Value::from(url.as_str())).expect("hint value"),
        )]);
        let note = Notification::ingest(
            "sender",
            "app",
            "app-icon",
            "sum",
            "body",
            &[],
            &hints,
            5000,
        );
        std::fs::remove_file(&img)?;
        assert_eq!(note.image_bytes.as_deref(), Some(&payload));
        assert!(!note.icon_is_app_icon);

        let fifo = dir.path().join("trap.png");
        let c_fifo = std::ffi::CString::new(fifo.to_string_lossy().as_bytes())
            .map_err(std::io::Error::other)?;
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_url = format!("file://{}", fifo.display());
        assert!(snapshot_image_path(&fifo_url).is_none());
        Ok(())
    }
}
