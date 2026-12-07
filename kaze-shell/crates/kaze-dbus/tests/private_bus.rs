use futures_util::StreamExt;
use kaze_dbus::{
    idle::{self, ScreenSaverService},
    notification::{self, NotificationService},
    zbus::{self, connection::Builder, Connection, Proxy},
};
use std::{
    error::Error,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

struct PrivateBus {
    daemon: Child,
    _directory: TempDir,
    address: String,
}

impl PrivateBus {
    fn start() -> Result<Self, Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("bus");
        let config = directory.path().join("dbus.conf");
        std::fs::write(&config, format!("<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>", socket.display()))?;
        let daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--nopidfile")
            .arg("--print-address=1")
            .arg("--config-file")
            .arg(config)
            .stdout(Stdio::piped())
            .spawn()?;
        let mut bus = Self {
            daemon,
            _directory: directory,
            address: String::new(),
        };
        let stdout = bus.daemon.stdout.take().ok_or("Missing daemon stdout")?;
        BufReader::new(stdout).read_line(&mut bus.address)?;
        bus.address = bus.address.trim().to_owned();
        if !bus.address.starts_with("unix:path=") {
            return Err("Missing private bus address".into());
        }
        Ok(bus)
    }

    fn builder(&self) -> zbus::Result<Builder<'_>> {
        Builder::address(self.address.as_str())
    }

    async fn connect(&self) -> zbus::Result<Connection> {
        self.builder()?.build().await
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _result = self.daemon.kill();
        let _result = self.daemon.wait();
    }
}

#[tokio::test]
async fn screensaver_tracks_disconnected_peers_across_paths() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let service = ScreenSaverService::start(bus.builder()?).await?;
    let owner = bus.connect().await?;
    let other = bus.connect().await?;
    let a = Proxy::new(&owner, idle::NAME, idle::PATHS[0], idle::NAME).await?;
    let b = Proxy::new(&other, idle::NAME, idle::PATHS[1], idle::NAME).await?;
    let mut count = service.state().subscribe();
    let first: u32 = a.call("Inhibit", &("first", "video")).await?;
    let second: u32 = a.call("Inhibit", &("second", "slides")).await?;
    let third: u32 = b.call("Inhibit", &("third", "audio")).await?;
    assert_ne!(first, third);
    assert_eq!(*count.borrow_and_update(), 3);
    assert!(b.call::<_, _, ()>("UnInhibit", &(first,)).await.is_err());
    a.call::<_, _, ()>("UnInhibit", &(second,)).await?;
    assert_eq!(*count.borrow_and_update(), 2);
    owner.request_name("org.example.Owner").await?;
    owner.release_name("org.example.Owner").await?;
    assert_eq!(*count.borrow_and_update(), 2);
    drop(a);
    owner.close().await?;
    tokio::time::timeout(Duration::from_secs(3), count.wait_for(|count| *count == 1)).await??;
    assert_eq!(
        service
            .state()
            .inhibitors()
            .await
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![third]
    );
    service.state().set_logind_inhibited("sleep:idle").await;
    assert_eq!(*count.borrow_and_update(), 2);
    b.call::<_, _, ()>("UnInhibit", &(third,)).await?;
    service
        .state()
        .set_logind_inhibited("sleep:handle-idle-key")
        .await;
    assert_eq!(*count.borrow(), 0);
    Ok(())
}

async fn notify(proxy: &Proxy<'_>, id: u32, text: &str, timeout: i32) -> zbus::Result<u32> {
    proxy
        .call(
            "Notify",
            &(
                "test",
                id,
                "icon",
                text,
                "body",
                vec!["open", "Open", "unpaired"],
                kaze_dbus::Properties::new(),
                timeout,
            ),
        )
        .await
}

