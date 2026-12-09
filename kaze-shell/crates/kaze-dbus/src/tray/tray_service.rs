use crate::{all_properties, call, get, property, proxy, Properties};
use futures_util::{pin_mut, Stream, StreamExt};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{sync::Mutex, task::JoinHandle};
use zbus::{
    connection::Builder,
    fdo::{self, DBusProxy},
    message::Header,
    names::BusName,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
    Connection, Message, Proxy,
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const AYATANA_ITEM_PATH: &str = "/org/ayatana/NotificationItem";
const MENU: &str = "com.canonical.dbusmenu";
const MAX_TRAY_ITEMS: usize = 256;
const MAX_TRAY_HOSTS: usize = 64;
const MAX_MENU_TOTAL_ICON_BYTES: usize = 8 * 1024 * 1024;
const MAX_MENU_TEXT_BYTES: usize = 512;

#[derive(Default)]
struct State {
    items: BTreeMap<String, String>,
    hosts: BTreeMap<String, String>,
}

#[derive(Clone, Default)]
struct Watcher(Arc<Mutex<State>>);

async fn owner(connection: &Connection, name: &str) -> fdo::Result<String> {
    let name =
        BusName::try_from(name).map_err(|error| fdo::Error::InvalidArgs(error.to_string()))?;
    Ok(DBusProxy::new(connection)
        .await?
        .get_name_owner(name)
        .await?
        .to_string())
}

async fn probe_item(connection: &Connection, name: &str, path: &str) -> bool {
    let Ok(target) = proxy(connection, name, path, ITEM).await else {
        return false;
    };
    tokio::time::timeout(Duration::from_secs(2), all_properties(&target))
        .await
        .is_ok_and(|res| res.is_ok_and(|properties| !properties.is_empty()))
}

fn sender<'a>(header: &'a Header<'_>) -> fdo::Result<&'a str> {
    header
        .sender()
        .map(|name| name.as_str())
        .ok_or_else(|| fdo::Error::AccessDenied("Missing sender".into()))
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let peer = sender(&header)?;
        let (name, paths) = if service.starts_with('/') {
            (peer, vec![service])
        } else if service.contains('/') {
            let (name, _) = service
                .split_once('/')
                .ok_or_else(|| fdo::Error::InvalidArgs("Invalid item service path".into()))?;
            (name, vec![&service[name.len()..]])
        } else {
            (service, vec![ITEM_PATH, AYATANA_ITEM_PATH])
        };
        for path in &paths {
            ObjectPath::try_from(*path)
                .map_err(|error| fdo::Error::InvalidArgs(error.to_string()))?;
        }
        if owner(emitter.connection(), name).await? != peer {
            return Err(fdo::Error::AccessDenied(
                "Item name is owned by another peer".into(),
            ));
        }
        let paths = if service.starts_with('/') || service.contains('/') {
            paths
        } else {
            let (primary, ayatana) = tokio::join!(
                probe_item(emitter.connection(), name, ITEM_PATH),
                probe_item(emitter.connection(), name, AYATANA_ITEM_PATH),
            );
            let mut candidates = Vec::new();
            if primary {
                candidates.push(ITEM_PATH);
            }
            if ayatana {
                candidates.push(AYATANA_ITEM_PATH);
            }
            candidates
        };
        let mut state = self.0.lock().await;
        let mut registered = Vec::new();
        for path in paths {
            let id = format!("{name}{path}");
            if !state.items.contains_key(&id) && state.items.len() >= MAX_TRAY_ITEMS {
                return Err(fdo::Error::LimitsExceeded(
                    "StatusNotifierItem limit exceeded".into(),
                ));
            }
            if state.items.insert(id.clone(), peer.into()).is_none() {
                registered.push(id);
            }
        }
        drop(state);
        for id in &registered {
            Self::status_notifier_item_registered(&emitter, id).await?;
        }
        if !registered.is_empty() {
            self.registered_status_notifier_items_changed(&emitter)
                .await?;
        }
        Ok(())
    }

    async fn register_status_notifier_host(
        &self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let peer = sender(&header)?;
        if owner(emitter.connection(), service).await? != peer {
            return Err(fdo::Error::AccessDenied(
                "Host name is owned by another peer".into(),
            ));
        }
        let mut state = self.0.lock().await;
        if !state.hosts.contains_key(service) && state.hosts.len() >= MAX_TRAY_HOSTS {
            return Err(fdo::Error::LimitsExceeded(
                "StatusNotifierHost limit exceeded".into(),
            ));
        }
        let new = state.hosts.insert(service.into(), peer.into()).is_none();
        drop(state);
        if new {
            Self::status_notifier_host_registered(&emitter).await?;
            self.is_status_notifier_host_registered_changed(&emitter)
                .await?;
        }
        Ok(())
    }

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0.lock().await.items.keys().cloned().collect()
    }

    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        !self.0.lock().await.hosts.is_empty()
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl Watcher {
    async fn owner_lost(
        &self,
        name: &str,
        peer: &str,
        emitter: &SignalEmitter<'_>,
    ) -> zbus::Result<()> {
        let mut state = self.0.lock().await;
        let mut removed = Vec::new();
        state.items.retain(|id, current| {
            let clear = current == peer
                && (name == peer || id.split_once('/').is_some_and(|(bus, _)| bus == name));
            if clear {
                removed.push(id.clone());
            }
            !clear
        });
        let had_host = !state.hosts.is_empty();
        state
            .hosts
            .retain(|bus, current| current != peer || (name != peer && name != bus));
        let lost_host = had_host && state.hosts.is_empty();
        drop(state);
        if !removed.is_empty() {
            for id in removed {
                Self::status_notifier_item_unregistered(emitter, &id).await?;
            }
            self.registered_status_notifier_items_changed(emitter)
                .await?;
        }
        if lost_host {
            Self::status_notifier_host_unregistered(emitter).await?;
            self.is_status_notifier_host_registered_changed(emitter)
                .await?;
        }
        Ok(())
    }
}

