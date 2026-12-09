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

struct MockPowerProfiles {
    active: String,
}

#[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
impl MockPowerProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> &str {
        &self.active
    }

    #[zbus(property)]
    fn set_active_profile(&mut self, value: String) {
        self.active = value;
    }

    #[zbus(property)]
    fn performance_inhibited(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn profiles(&self) -> Vec<kaze_dbus::Properties> {
        ["power-saver", "balanced", "performance"]
            .into_iter()
            .filter_map(|name| {
                let val =
                    zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from(name)).ok()?;
                Some(kaze_dbus::Properties::from([("Profile".to_owned(), val)]))
            })
            .collect()
    }
}

struct MockBluezAgentManager {
    registered: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl MockBluezAgentManager {
    fn register_agent(
        &self,
        _agent: zbus::zvariant::ObjectPath<'_>,
        _capability: &str,
    ) -> zbus::fdo::Result<()> {
        self.registered
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn request_default_agent(
        &self,
        _agent: zbus::zvariant::ObjectPath<'_>,
    ) -> zbus::fdo::Result<()> {
        Ok(())
    }

    fn unregister_agent(&self, _agent: zbus::zvariant::ObjectPath<'_>) -> zbus::fdo::Result<()> {
        Ok(())
    }
}

struct MockPolkitAuthority {
    registered: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl MockPolkitAuthority {
    fn register_authentication_agent(
        &self,
        _subject: (String, kaze_dbus::Properties),
        _locale: &str,
        object_path: &str,
    ) -> zbus::fdo::Result<()> {
        if zbus::zvariant::ObjectPath::try_from(object_path).is_err() {
            return Err(zbus::fdo::Error::InvalidArgs(
                "invalid agent object path".into(),
            ));
        }
        self.registered
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn unregister_authentication_agent(
        &self,
        _subject: (String, kaze_dbus::Properties),
        _object_path: &str,
    ) -> zbus::fdo::Result<()> {
        Ok(())
    }
}

struct MockNmAgentManager {
    registered: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.AgentManager")]
impl MockNmAgentManager {
    fn register_with_capabilities(&self, _identifier: &str, _caps: u32) -> zbus::fdo::Result<()> {
        self.registered
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn unregister(&self) -> zbus::fdo::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn power_profiles_and_bluetooth_agent_recover_across_daemon_restart(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        bluetooth::bluetooth_agent::BluetoothAgent,
        network::network_secret_agent::NetworkSecretAgent,
        polkit::{polkit_agent::PolkitAgent, polkit_session_support::AgentSubject},
        power::power_profiles_service::PowerProfilesService,
        SessionBus, SystemBus,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let bus = PrivateBus::start()?;
    let client = bus.connect().await?;
    let _ = client.object_server();
    tokio::task::yield_now().await;

    let daemon1 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/UPower/PowerProfiles",
            MockPowerProfiles {
                active: "balanced".to_owned(),
            },
        )?
        .name("org.freedesktop.UPower.PowerProfiles")?
        .build()
        .await?;

    let profiles = PowerProfilesService::new(SystemBus::from_connection(client.clone()));
    let snap1 = profiles.snapshot().await?;
    assert_eq!(snap1.active, "balanced");
    assert_eq!(snap1.available.len(), 3);

    daemon1.close().await?;
    assert!(profiles.snapshot().await.is_err());

    let daemon2 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/UPower/PowerProfiles",
            MockPowerProfiles {
                active: "performance".to_owned(),
            },
        )?
        .name("org.freedesktop.UPower.PowerProfiles")?
        .build()
        .await?;

    let mut changes = Box::pin(profiles.changes().await?);
    let snap2 = profiles.snapshot().await?;
    assert_eq!(snap2.active, "performance");
    profiles.set_active("power-saver").await?;
    let (changed, _) = tokio::time::timeout(Duration::from_secs(3), changes.next())
        .await?
        .ok_or("Missing PowerProfiles PropertiesChanged signal after restart")?;
    assert!(changed.contains_key("ActiveProfile"));
    daemon2.close().await?;

    let reg1 = Arc::new(AtomicUsize::new(0));
    let bt1 = bus
        .builder()?
        .serve_at(
            "/org/bluez",
            MockBluezAgentManager {
                registered: Arc::clone(&reg1),
            },
        )?
        .name("org.bluez")?
        .build()
        .await?;
    let (agent1, _rx1) = BluetoothAgent::start_on(client.clone(), true).await?;
    assert_eq!(reg1.load(Ordering::SeqCst), 1);

    bt1.close().await?;
    let _ = agent1.stop().await;

    let reg2 = Arc::new(AtomicUsize::new(0));
    let bt2 = bus
        .builder()?
        .serve_at(
            "/org/bluez",
            MockBluezAgentManager {
                registered: Arc::clone(&reg2),
            },
        )?
        .name("org.bluez")?
        .build()
        .await?;
    let (agent2, _rx2) = BluetoothAgent::start_on(client.clone(), true).await?;
    assert_eq!(reg2.load(Ordering::SeqCst), 1);
    let _ = agent2.stop().await;
    bt2.close().await?;

    let pk_reg1 = Arc::new(AtomicUsize::new(0));
    let pk1 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/PolicyKit1/Authority",
            MockPolkitAuthority {
                registered: Arc::clone(&pk_reg1),
            },
        )?
        .name("org.freedesktop.PolicyKit1")?
        .build()
        .await?;
    let (pk_agent1, _pk_rx1) =
        PolkitAgent::start_on(client.clone(), AgentSubject::User(1000), "en_US.UTF-8").await?;
    assert_eq!(pk_reg1.load(Ordering::SeqCst), 1);

    pk1.close().await?;
    let _ = pk_agent1.stop().await;

    let pk_reg2 = Arc::new(AtomicUsize::new(0));
    let pk2 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/PolicyKit1/Authority",
            MockPolkitAuthority {
                registered: Arc::clone(&pk_reg2),
            },
        )?
        .name("org.freedesktop.PolicyKit1")?
        .build()
        .await?;
    let (pk_agent2, _pk_rx2) =
        PolkitAgent::start_on(client.clone(), AgentSubject::User(1000), "en_US.UTF-8").await?;
    assert_eq!(pk_reg2.load(Ordering::SeqCst), 1);
    let _ = pk_agent2.stop().await;
    pk2.close().await?;

    let nm_reg1 = Arc::new(AtomicUsize::new(0));
    let nm1 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/NetworkManager/AgentManager",
            MockNmAgentManager {
                registered: Arc::clone(&nm_reg1),
            },
        )?
        .name("org.freedesktop.NetworkManager")?
        .build()
        .await?;
    let (nm_agent1, _nm_rx1) =
        NetworkSecretAgent::start_on(client.clone(), SessionBus::from_connection(client.clone()))
            .await?;
    assert_eq!(nm_reg1.load(Ordering::SeqCst), 1);

    nm1.close().await?;
    let _ = nm_agent1.stop().await;

    let nm_reg2 = Arc::new(AtomicUsize::new(0));
    let nm2 = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/NetworkManager/AgentManager",
            MockNmAgentManager {
                registered: Arc::clone(&nm_reg2),
            },
        )?
        .name("org.freedesktop.NetworkManager")?
        .build()
        .await?;
    let (nm_agent2, _nm_rx2) =
        NetworkSecretAgent::start_on(client.clone(), SessionBus::from_connection(client.clone()))
            .await?;
    assert_eq!(nm_reg2.load(Ordering::SeqCst), 1);
    let _ = nm_agent2.stop().await;
    nm2.close().await?;
    Ok(())
}

struct MockUPower {
    on_battery: bool,
}

#[zbus::interface(name = "org.freedesktop.UPower")]
impl MockUPower {
    #[zbus(property)]
    fn on_battery(&self) -> bool {
        self.on_battery
    }

