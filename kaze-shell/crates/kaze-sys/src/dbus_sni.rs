use calloop::channel::Sender as CalloopSender;
use futures_util::StreamExt;
use kaze_core::{
    resolve_icon_path_with_theme, system_icon_kind, SystemEvent, TrayItem, TrayMenuEntry,
    TrayMenuState, TrayMenuToggle,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, Proxy};

const WATCHER_BUS_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_OBJ_PATH: &str = "/StatusNotifierWatcher";
const SNI_IFACE: &str = "org.kde.StatusNotifierItem";
const DBUSMENU_IFACE: &str = "com.canonical.dbusmenu";

#[derive(Debug, Clone)]
pub enum TrayCmd {
    Activate {
        service: String,
        object_path: String,
        x: i32,
        y: i32,
        secondary: bool,
    },
    OpenMenu {
        service: String,
        menu_path: String,
    },
    MenuClick {
        service: String,
        menu_path: String,
        item_id: i32,
    },
}

enum WatcherEvent {
    ItemRegistered {
        service: String,
        object_path: String,
    },
    RefreshAll,
}

struct WatcherService {
    items: Arc<Mutex<Vec<String>>>,
    notify_tx: mpsc::UnboundedSender<WatcherEvent>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl WatcherService {
    async fn register_status_notifier_item(
        &self,
        service_or_path: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        let sender = header
            .sender()
            .map(|s| s.as_str().to_string())
            .unwrap_or_default();
        let (service, object_path) = resolve_sni_target(&service_or_path, &sender);
        if service.is_empty() {
            return;
        }
        let key = format!("{service}{object_path}");
        let inserted = {
            let Ok(mut list) = self.items.lock() else {
                return;
            };
            if list.contains(&key) {
                false
            } else {
                list.push(key.clone());
                true
            }
        };
        if inserted {
            let _ = Self::status_notifier_item_registered(&emitter, &key).await;
            let _ = self.notify_tx.send(WatcherEvent::ItemRegistered {
                service,
                object_path,
            });
        } else {
            let _ = self.notify_tx.send(WatcherEvent::RefreshAll);
        }
    }

    async fn register_status_notifier_host(
        &self,
        _service: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        let _ = Self::status_notifier_host_registered(&emitter).await;
    }

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().map(|g| g.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    async fn protocol_version(&self) -> i32 {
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
}

/// Resolves both KDE-style (`org.example.App`) and AppIndicator-style (`/org/ayatana/NotificationItem/...`)
/// `RegisterStatusNotifierItem` arguments into `(bus_name, object_path)`.
pub fn resolve_sni_target(arg: &str, sender: &str) -> (String, String) {
    let trimmed = arg.trim();
    if trimmed.starts_with('/') {
        (sender.to_string(), trimmed.to_string())
    } else if let Some((svc, path)) = trimmed.split_once('/') {
        (svc.to_string(), format!("/{path}"))
    } else if !trimmed.is_empty() {
        (trimmed.to_string(), "/StatusNotifierItem".to_string())
    } else {
        (sender.to_string(), "/StatusNotifierItem".to_string())
    }
}

/// Converts a StatusNotifierItem `IconPixmap` (big-endian ARGB32 network byte order)
/// into premultiplied RGBA bytes for `tiny-skia`.
pub fn argb32_network_to_premul_rgba(width: i32, height: i32, data: &[u8]) -> Option<Arc<[u8]>> {
    if width <= 0 || height <= 0 || width > 512 || height > 512 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if data.len() < expected {
        return None;
    }
    let mut out = vec![0u8; expected];
    let (src_chunks, _) = data[..expected].as_chunks::<4>();
    let (dst_chunks, _) = out.as_chunks_mut::<4>();
    for (src, dst) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
        let a = u32::from(src[0]);
        let r = u32::from(src[1]);
        let g = u32::from(src[2]);
        let b = u32::from(src[3]);
        dst[0] = ((r * a + 127) / 255) as u8;
        dst[1] = ((g * a + 127) / 255) as u8;
        dst[2] = ((b * a + 127) / 255) as u8;
        dst[3] = a as u8;
    }
    Some(Arc::from(out))
}

fn load_icon_from_theme(icon_name: &str, theme_path: &str) -> Option<(u32, u32, Arc<[u8]>)> {
    if icon_name.trim().is_empty() || system_icon_kind(icon_name).is_some() {
        return None;
    }
    let extra = (!theme_path.trim().is_empty()).then_some(theme_path);
    let path = resolve_icon_path_with_theme(icon_name, extra)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "svg" {
        return None;
    }
    let img = image::open(&path).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut premul = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in rgba.pixels() {
        let a = u32::from(px[3]);
        premul.push(((u32::from(px[0]) * a + 127) / 255) as u8);
        premul.push(((u32::from(px[1]) * a + 127) / 255) as u8);
        premul.push(((u32::from(px[2]) * a + 127) / 255) as u8);
        premul.push(px[3]);
    }
    Some((w, h, Arc::from(premul)))
}

async fn fetch_sni_item(conn: &Connection, service: &str, object_path: &str) -> Option<TrayItem> {
    let proxy = Proxy::new(conn, service, object_path, SNI_IFACE)
        .await
        .ok()?;
    let id: String = proxy
        .get_property("Id")
        .await
        .unwrap_or_else(|_| service.to_string());
    let title: String = proxy
        .get_property("Title")
        .await
        .unwrap_or_else(|_| id.clone());
    let icon_name: String = proxy.get_property("IconName").await.unwrap_or_default();
    let icon_theme_path: String = proxy
        .get_property("IconThemePath")
        .await
        .unwrap_or_default();
    let menu_path: String = proxy
        .get_property::<OwnedObjectPath>("Menu")
        .await
        .map(|p| p.as_str().to_string())
        .unwrap_or_default();

    let mut icon_width = 0u32;
    let mut icon_height = 0u32;
    let mut icon_rgba: Option<Arc<[u8]>> = None;

    if let Ok(pixmaps) = proxy
        .get_property::<Vec<(i32, i32, Vec<u8>)>>("IconPixmap")
        .await
    {
        // Pick the icon size closest to 22px (preferring >= 16px).
        if let Some((w, h, bytes)) = pixmaps
            .iter()
            .filter(|(w, h, _)| *w > 0 && *h > 0)
            .min_by_key(|(w, _, _)| (*w - 22).abs())
        {
            if let Some(rgba) = argb32_network_to_premul_rgba(*w, *h, bytes) {
                icon_width = *w as u32;
                icon_height = *h as u32;
                icon_rgba = Some(rgba);
            }
        }
    }

    if icon_rgba.is_none() && !icon_name.is_empty() {
        if let Some((w, h, rgba)) = load_icon_from_theme(&icon_name, &icon_theme_path) {
            icon_width = w;
            icon_height = h;
            icon_rgba = Some(rgba);
        }
    }

    Some(TrayItem {
        id,
        service: service.to_string(),
        object_path: object_path.to_string(),
        title,
        icon_name,
        menu_path,
        icon_width,
        icon_height,
        icon_rgba,
    })
}

const MAX_DBUSMENU_DEPTH: usize = 4;

fn unwrap_variant<'a>(mut value: &'a Value<'a>) -> &'a Value<'a> {
    while let Value::Value(inner) = value {
        value = inner.as_ref();
    }
    value
}

fn format_shortcut_token(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "control" | "ctrl" => "Ctrl".into(),
        "shift" => "Shift".into(),
        "alt" => "Alt".into(),
        "super" | "meta" => "Super".into(),
        "return" => "Enter".into(),
        "escape" => "Esc".into(),
        "backspace" => "Bksp".into(),
        _ if trimmed.len() == 1
            && trimmed
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic) =>
        {
            trimmed.to_ascii_uppercase()
        }
        _ => trimmed.to_string(),
    }
}