pub struct TrayService {
    connection: Connection,
    cleanup: Option<JoinHandle<()>>,
}

impl TrayService {
    pub async fn start(builder: Builder<'_>) -> zbus::Result<Self> {
        let watcher = Watcher::default();
        let connection = builder
            .serve_at(WATCHER_PATH, watcher.clone())?
            .build()
            .await?;
        Self::finish_start(connection, watcher).await
    }

    pub async fn start_on(connection: Connection) -> zbus::Result<Self> {
        let watcher = Watcher::default();
        if !connection
            .object_server()
            .at(WATCHER_PATH, watcher.clone())
            .await?
        {
            let _ = connection
                .object_server()
                .remove::<Watcher, _>(WATCHER_PATH)
                .await;
            connection
                .object_server()
                .at(WATCHER_PATH, watcher.clone())
                .await?;
        }
        Self::finish_start(connection, watcher).await
    }

    async fn finish_start(connection: Connection, watcher: Watcher) -> zbus::Result<Self> {
        let changes = match crate::session_bus_poll_source::name_changes(&connection).await {
            Ok(changes) => changes,
            Err(error) => {
                let _ = connection
                    .object_server()
                    .remove::<Watcher, _>(WATCHER_PATH)
                    .await;
                return Err(error);
            }
        };
        let mut owned_watcher = false;
        let cleanup = match connection
            .request_name_with_flags(WATCHER, fdo::RequestNameFlags::DoNotQueue.into())
            .await
        {
            Ok(_) => {
                owned_watcher = true;
                let emitter = match SignalEmitter::new(&connection, WATCHER_PATH) {
                    Ok(emitter) => emitter,
                    Err(error) => {
                        let _ = connection.release_name(WATCHER).await;
                        let _ = connection
                            .object_server()
                            .remove::<Watcher, _>(WATCHER_PATH)
                            .await;
                        return Err(error);
                    }
                };
                Some(tokio::spawn(async move {
                    pin_mut!(changes);
                    while let Some(change) = changes.next().await {
                        if let Some(peer) = change.previous_owner {
                            let _result = watcher
                                .owner_lost(change.name.as_str(), peer.as_str(), &emitter)
                                .await;
                        }
                    }
                }))
            }
            Err(zbus::Error::NameTaken) => {
                connection
                    .object_server()
                    .remove::<Watcher, _>(WATCHER_PATH)
                    .await?;
                None
            }
            Err(error) => {
                let _ = connection
                    .object_server()
                    .remove::<Watcher, _>(WATCHER_PATH)
                    .await;
                return Err(error);
            }
        };
        let service = Self {
            connection,
            cleanup,
        };
        let host = match service.connection.unique_name() {
            Some(host) => host.as_str().to_owned(),
            None => {
                if owned_watcher {
                    let _ = service.connection.release_name(WATCHER).await;
                    let _ = service
                        .connection
                        .object_server()
                        .remove::<Watcher, _>(WATCHER_PATH)
                        .await;
                }
                return Err(zbus::Error::Failure("Tray requires a message bus".into()));
            }
        };
        let watcher_proxy = match service.watcher().await {
            Ok(proxy) => proxy,
            Err(error) => {
                if owned_watcher {
                    let _ = service.connection.release_name(WATCHER).await;
                    let _ = service
                        .connection
                        .object_server()
                        .remove::<Watcher, _>(WATCHER_PATH)
                        .await;
                }
                return Err(error);
            }
        };
        if let Err(error) = call::<_, ()>(
            &watcher_proxy,
            "RegisterStatusNotifierHost",
            &(host.as_str(),),
        )
        .await
        {
            if owned_watcher {
                let _ = service.connection.release_name(WATCHER).await;
                let _ = service
                    .connection
                    .object_server()
                    .remove::<Watcher, _>(WATCHER_PATH)
                    .await;
            }
            return Err(error);
        }
        Ok(service)
    }