    fn get_display_device(&self) -> zbus::fdo::Result<zbus::zvariant::OwnedObjectPath> {
        zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/UPower/devices/DisplayDevice")
            .map_err(|err| zbus::fdo::Error::Failed(err.to_string()))
    }

    fn enumerate_devices(&self) -> zbus::fdo::Result<Vec<zbus::zvariant::OwnedObjectPath>> {
        Ok(vec![zbus::zvariant::OwnedObjectPath::try_from(
            "/org/freedesktop/UPower/devices/DisplayDevice",
        )
        .map_err(|err| zbus::fdo::Error::Failed(err.to_string()))?])
    }
}

struct MockUPowerDevice {
    percentage: f64,
    state: u32,
}

#[zbus::interface(name = "org.freedesktop.UPower.Device")]
impl MockUPowerDevice {
    #[zbus(property)]
    fn percentage(&self) -> f64 {
        self.percentage
    }

    #[zbus(property)]
    fn set_percentage(&mut self, value: f64) {
        self.percentage = value;
    }

    #[zbus(property)]
    fn state(&self) -> u32 {
        self.state
    }

    #[zbus(property, name = "Type")]
    fn device_type(&self) -> u32 {
        2
    }

    #[zbus(property)]
    fn power_supply(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn is_present(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn upower_service_and_name_owner_changed_recover_across_daemon_restart(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{upower::upower_service::UPowerService, SystemBus};

    let bus = PrivateBus::start()?;
    let client = bus.connect().await?;
    let dbus = zbus::fdo::DBusProxy::new(&client).await?;
    let mut owner_changes = Box::pin(
        dbus.receive_name_owner_changed_with_args(&[(0, "org.freedesktop.UPower")])
            .await?,
    );

    let up1 = bus
        .builder()?
        .serve_at("/org/freedesktop/UPower", MockUPower { on_battery: true })?
        .serve_at(
            "/org/freedesktop/UPower/devices/DisplayDevice",
            MockUPowerDevice {
                percentage: 75.0,
                state: 2,
            },
        )?
        .name("org.freedesktop.UPower")?
        .build()
        .await?;

    let ev_acquired1 = tokio::time::timeout(Duration::from_secs(3), owner_changes.next())
        .await?
        .ok_or("Missing initial UPower NameOwnerChanged signal")?;
    assert!(ev_acquired1
        .args()?
        .new_owner
        .as_ref()
        .is_some_and(|o| !o.as_str().is_empty()));

    let upower = UPowerService::new(SystemBus::from_connection(client.clone()));
    let snap1 = upower.snapshot().await?;
    assert!(snap1.on_battery);
    assert_eq!(snap1.display.as_ref().map(|d| d.percentage), Some(75.0));

    up1.close().await?;
    let ev_lost = tokio::time::timeout(Duration::from_secs(3), owner_changes.next())
        .await?
        .ok_or("Missing UPower owner-loss signal")?;
    assert!(ev_lost
        .args()?
        .new_owner
        .as_ref()
        .is_none_or(|o| o.as_str().is_empty()));
    assert!(upower.snapshot().await.is_err());

    let up2 = bus
        .builder()?
        .serve_at("/org/freedesktop/UPower", MockUPower { on_battery: false })?
        .serve_at(
            "/org/freedesktop/UPower/devices/DisplayDevice",
            MockUPowerDevice {
                percentage: 92.0,
                state: 1,
            },
        )?
        .name("org.freedesktop.UPower")?
        .build()
        .await?;

    let ev_acquired2 = tokio::time::timeout(Duration::from_secs(3), owner_changes.next())
        .await?
        .ok_or("Missing UPower restart owner-acquire signal")?;
    assert!(ev_acquired2
        .args()?
        .new_owner
        .as_ref()
        .is_some_and(|o| !o.as_str().is_empty()));

    let mut changes = Box::pin(upower.changes().await?);
    let snap2 = upower.snapshot().await?;
    assert!(!snap2.on_battery);
    assert_eq!(snap2.display.as_ref().map(|d| d.percentage), Some(92.0));

    let iface_ref = up2
        .object_server()
        .interface::<_, MockUPowerDevice>("/org/freedesktop/UPower/devices/DisplayDevice")
        .await?;
    {
        let mut iface = iface_ref.get_mut().await;
        iface.percentage = 95.0;
        iface.percentage_changed(iface_ref.signal_emitter()).await?;
    }
    let _msg = tokio::time::timeout(Duration::from_secs(3), changes.next())
        .await?
        .ok_or("Missing UPower PropertiesChanged signal after restart")?;
    let snap3 = upower.snapshot().await?;
    assert_eq!(snap3.display.as_ref().map(|d| d.percentage), Some(95.0));

    up2.close().await?;
    Ok(())
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.login1")]
enum MockLogindError {
    #[zbus(name = "NoSessionForPID")]
    NoSessionForPid(String),
    #[zbus(name = "NoSuchUser")]
    NoSuchUser(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

struct MockLogindManager {
    session_pid: u32,
    deny_pid: u32,
    user_path: Option<String>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl MockLogindManager {
    #[zbus(name = "GetSessionByPID")]
    fn get_session_by_pid(
        &self,
        pid: u32,
    ) -> Result<zbus::zvariant::OwnedObjectPath, MockLogindError> {
        if pid == self.session_pid {
            return Ok(zbus::zvariant::OwnedObjectPath::try_from(
                "/org/freedesktop/login1/session/_37",
            )
            .expect("valid session object path"));
        }
        if pid == self.deny_pid {
            return Err(MockLogindError::Bus(zbus::Error::FDO(Box::new(
                zbus::fdo::Error::AccessDenied("permission denied".into()),
            ))));
        }
        Err(MockLogindError::NoSessionForPid(format!(
            "PID {pid} does not belong to any known session"
        )))
    }

    fn get_user(&self, uid: u32) -> Result<zbus::zvariant::OwnedObjectPath, MockLogindError> {
        if let Some(ref path) = self.user_path {
            Ok(zbus::zvariant::OwnedObjectPath::try_from(path.as_str())
                .expect("valid user object path"))
        } else {
            Err(MockLogindError::NoSuchUser(format!("No user {uid} known")))
        }
    }
}

struct MockLogindSession {
    id: String,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl MockLogindSession {
    #[zbus(property)]
    fn id(&self) -> &str {
        &self.id
    }
}

struct MockLogindUser {
    display_id: String,
    display_path: String,
}

#[zbus::interface(name = "org.freedesktop.login1.User")]
impl MockLogindUser {
    #[zbus(property)]
    fn display(&self) -> (String, zbus::zvariant::OwnedObjectPath) {
        (
            self.display_id.clone(),
            zbus::zvariant::OwnedObjectPath::try_from(self.display_path.as_str())
                .expect("valid display path"),
        )
    }
}

struct RecordingPolkitAuthority {
    subjects: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl RecordingPolkitAuthority {
    fn register_authentication_agent(
        &self,
        subject: (String, kaze_dbus::Properties),
        _locale: &str,
        _object_path: &str,
    ) -> zbus::fdo::Result<()> {
        let detail = if subject.0 == "unix-session" {
            subject
                .1
                .get("session-id")
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or("")
                .to_owned()
        } else {
            subject
                .1
                .get("uid")
                .and_then(|v| u32::try_from(v).ok())
                .map(|uid| uid.to_string())
                .unwrap_or_default()
        };
        if let Ok(mut guard) = self.subjects.lock() {
            guard.push((subject.0, detail));
        }
        Ok(())
    }

    fn unregister_authentication_agent(
        &self,
        _subject: (String, kaze_dbus::Properties),
        _object_path: &str,
    ) -> zbus::fdo::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn polkit_agent_resolves_systemd_user_display_session_and_user_fallback(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        logind::LogindService,
        polkit::{polkit_agent::PolkitAgent, polkit_session_support::AgentSubject},
        SystemBus,
    };
    use std::sync::{Arc, Mutex};

    let bus = PrivateBus::start()?;
    let client = bus.connect().await?;
    let system_bus = SystemBus::from_connection(client.clone());

    let subjects = Arc::new(Mutex::new(Vec::new()));
    let polkit_daemon = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/PolicyKit1/Authority",
            RecordingPolkitAuthority {
                subjects: Arc::clone(&subjects),
            },
        )?
        .name("org.freedesktop.PolicyKit1")?
        .build()
        .await?;

    let logind_display = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/login1",
            MockLogindManager {
                session_pid: 4242,
                deny_pid: 9999,
                user_path: Some("/org/freedesktop/login1/user/_1000".into()),
            },
        )?
        .serve_at(
            "/org/freedesktop/login1/session/_37",
            MockLogindSession { id: "7".into() },
        )?
        .serve_at(
            "/org/freedesktop/login1/user/_1000",
            MockLogindUser {
                display_id: "2".into(),
                display_path: "/org/freedesktop/login1/session/_32".into(),
            },
        )?
        .name("org.freedesktop.login1")?
        .build()
        .await?;

    let direct = AgentSubject::resolve_from_logind(system_bus.clone(), 4242, 1000).await?;
    assert_eq!(direct, AgentSubject::Session("7".into()));

    let via_display = AgentSubject::resolve_from_logind(system_bus.clone(), 535707, 1000).await?;
    assert_eq!(via_display, AgentSubject::Session("2".into()));

    let logind_svc = LogindService::new(system_bus.clone());
    let resolved_path = logind_svc
        .session_path_for_pid_or_user(535707, 1000)
        .await?;
    assert_eq!(
        resolved_path.as_str(),
        "/org/freedesktop/login1/session/_32"
    );

    let (agent_session, _rx1) = PolkitAgent::start_on(client.clone(), via_display, "C").await?;
    agent_session.stop().await?;

    let denied = AgentSubject::resolve_from_logind(system_bus.clone(), 9999, 1000).await;
    assert!(denied.is_err());

    logind_display.close().await?;

    let logind_no_display = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/login1",
            MockLogindManager {
                session_pid: 4242,
                deny_pid: 9999,
                user_path: Some("/org/freedesktop/login1/user/_1000".into()),
            },
        )?
        .serve_at(
            "/org/freedesktop/login1/user/_1000",
            MockLogindUser {
                display_id: String::new(),
                display_path: "/".into(),
            },
        )?
        .name("org.freedesktop.login1")?
        .build()
        .await?;

    let via_user = AgentSubject::resolve_from_logind(system_bus.clone(), 535707, 1000).await?;
    assert_eq!(via_user, AgentSubject::User(1000));

    let (agent_user, _rx2) = PolkitAgent::start_on(client.clone(), via_user, "C").await?;
    agent_user.stop().await?;

    logind_no_display.close().await?;
    polkit_daemon.close().await?;

    let recorded = subjects.lock().expect("subjects lock").clone();
    assert_eq!(
        recorded,
        vec![
            ("unix-session".into(), "2".into()),
            ("unix-user".into(), "1000".into()),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn screensaver_and_tray_enforce_caps_and_secret_agent_preserves_eap_identity(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        bluetooth::bluetooth_agent::PairingResponse,
        network::{
            network_secret_agent::NetworkSecretAgent, network_secret_keyring::Secrets, Settings,
        },
        tray::TrayService,
        SessionBus,
    };
    use kaze_security::SecureBuffer;
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    let pin_dbg = format!("{:?}", PairingResponse::Pin("123456".into()));
    assert!(!pin_dbg.contains("123456"));
    assert!(pin_dbg.contains("REDACTED"));

    let bus = PrivateBus::start()?;
    let saver = ScreenSaverService::start(bus.builder()?).await?;
    let client = bus.connect().await?;
    let saver_proxy = Proxy::new(&client, idle::NAME, idle::PATHS[0], idle::NAME).await?;
    let big = "x".repeat(1024);
    let first: u32 = saver_proxy.call("Inhibit", &(&big, &big)).await?;
    let map = saver.state().inhibitors().await;
    let entry = map.get(&first).ok_or("missing inhibitor")?;
    assert_eq!(entry.application.len(), 256);
    assert_eq!(entry.reason.len(), 256);
    for idx in 1..1024usize {
        let _: u32 = saver_proxy
            .call("Inhibit", &(format!("a{idx}"), "reason"))
            .await?;
    }
    assert!(saver_proxy
        .call::<_, _, u32>("Inhibit", &("overflow", "reason"))
        .await
        .is_err());
    drop(saver);

    let tray = TrayService::start(bus.builder()?).await?;
    let tray_client = bus.connect().await?;
    let watcher_proxy = Proxy::new(
        &tray_client,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await?;
    for idx in 0..256usize {
        watcher_proxy
            .call::<_, _, ()>("RegisterStatusNotifierItem", &(format!("/Item{idx}"),))
            .await?;
    }
    assert!(watcher_proxy
        .call::<_, _, ()>("RegisterStatusNotifierItem", &("/ItemOverflow",))
        .await
        .is_err());
    drop(tray);

    struct MockNmAgentManager;
    #[zbus::interface(name = "org.freedesktop.NetworkManager.AgentManager")]
    impl MockNmAgentManager {
        fn register_with_capabilities(&self, _id: &str, _caps: u32) {}
        fn unregister(&self) {}
    }

    let nm_conn = bus
        .builder()?
        .serve_at(
            "/org/freedesktop/NetworkManager/AgentManager",
            MockNmAgentManager,
        )?
        .name("org.freedesktop.NetworkManager")?
        .build()
        .await?;
    let session_bus = SessionBus::from_connection(bus.connect().await?);
    let agent_conn = bus.connect().await?;
    let agent_unique = agent_conn
        .unique_name()
        .ok_or("missing unique name")?
        .as_str()
        .to_owned();
    let (agent, mut rx) = NetworkSecretAgent::start_on(agent_conn, session_bus).await?;

    let nm_to_agent = Proxy::new(
        &nm_conn,
        agent_unique.as_str(),
        "/org/freedesktop/NetworkManager/SecretAgent",
        "org.freedesktop.NetworkManager.SecretAgent",
    )
    .await?;
    let mut settings: Settings = HashMap::new();
    settings.insert(
        "connection".into(),
        HashMap::from([
            (
                "uuid".into(),
                OwnedValue::try_from(Value::from("eap-uuid-1"))?,
            ),
            ("id".into(), OwnedValue::try_from(Value::from("CorpWiFi"))?),
        ]),
    );
    let conn_path = OwnedObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/1")?;

    let responder = tokio::spawn(async move {
        let req = rx.recv().await.ok_or("missing eap secret request")?;
        let mut secrets = Secrets::new();
        secrets.insert("identity".into(), SecureBuffer::from_bytes(b"alice@corp"));
        secrets.insert("password".into(), SecureBuffer::from_bytes(b"s3cr3t"));
        let _ = req.response.send(Some(secrets));
        Ok::<(), &'static str>(())
    });

    let reply: Settings = nm_to_agent
        .call(
            "GetSecrets",
            &(settings, conn_path, "802-1x", Vec::<String>::new(), 1u32),
        )
        .await?;
    responder.await??;
    let eap = reply.get("802-1x").ok_or("missing 802-1x setting")?;
    assert_eq!(
        eap.get("identity").and_then(|v| <&str>::try_from(v).ok()),
        Some("alice@corp")
    );
    assert_eq!(
        eap.get("password").and_then(|v| <&str>::try_from(v).ok()),
        Some("s3cr3t")
    );

    agent.stop().await?;
    nm_conn.close().await?;
    Ok(())
}

#[tokio::test]
async fn agents_recover_on_cancel_and_stop_and_hung_tray_register_times_out(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        bluetooth::bluetooth_agent::{BluetoothAgent, PairingEvent},
        network::{
            network_secret_agent::NetworkSecretAgent, network_secret_keyring::Secrets, Settings,
        },
        polkit::{
            polkit_agent::{PolkitAgent, UserResponse},
            polkit_session_support::AgentSubject,
        },
        tray::TrayService,
        SessionBus,
    };
    use kaze_security::SecureBuffer;
    use std::collections::HashMap;
    use std::time::Instant;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    let bus = PrivateBus::start()?;

    struct MockNm;
    #[zbus::interface(name = "org.freedesktop.NetworkManager.AgentManager")]
    impl MockNm {
        fn register_with_capabilities(&self, _id: &str, _caps: u32) {}
        fn unregister(&self) {}
    }
    let nm_conn = bus
        .builder()?
        .serve_at("/org/freedesktop/NetworkManager/AgentManager", MockNm)?
        .name("org.freedesktop.NetworkManager")?
        .build()
        .await?;
    let nm_agent_conn = bus.connect().await?;
    let nm_agent_unique = nm_agent_conn
        .unique_name()
        .ok_or("missing unique name")?
        .as_str()
        .to_owned();
    let (nm_agent, mut nm_rx) = NetworkSecretAgent::start_on(
        nm_agent_conn,
        SessionBus::from_connection(bus.connect().await?),
    )
    .await?;
    let nm_proxy = Proxy::new(
        &nm_conn,
        nm_agent_unique.clone(),
        "/org/freedesktop/NetworkManager/SecretAgent",
        "org.freedesktop.NetworkManager.SecretAgent",
    )
    .await?;

    let mut settings: Settings = HashMap::new();
    settings.insert(
        "connection".into(),
        HashMap::from([
            ("uuid".into(), OwnedValue::try_from(Value::from("wifi-1"))?),
            ("id".into(), OwnedValue::try_from(Value::from("HomeWiFi"))?),
        ]),
    );
    let conn_path = OwnedObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/2")?;

    let nm_proxy_first = nm_proxy.clone();
    let settings_first = settings.clone();
    let path_first = conn_path.clone();
    let first_call = tokio::spawn(async move {
        nm_proxy_first
            .call::<_, _, Settings>(
                "GetSecrets",
                &(
                    settings_first,
                    path_first,
                    "802-11-wireless-security",
                    Vec::<String>::new(),
                    1u32,
                ),
            )
            .await
    });
    let req1 = tokio::time::timeout(Duration::from_secs(3), nm_rx.recv())
        .await?
        .ok_or("missing first secret request")?;
    nm_proxy
        .call::<_, _, ()>(
            "CancelGetSecrets",
            &(conn_path.clone(), "802-11-wireless-security"),
        )
        .await?;
    assert!(
        tokio::time::timeout(Duration::from_secs(2), req1.closed)
            .await
            .is_ok(),
        "CancelGetSecrets must close SecretRequest.closed"
    );
    assert!(tokio::time::timeout(Duration::from_secs(2), first_call)
        .await??
        .is_err());

    let responder = tokio::spawn(async move {
        let req2 = nm_rx.recv().await.ok_or("missing second secret request")?;
        let mut secrets = Secrets::new();
        secrets.insert("psk".into(), SecureBuffer::from_bytes(b"hunter22"));
        let _ = req2.response.send(Some(secrets));
        Ok::<(), &'static str>(())
    });
    let second_reply: Settings = tokio::time::timeout(
        Duration::from_secs(3),
        nm_proxy.call(
            "GetSecrets",
            &(
                settings,
                conn_path,
                "802-11-wireless-security",
                Vec::<String>::new(),
                1u32,
            ),
        ),
    )
    .await??;
    responder.await??;
    assert_eq!(
        second_reply
            .get("802-11-wireless-security")
            .and_then(|s| s.get("psk"))
            .and_then(|v| <&str>::try_from(v).ok()),
        Some("hunter22")
    );
    nm_agent.stop().await?;
    nm_conn.close().await?;

    struct MockPk;
    #[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
    impl MockPk {
        fn register_authentication_agent(
            &self,
            _subject: (String, HashMap<String, OwnedValue>),
            _locale: &str,
            _object_path: &str,
        ) {
        }
        fn unregister_authentication_agent(
            &self,
            _subject: (String, HashMap<String, OwnedValue>),
            _object_path: &str,
        ) {
        }
    }
    let pk_conn = bus
        .builder()?
        .serve_at("/org/freedesktop/PolicyKit1/Authority", MockPk)?
        .name("org.freedesktop.PolicyKit1")?
        .build()
        .await?;
    let pk_agent_conn = bus.connect().await?;
    let pk_agent_unique = pk_agent_conn
        .unique_name()
        .ok_or("missing unique name")?
        .as_str()
        .to_owned();
    let (pk_agent, mut pk_rx) =
        PolkitAgent::start_on(pk_agent_conn, AgentSubject::User(1000), "en_US.UTF-8").await?;
    let pk_proxy = Proxy::new(
        &pk_conn,
        pk_agent_unique.clone(),
        "/org/kaze_shell/PolkitAuthenticationAgent",
        "org.freedesktop.PolicyKit1.AuthenticationAgent",
    )
    .await?;

    let identities = vec![(
        "unix-user".to_owned(),
        HashMap::from([("uid".to_owned(), OwnedValue::from(1000u32))]),
    )];
    let pk_proxy_first = pk_proxy.clone();
    let ids_first = identities.clone();
    let pk_first = tokio::spawn(async move {
        pk_proxy_first
            .call::<_, _, ()>(
                "BeginAuthentication",
                &(
                    "org.example.action",
                    "Auth required",
                    "dialog-password",
                    HashMap::<String, String>::new(),
                    "cookie-1",
                    ids_first,
                ),
            )
            .await
    });
    let pk_req1 = tokio::time::timeout(Duration::from_secs(3), pk_rx.recv())
        .await?
        .ok_or("missing first polkit request")?;
    pk_proxy
        .call::<_, _, ()>("CancelAuthentication", &("cookie-1",))
        .await?;
    assert!(!tokio::time::timeout(Duration::from_secs(2), pk_req1.closed).await??);
    assert!(tokio::time::timeout(Duration::from_secs(2), pk_first)
        .await??
        .is_err());

    let pk_second = tokio::spawn(async move {
        pk_proxy
            .call::<_, _, ()>(
                "BeginAuthentication",
                &(
                    "org.example.action",
                    "Auth required 2",
                    "dialog-password",
                    HashMap::<String, String>::new(),
                    "cookie-2",
                    identities,
                ),
            )
            .await
    });
    let pk_req2 = tokio::time::timeout(Duration::from_secs(3), pk_rx.recv())
        .await?
        .ok_or("missing second polkit request after cancel")?;
    let _ = pk_req2.response.send(UserResponse::Cancel).await;
    assert!(tokio::time::timeout(Duration::from_secs(2), pk_second)
        .await??
        .is_err());
    pk_agent.stop().await?;
    pk_conn.close().await?;

    struct MockBt;
    #[zbus::interface(name = "org.bluez.AgentManager1")]
    impl MockBt {
        fn register_agent(&self, _path: zbus::zvariant::ObjectPath<'_>, _cap: &str) {}
        fn request_default_agent(&self, _path: zbus::zvariant::ObjectPath<'_>) {}
        fn unregister_agent(&self, _path: zbus::zvariant::ObjectPath<'_>) {}
    }
    let bt_conn = bus
        .builder()?
        .serve_at("/org/bluez", MockBt)?
        .name("org.bluez")?
        .build()
        .await?;
    let bt_agent_conn = bus.connect().await?;
    let bt_agent_unique = bt_agent_conn
        .unique_name()
        .ok_or("missing unique name")?
        .as_str()
        .to_owned();
    let (bt_agent, mut bt_rx) = BluetoothAgent::start_on(bt_agent_conn, false).await?;
    let bt_proxy = Proxy::new(
        &bt_conn,
        bt_agent_unique.clone(),
        "/org/kaze_shell/BluetoothAgent",
        "org.bluez.Agent1",
    )
    .await?;
    let bt_call = tokio::spawn(async move {
        let dev = OwnedObjectPath::try_from("/org/bluez/hci0/dev_11_22_33_44_55_66")?;
        bt_proxy
            .call::<_, _, ()>("RequestConfirmation", &(dev, 123456u32))
            .await
    });
    let ev = tokio::time::timeout(Duration::from_secs(3), bt_rx.recv())
        .await?
        .ok_or("missing bluetooth pairing prompt")?;
    assert!(matches!(ev, PairingEvent::Prompt { .. }));
    let stop_start = Instant::now();
    bt_agent.stop().await?;
    let bt_res = tokio::time::timeout(Duration::from_secs(2), bt_call).await??;
    assert!(bt_res.is_err());
    assert!(stop_start.elapsed() < Duration::from_secs(2));
    bt_conn.close().await?;

    let tray = TrayService::start(bus.builder()?).await?;
    let hung_peer = bus
        .builder()?
        .name("org.example.HungTrayItem")?
        .build()
        .await?;
    struct HungItem;
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl HungItem {
        #[zbus(property)]
        async fn title(&self) -> String {
            std::future::pending::<()>().await;
            String::new()
        }
    }
    hung_peer
        .object_server()
        .at("/StatusNotifierItem", HungItem)
        .await?;
    let watcher_proxy = Proxy::new(
        &hung_peer,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await?;
    let reg_start = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(4),
        watcher_proxy
            .call::<_, _, ()>("RegisterStatusNotifierItem", &("org.example.HungTrayItem",)),
    )
    .await??;
    assert!(reg_start.elapsed() < Duration::from_secs(4));
    drop(tray);
    hung_peer.close().await?;
    Ok(())
}