#[tokio::test]
async fn notification_replacement_actions_and_expiration() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let service = NotificationService::start(bus.builder()?, Duration::from_secs(5)).await?;
    let first = bus.connect().await?;
    let second = bus.connect().await?;
    let a = Proxy::new(
        &first,
        notification::NAME,
        notification::PATH,
        notification::NAME,
    )
    .await?;
    let b = Proxy::new(
        &second,
        notification::NAME,
        notification::PATH,
        notification::NAME,
    )
    .await?;
    let id = notify(&a, 0, "long lived", 0).await?;
    assert_eq!(id, notify(&a, id, "replacement", 0).await?);
    assert_ne!(id, notify(&b, id, "other sender", 0).await?);
    assert!(b
        .call::<_, _, ()>("CloseNotification", &(id,))
        .await
        .is_err());
    let mut actions = a.receive_signal("ActionInvoked").await?;
    assert!(service.action(id, "not registered", "").await.is_err());
    service.action(id, "open", "token").await?;
    let invoked = tokio::time::timeout(Duration::from_secs(3), actions.next())
        .await?
        .ok_or("Missing action signal")?;
    assert_eq!(
        invoked.body().deserialize::<(u32, String)>()?,
        (id, "open".into())
    );
    assert_eq!(
        invoked.header().destination().map(|name| name.as_str()),
        first.unique_name().map(|name| name.as_str())
    );
    let mut closed = a.receive_signal("NotificationClosed").await?;
    let expiring = notify(&a, 0, "short lived", 15).await?;
    let expired = tokio::time::timeout(Duration::from_secs(3), closed.next())
        .await?
        .ok_or("Missing expiration signal")?;
    assert_eq!(expired.body().deserialize::<(u32, u32)>()?, (expiring, 1));
    assert_eq!(service.notifications().await.len(), 2);
    Ok(())
}

struct Item;

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn id(&self) -> &str {
        "fcitx"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "English"
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::fdo::Result<zbus::zvariant::ObjectPath<'static>> {
        Ok(zbus::zvariant::ObjectPath::try_from("/Menu").map_err(zbus::Error::from)?)
    }
}

struct Menu;
type WireLayout = (i32, kaze_dbus::Properties, Vec<zbus::zvariant::OwnedValue>);

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(out_args("revision", "layout"))]
    fn get_layout(
        &self,
        parent: i32,
        _depth: i32,
        _properties: Vec<String>,
    ) -> zbus::fdo::Result<(u32, WireLayout)> {
        use zbus::zvariant::{OwnedValue, Value};
        let children = vec![OwnedValue::try_from(Value::from((
            42i32,
            kaze_dbus::Properties::from([(
                "label".into(),
                OwnedValue::try_from(Value::from("Open")).map_err(zbus::Error::from)?,
            )]),
            Vec::<OwnedValue>::new(),
        )))
        .map_err(zbus::Error::from)?];
        Ok((3, (parent, kaze_dbus::Properties::new(), children)))
    }
}