    async fn watcher(&self) -> zbus::Result<Proxy<'static>> {
        proxy(&self.connection, WATCHER, WATCHER_PATH, WATCHER).await
    }

    pub async fn registered_items(&self) -> zbus::Result<Vec<String>> {
        property(&self.watcher().await?, "RegisteredStatusNotifierItems").await
    }

    pub async fn watcher_changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(&self.connection, WATCHER, WATCHER_PATH)
            .await
    }

    pub fn item<'a>(&self, id: &'a str) -> zbus::Result<TrayItem<'a>> {
        let (name, path) = match id.find('/') {
            Some(index) => id.split_at(index),
            None => (id, ITEM_PATH),
        };
        BusName::try_from(name)?;
        ObjectPath::try_from(path)?;
        Ok(TrayItem {
            connection: self.connection.clone(),
            name,
            path,
        })
    }
}

impl Drop for TrayService {
    fn drop(&mut self) {
        if let Some(task) = &self.cleanup {
            task.abort();
        }
    }
}

pub struct TrayItem<'a> {
    connection: Connection,
    name: &'a str,
    path: &'a str,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub argb: Vec<u8>,
}

impl Pixmap {
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        let w = usize::try_from(self.width)
            .ok()
            .filter(|w| (1..=1024).contains(w))?;
        let h = usize::try_from(self.height)
            .ok()
            .filter(|h| (1..=1024).contains(h))?;
        let expected = w.checked_mul(h)?.checked_mul(4)?;
        if self.argb.len() != expected {
            return None;
        }
        let mut rgba = Vec::with_capacity(expected);
        for px in self.argb.as_chunks::<4>().0 {
            rgba.push(px[1]);
            rgba.push(px[2]);
            rgba.push(px[3]);
            rgba.push(px[0]);
        }
        Some(rgba)
    }
}