fn parse_dbusmenu_shortcut(value: &Value<'_>) -> Option<String> {
    let Value::Array(outer) = unwrap_variant(value) else {
        return None;
    };
    for combo in outer.iter() {
        let Value::Array(keys) = unwrap_variant(combo) else {
            continue;
        };
        let parts: Vec<String> = keys
            .iter()
            .filter_map(|part| match unwrap_variant(part) {
                Value::Str(s) if !s.trim().is_empty() => Some(format_shortcut_token(s.as_str())),
                _ => None,
            })
            .collect();
        if !parts.is_empty() {
            return Some(parts.join("+"));
        }
    }
    None
}

fn parse_dbusmenu_children(children: &[OwnedValue]) -> Vec<TrayMenuEntry> {
    parse_dbusmenu_values(children.iter().map(|v| &**v), 0)
}

fn parse_dbusmenu_values<'a, I>(children: I, depth: usize) -> Vec<TrayMenuEntry>
where
    I: IntoIterator<Item = &'a Value<'a>>,
{
    let mut out = Vec::new();
    for child in children {
        let Value::Structure(s) = unwrap_variant(child) else {
            continue;
        };
        let fields = s.fields();
        if fields.len() < 2 {
            continue;
        }
        let id = match unwrap_variant(&fields[0]) {
            Value::I32(n) => *n,
            Value::U32(n) => *n as i32,
            _ => continue,
        };
        let Value::Dict(dict) = unwrap_variant(&fields[1]) else {
            continue;
        };

        let mut visible = true;
        let mut enabled = true;
        let mut separator = false;
        let mut label = String::new();
        let mut toggle_state = -1i32;
        let mut toggle_type = TrayMenuToggle::None;
        let mut icon_name = String::new();
        let mut shortcut = None;

        for (k, v) in dict.iter() {
            let Value::Str(key) = k else { continue };
            let inner = unwrap_variant(v);
            match key.as_str() {
                "visible" => {
                    if let Value::Bool(b) = inner {
                        visible = *b;
                    }
                }
                "enabled" => {
                    if let Value::Bool(b) = inner {
                        enabled = *b;
                    }
                }
                "type" => {
                    if let Value::Str(t) = inner {
                        separator = t.as_str() == "separator";
                    }
                }
                "label" => {
                    if let Value::Str(l) = inner {
                        label = strip_mnemonic(l.as_str());
                    }
                }
                "toggle-type" => {
                    if let Value::Str(t) = inner {
                        toggle_type = match t.as_str() {
                            "checkmark" => TrayMenuToggle::Check,
                            "radio" => TrayMenuToggle::Radio,
                            _ => TrayMenuToggle::None,
                        };
                    }
                }
                "toggle-state" => match inner {
                    Value::I32(n) => toggle_state = *n,
                    Value::U32(n) => toggle_state = *n as i32,
                    Value::I64(n) => toggle_state = *n as i32,
                    _ => {}
                },
                "icon-name" => {
                    if let Value::Str(name) = inner {
                        icon_name = name.as_str().trim().to_string();
                    }
                }
                "shortcut" => {
                    shortcut = parse_dbusmenu_shortcut(inner);
                }
                _ => {}
            }
        }
        if toggle_type == TrayMenuToggle::None && toggle_state >= 0 {
            toggle_type = TrayMenuToggle::Check;
        }
        if !visible {
            continue;
        }
        if !separator && label.trim().is_empty() {
            continue;
        }
        let sub_children = if !separator && depth + 1 < MAX_DBUSMENU_DEPTH {
            match fields.get(2).map(unwrap_variant) {
                Some(Value::Array(arr)) => parse_dbusmenu_values(arr.iter(), depth + 1),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        out.push(TrayMenuEntry {
            id,
            label,
            enabled,
            separator,
            toggle_state,
            toggle_type,
            icon_name,
            shortcut,
            children: sub_children,
        });
    }
    out
}

fn strip_mnemonic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

async fn fetch_dbusmenu(
    conn: &Connection,
    service: &str,
    menu_path: &str,
) -> Option<TrayMenuState> {
    let proxy = Proxy::new(conn, service, menu_path, DBUSMENU_IFACE)
        .await
        .ok()?;
    let props: Vec<&str> = Vec::new();
    type DbusMenuNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
    let (_rev, (_root_id, _root_props, children)): (u32, DbusMenuNode) = proxy
        .call("GetLayout", &(0i32, MAX_DBUSMENU_DEPTH as i32, props))
        .await
        .ok()?;
    let items = parse_dbusmenu_children(&children);
    Some(TrayMenuState {
        service: service.to_string(),
        menu_path: menu_path.to_string(),
        items,
    })
}

pub async fn run_sni_task(
    conn: Connection,
    event_tx: CalloopSender<SystemEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<TrayCmd>,
) {
    let registered_keys = Arc::new(Mutex::new(Vec::<String>::new()));
    let (watch_tx, mut watch_rx) = mpsc::unbounded_channel::<WatcherEvent>();
    let service = WatcherService {
        items: Arc::clone(&registered_keys),
        notify_tx: watch_tx,
    };

    if conn
        .object_server()
        .at(WATCHER_OBJ_PATH, service)
        .await
        .is_err()
    {
        return;
    }

    let flags = RequestNameFlags::DoNotQueue.into();
    let owned = matches!(
        conn.request_name_with_flags(WATCHER_BUS_NAME, flags).await,
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner)
    );
    let _ = event_tx.send(SystemEvent::TrayBusStatus { owned });

    let Ok(dbus) = DBusProxy::new(&conn).await else {
        return;
    };
    let Ok(mut owner_stream) = dbus.receive_name_owner_changed().await else {
        return;
    };

    let mut tracked: Vec<(String, String)> = Vec::new();

    loop {
        tokio::select! {
            ev = watch_rx.recv() => {
                let Some(ev) = ev else { break; };
                if let WatcherEvent::ItemRegistered { service, object_path } = ev {
                    if !tracked.iter().any(|(s, p)| s == &service && p == &object_path) {
                        tracked.push((service, object_path));
                    }
                }
                let mut items = Vec::with_capacity(tracked.len());
                for (svc, path) in &tracked {
                    if let Some(item) = fetch_sni_item(&conn, svc, path).await {
                        items.push(item);
                    }
                }
                let _ = event_tx.send(SystemEvent::TrayItemsChanged(items));
            }
            owner = owner_stream.next() => {
                let Some(sig) = owner else { break; };
                let Ok(args) = sig.args() else { continue; };
                let name = args.name().as_str();
                let new_owner = args.new_owner().as_ref().map(|n| n.as_str()).unwrap_or("");
                if name == WATCHER_BUS_NAME && new_owner.is_empty() {
                    let claimed = matches!(
                        conn.request_name_with_flags(WATCHER_BUS_NAME, flags).await,
                        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner)
                    );
                    let _ = event_tx.send(SystemEvent::TrayBusStatus { owned: claimed });
                } else if new_owner.is_empty() && tracked.iter().any(|(s, _)| s == name) {
                    let removed_keys: Vec<String> = tracked
                        .iter()
                        .filter(|(s, _)| s == name)
                        .map(|(s, p)| format!("{s}{p}"))
                        .collect();
                    tracked.retain(|(s, _)| s != name);
                    if let Ok(mut list) = registered_keys.lock() {
                        list.retain(|k| !removed_keys.contains(k));
                    }
                    if let Ok(iface) = conn
                        .object_server()
                        .interface::<_, WatcherService>(WATCHER_OBJ_PATH)
                        .await
                    {
                        let emitter = iface.signal_emitter();
                        for k in &removed_keys {
                            let _ = WatcherService::status_notifier_item_unregistered(emitter, k).await;
                        }
                    }
                    let mut items = Vec::with_capacity(tracked.len());
                    for (svc, path) in &tracked {
                        if let Some(item) = fetch_sni_item(&conn, svc, path).await {
                            items.push(item);
                        }
                    }
                    let _ = event_tx.send(SystemEvent::TrayItemsChanged(items));
                }
            }
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break; };
                match cmd {
                    TrayCmd::Activate { service, object_path, x, y, secondary } => {
                        if let Ok(proxy) = Proxy::new(&conn, service.as_str(), object_path.as_str(), SNI_IFACE).await {
                            let primary_method = if secondary { "SecondaryActivate" } else { "Activate" };
                            if proxy.call::<_, _, ()>(primary_method, &(x, y)).await.is_err() && !secondary {
                                let _ = proxy.call::<_, _, ()>("SecondaryActivate", &(x, y)).await;
                            }
                        }
                    }
                    TrayCmd::OpenMenu { service, menu_path } => {
                        if let Some(menu) = fetch_dbusmenu(&conn, &service, &menu_path).await {
                            let _ = event_tx.send(SystemEvent::TrayMenuLoaded(menu));
                        }
                    }
                    TrayCmd::MenuClick { service, menu_path, item_id } => {
                        if let Ok(proxy) = Proxy::new(&conn, service.as_str(), menu_path.as_str(), DBUSMENU_IFACE).await {
                            let empty = Value::from("");
                            let _ = proxy
                                .call::<_, _, ()>("Event", &(item_id, "clicked", empty, 0u32))
                                .await;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_kde_and_appindicator_sni_targets() {
        assert_eq!(
            resolve_sni_target("org.fcitx.Fcitx5", ":1.42"),
            ("org.fcitx.Fcitx5".into(), "/StatusNotifierItem".into())
        );
        assert_eq!(
            resolve_sni_target("/org/ayatana/NotificationItem/discord1", ":1.99"),
            (
                ":1.99".into(),
                "/org/ayatana/NotificationItem/discord1".into()
            )
        );
    }

    #[test]
    fn converts_argb32_network_order_to_premultiplied_rgba() {
        // 1x1 pixel: A=128, R=255, G=100, B=50
        let raw = [128u8, 255, 100, 50];
        let rgba = argb32_network_to_premul_rgba(1, 1, &raw).expect("valid pixmap");
        assert_eq!(&*rgba, &[128, 50, 25, 128]);
    }

    struct TestItem(mpsc::UnboundedSender<()>);

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl TestItem {
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            vec![(1, 1, vec![255, 25, 230, 25])]
        }

        #[zbus(property)]
        fn menu(&self) -> OwnedObjectPath {
            OwnedObjectPath::try_from("/Menu").expect("valid path")
        }

        fn activate(&self, _x: i32, _y: i32) {
            let _ = self.0.send(());
        }
    }

    struct TestMenu;
    type MenuNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl TestMenu {
        #[zbus(out_args("revision", "layout"))]
        fn get_layout(&self, _parent: i32, _depth: i32, _props: Vec<String>) -> (u32, MenuNode) {
            let props = HashMap::from([("label", Value::from("_Open"))]);
            let row = Value::from((7i32, props, Vec::<OwnedValue>::new()));
            (
                1,
                (
                    0,
                    HashMap::new(),
                    vec![OwnedValue::try_from(row).expect("menu row")],
                ),
            )
        }
    }

    #[tokio::test]
    async fn kde_tray_pixmap_lifecycle_on_a_private_bus() {
        use std::{process::Stdio, time::Duration};
        use tokio::io::{AsyncBufReadExt, BufReader};
        use zbus::connection::Builder;

        tokio::time::timeout(Duration::from_secs(5), async {
            let mut bus = tokio::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .expect("start private bus");
            let mut address = String::new();
            BufReader::new(bus.stdout.take().expect("bus stdout"))
                .read_line(&mut address).await.expect("read bus address");
            let address = address.trim();
            let watch_conn = Builder::address(address).expect("bus address").build().await.expect("watcher connection");
            let (events, received) = calloop::channel::channel();
            let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
            let task = tokio::spawn(run_sni_task(watch_conn, events, cmd_rx));
            let next_event = || async {
                loop {
                    if let Ok(event) = received.try_recv() {
                        return event;
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            };
            assert!(matches!(next_event().await, SystemEvent::TrayBusStatus { owned: true }));

            let service = "org.example.KdeTray";
            let path = "/StatusNotifierItem";
            let (activated_tx, mut activated_rx) = mpsc::unbounded_channel();
            let item = Builder::address(address).expect("bus address")
                .name(service).expect("service name")
                .serve_at(path, TestItem(activated_tx)).expect("item interface")
                .serve_at("/Menu", TestMenu).expect("menu interface")
                .build().await.expect("item connection");
            let watcher = Proxy::new(&item, WATCHER_BUS_NAME, WATCHER_OBJ_PATH, WATCHER_BUS_NAME).await.expect("watcher proxy");
            watcher.call::<_, _, ()>("RegisterStatusNotifierItem", &(service,)).await.expect("register KDE item");
            let SystemEvent::TrayItemsChanged(items) = next_event().await else { panic!("missing tray item") };
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].icon_rgba.as_deref(), Some(&[25, 230, 25, 255][..]));
            assert_eq!(items[0].menu_path, "/Menu");
            cmd_tx.send(TrayCmd::Activate { service: service.into(), object_path: path.into(), x: 0, y: 0, secondary: false }).expect("activate item");
            assert_eq!(activated_rx.recv().await, Some(()));
            cmd_tx.send(TrayCmd::OpenMenu { service: service.into(), menu_path: "/Menu".into() }).expect("open menu");
            let SystemEvent::TrayMenuLoaded(menu) = next_event().await else { panic!("missing menu") };
            assert_eq!(menu.items[0].label, "Open");
            drop(watcher);
            item.close().await.expect("close tray app connection");
            assert!(matches!(next_event().await, SystemEvent::TrayItemsChanged(items) if items.is_empty()));
            drop(cmd_tx);
            task.await.expect("watcher stopped");
        }).await.expect("private tray D-Bus lifecycle completed");
    }

    #[test]
    fn strips_dbusmenu_mnemonics() {
        assert_eq!(strip_mnemonic("_Quit"), "Quit");
        assert_eq!(strip_mnemonic("Open __Settings"), "Open _Settings");
    }

    #[test]
    fn parses_dbusmenu_toggles_icons_shortcuts_and_recursive_submenus() {
        let leaf = OwnedValue::try_from(Value::from((
            41i32,
            HashMap::from([
                ("label", Value::from("Deep Item")),
                ("toggle-type", Value::from("radio")),
                ("toggle-state", Value::from(1i32)),
            ]),
            Vec::<OwnedValue>::new(),
        )))
        .expect("leaf");

        let sub = OwnedValue::try_from(Value::from((
            20i32,
            HashMap::from([
                ("label", Value::from("_Profiles")),
                ("icon-name", Value::from("preferences-system")),
            ]),
            vec![leaf],
        )))
        .expect("submenu");

        let quit = OwnedValue::try_from(Value::from((
            30i32,
            HashMap::from([
                ("label", Value::from("_Quit")),
                ("icon-name", Value::from("application-exit")),
                (
                    "shortcut",
                    Value::from(vec![vec!["Control".to_string(), "q".to_string()]]),
                ),
                ("toggle-type", Value::from("checkmark")),
                ("toggle-state", Value::from(0i32)),
            ]),
            Vec::<OwnedValue>::new(),
        )))
        .expect("quit");

        let parsed = parse_dbusmenu_children(&[sub, quit]);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].label, "Profiles");
        assert_eq!(parsed[0].icon_name, "preferences-system");
        assert_eq!(parsed[0].children.len(), 1);
        assert_eq!(parsed[0].children[0].id, 41);
        assert_eq!(parsed[0].children[0].toggle_type, TrayMenuToggle::Radio);
        assert_eq!(parsed[0].children[0].toggle_state, 1);

        assert_eq!(parsed[1].label, "Quit");
        assert_eq!(parsed[1].icon_name, "application-exit");
        assert_eq!(parsed[1].shortcut.as_deref(), Some("Ctrl+Q"));
        assert_eq!(parsed[1].toggle_type, TrayMenuToggle::Check);
        assert_eq!(parsed[1].toggle_state, 0);
    }

    #[test]
    fn caps_dbusmenu_recursion_at_max_depth() {
        let mut node = OwnedValue::try_from(Value::from((
            6i32,
            HashMap::from([("label", Value::from("Level 6"))]),
            Vec::<OwnedValue>::new(),
        )))
        .expect("level 6");
        for level in (1..=5).rev() {
            node = OwnedValue::try_from(Value::from((
                level,
                HashMap::from([("label", Value::from(format!("Level {level}")))]),
                vec![node],
            )))
            .expect("nested node");
        }
        let parsed = parse_dbusmenu_children(&[node]);
        let mut depth = 0usize;
        let mut cur = parsed.as_slice();
        while let Some(first) = cur.first() {
            depth += 1;
            cur = first.children.as_slice();
        }
        assert_eq!(depth, MAX_DBUSMENU_DEPTH);
    }
}