#[tokio::test]
async fn tray_watcher_and_client_share_registration_and_read_menu() -> Result<(), Box<dyn Error>> {
    use kaze_dbus::tray::{fcitx_status::resolve_input_method, TrayService};
    let bus = PrivateBus::start()?;
    let _watcher = TrayService::start(bus.builder()?).await?;
    let tray = TrayService::start(bus.builder()?).await?;
    let service = bus
        .builder()?
        .serve_at("/Item", Item)?
        .serve_at("/Menu", Menu)?
        .build()
        .await?;
    let watcher = Proxy::new(
        &service,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await?;
    watcher
        .call::<_, _, ()>("RegisterStatusNotifierItem", &("/Item",))
        .await?;
    let list = tray.registered_items().await?;
    assert_eq!(list.len(), 1);
    let item = tray.item(&list[0])?;
    let info = item.info().await?;
    assert_eq!(
        resolve_input_method(std::slice::from_ref(&info)),
        Some("English")
    );
    let menu = item.menu(info.menu.ok_or("Missing menu path")?);
    let (revision, layout) = menu.layout(0, 2).await?;
    assert_eq!(revision, 3);
    assert_eq!(layout.children.len(), 1);
    assert_eq!(layout.children[0].id, 42);
    assert_eq!(layout.children[0].label, "Open");
    drop(watcher);
    let name = service
        .unique_name()
        .ok_or("Unregistered connection")?
        .as_str()
        .to_owned();
    let observer = bus.connect().await?;
    let watcher = Proxy::new(
        &observer,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await?;
    let mut observer = watcher
        .receive_signal("StatusNotifierItemUnregistered")
        .await?;
    service.close().await?;
    let removed = tokio::time::timeout(Duration::from_secs(3), observer.next())
        .await?
        .ok_or("Missing item removal signal")?;
    assert_eq!(
        removed.body().deserialize::<String>()?,
        format!("{name}/Item")
    );
    assert!(tray.registered_items().await?.is_empty());
    Ok(())
}

struct LoginManager {
    block: String,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl LoginManager {
    #[zbus(property)]
    fn block_inhibited(&self) -> &str {
        &self.block
    }

    #[zbus(property)]
    fn set_block_inhibited(&mut self, value: String) {
        self.block = value;
    }

    #[zbus(signal)]
    async fn prepare_for_sleep(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        preparing: bool,
    ) -> zbus::Result<()>;
}

#[tokio::test]
async fn tray_bus_only_registration_discovers_default_ayatana_and_both_paths(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::tray::TrayService;
    for (mode, paths) in [
        ("default", vec!["/StatusNotifierItem"]),
        ("ayatana", vec!["/org/ayatana/NotificationItem"]),
        (
            "both",
            vec!["/StatusNotifierItem", "/org/ayatana/NotificationItem"],
        ),
    ] {
        let bus = PrivateBus::start()?;
        let _watcher = TrayService::start(bus.builder()?).await?;
        let mut builder = bus.builder()?;
        if mode != "ayatana" {
            builder = builder.serve_at("/StatusNotifierItem", Item)?;
        }
        if mode != "default" {
            builder = builder.serve_at("/org/ayatana/NotificationItem", Item)?;
        }
        let item = builder
            .name("org.example.StatusNotifierItem")?
            .build()
            .await?;
        let watcher = Proxy::new(
            &item,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .await?;
        watcher
            .call::<_, _, ()>(
                "RegisterStatusNotifierItem",
                &("org.example.StatusNotifierItem",),
            )
            .await?;
        let registered: Vec<String> = watcher
            .get_property("RegisteredStatusNotifierItems")
            .await?;
        assert_eq!(registered.len(), paths.len(), "mode: {mode}");
        for path in paths {
            assert!(registered.contains(&format!("org.example.StatusNotifierItem{path}")));
        }
    }
    Ok(())
}

#[tokio::test]
async fn logind_idle_state_and_sleep_signal_are_event_driven() -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        idle::screensaver_poll_source::monitor_logind, logind::LogindService, SystemBus,
    };
    let bus = PrivateBus::start()?;
    let login = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/login1",
            LoginManager {
                block: "idle:sleep".into(),
            },
        )?
        .name("org.freedesktop.login1")?
        .build()
        .await?;
    let bus = SystemBus::from_connection(bus.connect().await?);
    let logind = LogindService::new(bus.clone());
    let mut sleep = Box::pin(logind.prepare_for_sleep().await?);
    let target = logind.manager().await?;
    let reference = login
        .object_server()
        .interface::<_, LoginManager>("/org/freedesktop/login1")
        .await?;
    LoginManager::prepare_for_sleep(reference.signal_emitter(), true).await?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), sleep.next()).await?,
        Some(true)
    );
    let saver = idle::ScreenSaver::default();
    let mut changes = saver.subscribe();
    let monitor = {
        let saver = saver.clone();
        let bus = bus.clone();
        tokio::spawn(async move { monitor_logind(&bus, &saver).await })
    };
    tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|count| *count == 1),
    )
    .await??;
    target.set_property("BlockInhibited", "sleep").await?;
    tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|count| *count == 0),
    )
    .await??;
    target.set_property("BlockInhibited", "idle").await?;
    tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|count| *count == 1),
    )
    .await??;
    login.release_name("org.freedesktop.login1").await?;
    tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|count| *count == 0),
    )
    .await??;
    monitor.abort();
    Ok(())
}

#[tokio::test]
async fn shared_session_connection_hosts_notifications_screensaver_and_tray(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{tray, Properties};
    let bus = PrivateBus::start()?;
    let shared = bus.connect().await?;
    let _ = shared.object_server();
    tokio::task::yield_now().await;

    let notifications =
        notification::NotificationService::start_on(shared.clone(), Duration::from_secs(30))
            .await?;
    let saver = idle::ScreenSaverService::start_on(shared.clone()).await?;
    let tray = tray::TrayService::start_on(shared.clone()).await?;

    let client = bus.connect().await?;
    let notif_proxy = zbus::Proxy::new(
        &client,
        notification::NAME,
        notification::PATH,
        notification::NAME,
    )
    .await?;
    let id: u32 = notif_proxy
        .call(
            "Notify",
            &(
                "shared-test",
                0u32,
                "",
                "Shared",
                "Body",
                Vec::<String>::new(),
                Properties::new(),
                -1i32,
            ),
        )
        .await?;
    assert!(id > 0);
    assert_eq!(notifications.notifications().await.len(), 1);

    let saver_proxy = zbus::Proxy::new(&client, idle::NAME, idle::PATHS[0], idle::NAME).await?;
    let cookie: u32 = saver_proxy.call("Inhibit", &("test", "shared")).await?;
    assert!(cookie > 0);
    assert_eq!(saver.state().inhibitors().await.len(), 1);
    saver_proxy
        .call::<_, _, ()>("UnInhibit", &(cookie,))
        .await?;
    assert_eq!(saver.state().inhibitors().await.len(), 0);

    assert!(tray.registered_items().await?.is_empty());
    Ok(())
}