fn pixmap(properties: &mut Properties, name: &str) -> Option<Pixmap> {
    type Pixmaps = Vec<(i32, i32, Vec<u8>)>;
    let values = Pixmaps::try_from(properties.remove(name)?).ok()?;
    values
        .into_iter()
        .filter(|(width, height, argb)| {
            (1..=1024).contains(width)
                && (1..=1024).contains(height)
                && (width * height * 4) as usize == argb.len()
        })
        .max_by_key(|(width, height, _)| width * height)
        .map(|(width, height, argb)| Pixmap {
            width,
            height,
            argb,
        })
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TrayItemInfo {
    pub id: String,
    pub item_name: String,
    pub process_name: String,
    pub title: String,
    pub status: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub icon: Option<Pixmap>,
    pub attention_icon_name: String,
    pub attention_icon: Option<Pixmap>,
    pub overlay_icon_name: String,
    pub overlay_icon: Option<Pixmap>,
    pub menu: Option<OwnedObjectPath>,
    pub item_is_menu: bool,
}

pub fn is_passive_status(item: &TrayItemInfo) -> bool {
    item.status.eq_ignore_ascii_case("passive")
}

impl TrayItem<'_> {
    async fn target(&self) -> zbus::Result<Proxy<'_>> {
        proxy(&self.connection, self.name, self.path, ITEM).await
    }

    pub async fn info(&self) -> zbus::Result<TrayItemInfo> {
        let mut properties = all_properties(&self.target().await?).await?;
        let info = TrayItemInfo {
            id: format!("{}{}", self.name, self.path),
            item_name: text(&properties, "Id"),
            process_name: self.process_name().await.unwrap_or_default(),
            title: text(&properties, "Title"),
            status: text(&properties, "Status"),
            icon_name: text(&properties, "IconName"),
            icon_theme_path: text(&properties, "IconThemePath"),
            attention_icon_name: text(&properties, "AttentionIconName"),
            overlay_icon_name: text(&properties, "OverlayIconName"),
            menu: properties
                .remove("Menu")
                .and_then(|value| OwnedObjectPath::try_from(value).ok())
                .filter(|path| path.as_str() != "/"),
            item_is_menu: get(&properties, "ItemIsMenu").unwrap_or(false),
            icon: pixmap(&mut properties, "IconPixmap"),
            attention_icon: pixmap(&mut properties, "AttentionIconPixmap"),
            overlay_icon: pixmap(&mut properties, "OverlayIconPixmap"),
        };
        Ok(info)
    }

    async fn process_name(&self) -> zbus::Result<String> {
        let daemon = DBusProxy::new(&self.connection).await?;
        let pid = daemon
            .get_connection_unix_process_id(self.name.try_into()?)
            .await?;
        Ok(tokio::fs::read_to_string(format!("/proc/{pid}/comm"))
            .await?
            .trim_end()
            .to_owned())
    }

    pub async fn activate(&self, x: i32, y: i32) -> zbus::Result<()> {
        call(&self.target().await?, "Activate", &(x, y)).await
    }
    pub async fn secondary_activate(&self, x: i32, y: i32) -> zbus::Result<()> {
        call(&self.target().await?, "SecondaryActivate", &(x, y)).await
    }
    pub async fn context_menu(&self, x: i32, y: i32) -> zbus::Result<()> {
        call(&self.target().await?, "ContextMenu", &(x, y)).await
    }
    pub async fn scroll(&self, delta: i32, horizontal: bool) -> zbus::Result<()> {
        call(
            &self.target().await?,
            "Scroll",
            &(delta, if horizontal { "horizontal" } else { "vertical" }),
        )
        .await
    }

    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(&self.connection, self.name, self.path).await
    }

    pub fn menu(&self, path: OwnedObjectPath) -> TrayMenu<'_> {
        TrayMenu { item: self, path }
    }
}

fn text(properties: &Properties, key: &str) -> String {
    let raw = get::<&str>(properties, key).unwrap_or_default();
    if raw.len() > MAX_MENU_TEXT_BYTES {
        raw[..raw.floor_char_boundary(MAX_MENU_TEXT_BYTES)].to_owned()
    } else {
        raw.to_owned()
    }
}

type WireLayout = (i32, Properties, Vec<OwnedValue>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuToggleKind {
    Checkmark,
    Radio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuToggleState {
    Off,
    On,
    Indeterminate,
}

#[derive(Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub icon_name: String,
    pub icon_data: Vec<u8>,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    pub submenu: bool,
    pub toggle_type: String,
    pub toggle_state: i32,
    pub children: Vec<Self>,
}

impl MenuEntry {
    pub fn toggle_kind(&self) -> Option<MenuToggleKind> {
        match self.toggle_type.as_str() {
            "checkmark" => Some(MenuToggleKind::Checkmark),
            "radio" => Some(MenuToggleKind::Radio),
            _ => None,
        }
    }

    pub fn toggle_value(&self) -> Option<MenuToggleState> {
        self.toggle_kind()?;
        Some(match self.toggle_state {
            0 => MenuToggleState::Off,
            1 => MenuToggleState::On,
            _ => MenuToggleState::Indeterminate,
        })
    }
    fn decode(
        layout: WireLayout,
        remaining_depth: u8,
        budget: &mut usize,
        icon_bytes_remaining: &mut usize,
    ) -> Self {
        *budget = budget.saturating_sub(1);
        let (id, mut properties, children) = layout;
        let icon_data = properties
            .remove("icon-data")
            .and_then(|value| Vec::try_from(value).ok())
            .filter(|data: &Vec<u8>| {
                data.len() <= 1024 * 1024 && data.len() <= *icon_bytes_remaining
            })
            .inspect(|data| {
                *icon_bytes_remaining -= data.len();
            })
            .unwrap_or_default();
        let mut entries = Vec::new();
        if remaining_depth > 0 {
            for child in children {
                if *budget == 0 {
                    break;
                }
                if let Ok(layout) = WireLayout::try_from(child) {
                    entries.push(Self::decode(
                        layout,
                        remaining_depth - 1,
                        budget,
                        icon_bytes_remaining,
                    ));
                }
            }
        }
        Self {
            id,
            label: text(&properties, "label"),
            icon_name: text(&properties, "icon-name"),
            enabled: get(&properties, "enabled").unwrap_or(true),
            visible: get(&properties, "visible").unwrap_or(true),
            separator: get::<&str>(&properties, "type") == Some("separator"),
            submenu: get::<&str>(&properties, "children-display") == Some("submenu")
                || !entries.is_empty(),
            toggle_type: text(&properties, "toggle-type"),
            toggle_state: get(&properties, "toggle-state").unwrap_or(-1),
            children: entries,
            icon_data,
        }
    }
}

pub struct TrayMenu<'a> {
    item: &'a TrayItem<'a>,
    path: OwnedObjectPath,
}

impl TrayMenu<'_> {
    async fn target(&self) -> zbus::Result<Proxy<'_>> {
        proxy(
            &self.item.connection,
            self.item.name,
            self.path.as_str(),
            MENU,
        )
        .await
    }

    pub async fn layout(&self, parent: i32, depth: u8) -> zbus::Result<(u32, MenuEntry)> {
        let depth = depth.min(12);
        let target = self.target().await?;
        let (revision, layout): (u32, WireLayout) = call(
            &target,
            "GetLayout",
            &(parent, i32::from(depth), Vec::<String>::new()),
        )
        .await?;
        let mut budget = 4096;
        let mut icon_budget = MAX_MENU_TOTAL_ICON_BYTES;
        Ok((
            revision,
            MenuEntry::decode(layout, depth, &mut budget, &mut icon_budget),
        ))
    }

    pub async fn about_to_show(&self, id: i32) -> zbus::Result<bool> {
        call(&self.target().await?, "AboutToShow", &(id,)).await
    }

    pub async fn event(
        &self,
        id: i32,
        event: &str,
        data: Value<'_>,
        timestamp: u32,
    ) -> zbus::Result<()> {
        call(
            &self.target().await?,
            "Event",
            &(id, event, data, timestamp),
        )
        .await
    }

    pub async fn clicked(&self, id: i32, timestamp: u32) -> zbus::Result<()> {
        self.event(id, "clicked", Value::from(0i32), timestamp)
            .await
    }

    pub async fn hovered(&self, id: i32, timestamp: u32) -> zbus::Result<()> {
        self.event(id, "hovered", Value::from(0i32), timestamp)
            .await
    }

    pub async fn opened(&self, id: i32, timestamp: u32) -> zbus::Result<()> {
        self.event(id, "opened", Value::from(0i32), timestamp).await
    }

    pub async fn closed(&self, id: i32, timestamp: u32) -> zbus::Result<()> {
        self.event(id, "closed", Value::from(0i32), timestamp).await
    }

    pub async fn layout_with_retry(
        &self,
        parent: i32,
        depth: u8,
    ) -> zbus::Result<(u32, MenuEntry)> {
        let _ = self.about_to_show(parent).await;
        let (revision, entry) = self.layout(parent, depth).await?;
        if entry.children.is_empty() {
            let _ = self.about_to_show(parent).await;
            return self.layout(parent, depth).await;
        }
        Ok((revision, entry))
    }

    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(
            &self.item.connection,
            self.item.name,
            self.path.as_str(),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_passive_status, MenuEntry, MenuToggleKind, MenuToggleState, Pixmap, TrayItemInfo,
    };

    #[test]
    fn identifies_passive_status_case_insensitively() {
        for status in ["Passive", "passive"] {
            assert!(is_passive_status(&TrayItemInfo {
                status: status.into(),
                ..TrayItemInfo::default()
            }));
        }
        for status in ["Active", "NeedsAttention", ""] {
            assert!(!is_passive_status(&TrayItemInfo {
                status: status.into(),
                ..TrayItemInfo::default()
            }));
        }
    }

    #[test]
    fn converts_argb_pixmap_to_rgba_and_decodes_toggle_states() {
        let pixmap = Pixmap {
            width: 2,
            height: 1,
            argb: vec![0x80, 0x10, 0x20, 0x30, 0xff, 0xaa, 0xbb, 0xcc],
        };
        assert_eq!(
            pixmap.to_rgba(),
            Some(vec![0x10, 0x20, 0x30, 0x80, 0xaa, 0xbb, 0xcc, 0xff])
        );
        let invalid = Pixmap {
            width: 2,
            height: 2,
            argb: vec![0; 4],
        };
        assert_eq!(invalid.to_rgba(), None);

        let entry = |toggle_type: &str, toggle_state: i32| MenuEntry {
            id: 1,
            label: "Item".into(),
            icon_name: String::new(),
            icon_data: Vec::new(),
            enabled: true,
            visible: true,
            separator: false,
            submenu: false,
            toggle_type: toggle_type.into(),
            toggle_state,
            children: Vec::new(),
        };
        assert_eq!(entry("radio", 1).toggle_kind(), Some(MenuToggleKind::Radio));
        assert_eq!(entry("radio", 1).toggle_value(), Some(MenuToggleState::On));
        assert_eq!(
            entry("checkmark", 0).toggle_value(),
            Some(MenuToggleState::Off)
        );
        assert_eq!(
            entry("checkmark", -1).toggle_value(),
            Some(MenuToggleState::Indeterminate)
        );
        assert_eq!(entry("", 1).toggle_value(), None);
    }
}
