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

impl PrivateBus {
    fn start_with_servicedir(servicedir: &std::path::Path) -> Result<Self, Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("bus");
        let config = directory.path().join("dbus.conf");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen><servicedir>{}</servicedir><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>",
                socket.display(),
                servicedir.display()
            ),
        )?;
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
}

#[derive(Default)]
struct StrictSecretState {
    default_alias: String,
    locked: bool,
    reject_service_get_all: bool,
    stall_member: Option<(String, Duration)>,
    warmed_senders: std::collections::HashSet<String>,
    active_sessions: std::collections::HashMap<String, String>,
    opened_sessions: usize,
    closed_sessions: usize,
    next_session_id: usize,
    next_item_id: usize,
    collection_locked_gets: usize,
    items: std::collections::HashMap<String, (std::collections::HashMap<String, String>, Vec<u8>)>,
    violations: Vec<String>,
}

impl StrictSecretState {
    fn has_active_session_for(&self, sender: &str) -> bool {
        self.active_sessions.values().any(|owner| owner == sender)
    }

    fn require_session(&mut self, sender: &str, op: &str) -> Result<(), zbus::fdo::Error> {
        if !self.has_active_session_for(sender) {
            let msg = format!("{op} called without active OpenSession from sender {sender}");
            self.violations.push(msg.clone());
            return Err(zbus::fdo::Error::Failed(msg));
        }
        Ok(())
    }
}

fn spawn_strict_secret_server(
    conn: Connection,
    state: std::sync::Arc<std::sync::Mutex<StrictSecretState>>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut stream = zbus::MessageStream::from(&conn);
        while let Some(Ok(msg)) = stream.next().await {
            if msg.message_type() != zbus::message::Type::MethodCall {
                continue;
            }
            let header = msg.header();
            let sender = header
                .sender()
                .map(|s| s.as_str().to_owned())
                .unwrap_or_default();
            let path = header
                .path()
                .map(|p| p.as_str().to_owned())
                .unwrap_or_default();
            let iface = header
                .interface()
                .map(|i| i.as_str().to_owned())
                .unwrap_or_default();
            let member = header
                .member()
                .map(|m| m.as_str().to_owned())
                .unwrap_or_default();

            let err_name: zbus::names::ErrorName<'static> =
                zbus::names::ErrorName::from_static_str("org.freedesktop.DBus.Error.Failed")
                    .expect("valid error name");

            let stall = {
                let guard = state.lock().expect("strict secret lock");
                guard
                    .stall_member
                    .as_ref()
                    .and_then(|(m, d)| (m == &member).then_some(*d))
            };
            if let Some(delay) = stall {
                let conn_clone = conn.clone();
                let err_clone = err_name.clone();
                let msg_owned = msg.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let hdr = msg_owned.header();
                    let _ = conn_clone.reply_error(&hdr, err_clone, &"stalled").await;
                });
                continue;
            }

            match (path.as_str(), iface.as_str(), member.as_str()) {
                ("/org/freedesktop/secrets", "org.freedesktop.DBus.Properties", "GetAll") => {
                    let iface_arg: String = match msg.body().deserialize() {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                            continue;
                        }
                    };
                    let reject = {
                        let mut guard = state.lock().expect("strict secret lock");
                        if iface_arg == "org.freedesktop.Secret.Service" {
                            guard.warmed_senders.insert(sender);
                        }
                        guard.reject_service_get_all
                    };
                    if reject {
                        let unknown: zbus::names::ErrorName<'static> =
                            zbus::names::ErrorName::from_static_str(
                                "org.freedesktop.DBus.Error.UnknownMethod",
                            )
                            .expect("valid unknown method error");
                        let _ = conn
                            .reply_error(&header, unknown, &"GetAll unsupported")
                            .await;
                        continue;
                    }
                    let props = {
                        let guard = state.lock().expect("strict secret lock");
                        if iface_arg == "org.freedesktop.Secret.Service" {
                            let cols: Vec<zbus::zvariant::OwnedObjectPath> =
                                if guard.default_alias == "/" {
                                    Vec::new()
                                } else {
                                    vec![zbus::zvariant::OwnedObjectPath::try_from(
                                        guard.default_alias.as_str(),
                                    )
                                    .expect("valid alias path")]
                                };
                            let val = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(cols),
                            )
                            .expect("valid collections value");
                            kaze_dbus::Properties::from([("Collections".to_owned(), val)])
                        } else {
                            kaze_dbus::Properties::new()
                        }
                    };
                    let _ = conn.reply(&header, &(props,)).await;
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "OpenSession") => {
                    let (algorithm, _input): (String, zbus::zvariant::OwnedValue) =
                        match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                    if algorithm != "plain" {
                        let _ = conn
                            .reply_error(&header, err_name, &"only plain algorithm supported")
                            .await;
                        continue;
                    }
                    let outcome: Result<String, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        if !guard.warmed_senders.contains(&sender) {
                            let violation = format!(
                                "OpenSession called before Service Properties.GetAll barrier from sender {sender}"
                            );
                            guard.violations.push(violation.clone());
                            Err(violation)
                        } else {
                            guard.next_session_id += 1;
                            let sp = format!(
                                "/org/freedesktop/secrets/session/s{}",
                                guard.next_session_id
                            );
                            guard.active_sessions.insert(sp.clone(), sender);
                            guard.opened_sessions += 1;
                            Ok(sp)
                        }
                    };
                    match outcome {
                        Ok(sp) => {
                            let out = zbus::zvariant::Value::from("");
                            let op = zbus::zvariant::OwnedObjectPath::try_from(sp)
                                .expect("valid session path");
                            let _ = conn.reply(&header, &(out, op)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "ReadAlias") => {
                    let alias: String = match msg.body().deserialize() {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                            continue;
                        }
                    };
                    let outcome: Result<String, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        match guard.require_session(&sender, "ReadAlias") {
                            Ok(()) => Ok(if alias == "default" {
                                guard.default_alias.clone()
                            } else {
                                "/".to_owned()
                            }),
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    match outcome {
                        Ok(target) => {
                            let op = zbus::zvariant::OwnedObjectPath::try_from(target)
                                .expect("valid alias path");
                            let _ = conn.reply(&header, &(op,)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "SearchItems") => {
                    let attrs: std::collections::HashMap<String, String> =
                        match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                    let outcome: Result<
                        (
                            Vec<zbus::zvariant::OwnedObjectPath>,
                            Vec<zbus::zvariant::OwnedObjectPath>,
                        ),
                        String,
                    > = {
                        let mut guard = state.lock().expect("strict secret lock");
                        match guard.require_session(&sender, "SearchItems") {
                            Ok(()) => {
                                let mut matched = Vec::new();
                                for (p, (item_attrs, _)) in &guard.items {
                                    if attrs.iter().all(|(k, v)| item_attrs.get(k) == Some(v)) {
                                        matched.push(
                                            zbus::zvariant::OwnedObjectPath::try_from(p.as_str())
                                                .expect("valid item path"),
                                        );
                                    }
                                }
                                if guard.locked {
                                    Ok((Vec::new(), matched))
                                } else {
                                    Ok((matched, Vec::new()))
                                }
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    match outcome {
                        Ok((unlocked, locked)) => {
                            let _ = conn.reply(&header, &(unlocked, locked)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (
                    "/org/freedesktop/secrets/collection/login",
                    "org.freedesktop.DBus.Properties",
                    "Get",
                ) => {
                    let (iface_arg, prop): (String, String) = match msg.body().deserialize() {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                            continue;
                        }
                    };
                    let outcome: Result<bool, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        match guard.require_session(&sender, "Collection.Properties.Get") {
                            Ok(())
                                if iface_arg == "org.freedesktop.Secret.Collection"
                                    && prop == "Locked" =>
                            {
                                guard.collection_locked_gets += 1;
                                Ok(guard.locked)
                            }
                            Ok(()) => Err(format!("unknown property {iface_arg}.{prop}")),
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    match outcome {
                        Ok(locked) => {
                            let _ = conn
                                .reply(&header, &(zbus::zvariant::Value::from(locked),))
                                .await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (
                    "/org/freedesktop/secrets/collection/login",
                    "org.freedesktop.Secret.Collection",
                    "CreateItem",
                ) => {
                    type WireSecret = (zbus::zvariant::OwnedObjectPath, Vec<u8>, Vec<u8>, String);
                    let (properties, secret, _replace): (kaze_dbus::Properties, WireSecret, bool) =
                        match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                    let outcome: Result<String, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        if let Err(e) = guard.require_session(&sender, "CreateItem") {
                            Err(e.to_string())
                        } else if guard.active_sessions.get(secret.0.as_str()) != Some(&sender) {
                            let violation = format!(
                                "CreateItem used invalid session {} for sender {sender}",
                                secret.0.as_str()
                            );
                            guard.violations.push(violation.clone());
                            Err(violation)
                        } else if guard.locked {
                            Err("Collection is locked".to_owned())
                        } else {
                            let attrs: std::collections::HashMap<String, String> = properties
                                .get("org.freedesktop.Secret.Item.Attributes")
                                .and_then(|v| v.try_clone().ok())
                                .and_then(|v| {
                                    std::collections::HashMap::<String, String>::try_from(v).ok()
                                })
                                .unwrap_or_default();
                            guard.next_item_id += 1;
                            let p = format!(
                                "/org/freedesktop/secrets/collection/login/{}",
                                guard.next_item_id
                            );
                            guard.items.insert(p.clone(), (attrs, secret.2));
                            Ok(p)
                        }
                    };
                    match outcome {
                        Ok(item_path) => {
                            let item = zbus::zvariant::OwnedObjectPath::try_from(item_path)
                                .expect("valid item path");
                            let prompt =
                                zbus::zvariant::OwnedObjectPath::try_from("/").expect("root path");
                            let _ = conn.reply(&header, &(item, prompt)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (p, "org.freedesktop.DBus.Properties", "Get")
                    if p.starts_with("/org/freedesktop/secrets/collection/login/") =>
                {
                    let (iface_arg, prop): (String, String) = match msg.body().deserialize() {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                            continue;
                        }
                    };
                    let outcome: Result<std::collections::HashMap<String, String>, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        match guard.require_session(&sender, "Item.Properties.Get") {
                            Ok(())
                                if iface_arg == "org.freedesktop.Secret.Item"
                                    && prop == "Attributes" =>
                            {
                                Ok(guard
                                    .items
                                    .get(p)
                                    .map(|(attrs, _)| attrs.clone())
                                    .unwrap_or_default())
                            }
                            Ok(()) => Err(format!("unknown item property {iface_arg}.{prop}")),
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    match outcome {
                        Ok(attrs) => {
                            let val = zbus::zvariant::OwnedValue::from(attrs);
                            let _ = conn.reply(&header, &(val,)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (p, "org.freedesktop.Secret.Item", "GetSecret")
                    if p.starts_with("/org/freedesktop/secrets/collection/login/") =>
                {
                    let session: zbus::zvariant::OwnedObjectPath = match msg.body().deserialize() {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                            continue;
                        }
                    };
                    let outcome: Result<Vec<u8>, String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        if let Err(e) = guard.require_session(&sender, "Item.GetSecret") {
                            Err(e.to_string())
                        } else if guard.active_sessions.get(session.as_str()) != Some(&sender) {
                            let violation = format!(
                                "Item.GetSecret used invalid session {} for sender {sender}",
                                session.as_str()
                            );
                            guard.violations.push(violation.clone());
                            Err(violation)
                        } else {
                            guard
                                .items
                                .get(p)
                                .map(|(_, secret)| secret.clone())
                                .ok_or_else(|| "Item missing".to_owned())
                        }
                    };
                    match outcome {
                        Ok(secret) => {
                            let _ = conn
                                .reply(
                                    &header,
                                    &((session, Vec::<u8>::new(), secret, "text/plain"),),
                                )
                                .await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (p, "org.freedesktop.Secret.Item", "Delete")
                    if p.starts_with("/org/freedesktop/secrets/collection/login/") =>
                {
                    let outcome: Result<(), String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        match guard.require_session(&sender, "Item.Delete") {
                            Ok(()) => {
                                guard.items.remove(p);
                                Ok(())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    match outcome {
                        Ok(()) => {
                            let prompt =
                                zbus::zvariant::OwnedObjectPath::try_from("/").expect("root path");
                            let _ = conn.reply(&header, &(prompt,)).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                (p, "org.freedesktop.Secret.Session", "Close")
                    if p.starts_with("/org/freedesktop/secrets/session/") =>
                {
                    let outcome: Result<(), String> = {
                        let mut guard = state.lock().expect("strict secret lock");
                        if guard.active_sessions.get(p) != Some(&sender) {
                            let violation =
                                format!("Session.Close called by wrong sender {sender} for {p}");
                            guard.violations.push(violation.clone());
                            Err(violation)
                        } else {
                            guard.active_sessions.remove(p);
                            guard.closed_sessions += 1;
                            Ok(())
                        }
                    };
                    match outcome {
                        Ok(()) => {
                            let _ = conn.reply(&header, &()).await;
                        }
                        Err(e) => {
                            let _ = conn.reply_error(&header, err_name, &e).await;
                        }
                    }
                }
                _ => {
                    let _ = conn
                        .reply_error(
                            &header,
                            err_name,
                            &format!("unhandled {path} {iface}.{member}"),
                        )
                        .await;
                }
            }
        }
    })
}

#[tokio::test]
async fn secret_collection_probe_and_network_keyring_enforce_session_protocol_and_passive_activation(
) -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        network::network_secret_keyring::NetworkSecretKeyring, secret::SecretCollectionProbe,
        SessionBus,
    };
    use kaze_security::SecureBuffer;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    let service_dir = tempfile::tempdir()?;
    let canary_marker = service_dir.path().join("activated.marker");
    let canary_script = service_dir.path().join("activate-canary.sh");
    std::fs::write(
        &canary_script,
        format!("#!/bin/sh\ntouch '{}'\n", canary_marker.display()),
    )?;
    std::fs::set_permissions(&canary_script, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(
        service_dir.path().join("org.freedesktop.secrets.service"),
        format!(
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec={}\n",
            canary_script.display()
        ),
    )?;

    let bus = PrivateBus::start_with_servicedir(service_dir.path())?;
    let client_conn = bus.connect().await?;
    let session_bus = SessionBus::from_connection(client_conn);
    let probe = SecretCollectionProbe::new(session_bus.clone());
    let keyring = NetworkSecretKeyring::new(session_bus.clone());

    assert!(!probe.unlocked().await);
    assert!(keyring
        .lookup("uuid-1", "802-11-wireless-security")
        .await
        .is_err());
    assert!(keyring
        .store(
            "uuid-1",
            "HomeWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"hunter2"),
        )
        .await
        .is_err());
    assert!(keyring.delete("uuid-1", None, None).await.is_err());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !canary_marker.exists(),
        "absent org.freedesktop.secrets must never trigger D-Bus activation"
    );

    let state = Arc::new(Mutex::new(StrictSecretState {
        default_alias: "/org/freedesktop/secrets/collection/login".to_owned(),
        locked: false,
        ..StrictSecretState::default()
    }));
    let server = bus
        .builder()?
        .name("org.freedesktop.secrets")?
        .build()
        .await?;
    let server_task = spawn_strict_secret_server(server.clone(), Arc::clone(&state));

    assert!(probe.unlocked().await);
    {
        let guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 1);
        assert_eq!(guard.closed_sessions, 1);
        assert!(guard.active_sessions.is_empty());
        assert_eq!(guard.collection_locked_gets, 1);
    }

    keyring
        .store(
            "uuid-1",
            "HomeWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"supersecret-psk"),
        )
        .await?;
    let found = keyring.lookup("uuid-1", "802-11-wireless-security").await?;
    assert_eq!(
        found.get("psk").map(|buf| buf.bytes()),
        Some(b"supersecret-psk".as_slice())
    );
    keyring
        .delete("uuid-1", Some("802-11-wireless-security"), Some("psk"))
        .await?;
    let after_delete = keyring.lookup("uuid-1", "802-11-wireless-security").await?;
    assert!(after_delete.is_empty());
    {
        let guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 5);
        assert_eq!(guard.closed_sessions, 5);
        assert!(guard.active_sessions.is_empty());
    }

    state.lock().expect("strict secret lock").locked = true;
    assert!(!probe.unlocked().await);
    assert!(keyring
        .store(
            "uuid-2",
            "LockedWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"blocked-psk"),
        )
        .await
        .is_err());
    {
        let guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 7);
        assert_eq!(guard.closed_sessions, 7);
        assert!(guard.active_sessions.is_empty());
    }

    let gets_before_missing = {
        let mut guard = state.lock().expect("strict secret lock");
        guard.locked = false;
        guard.default_alias = "/".to_owned();
        guard.collection_locked_gets
    };
    assert!(!probe.unlocked().await);
    assert!(keyring
        .store(
            "uuid-3",
            "MissingAliasWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"missing-psk"),
        )
        .await
        .is_err());
    {
        let mut guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 9);
        assert_eq!(guard.closed_sessions, 9);
        assert!(guard.active_sessions.is_empty());
        assert_eq!(guard.collection_locked_gets, gets_before_missing);
        guard.default_alias = "/org/freedesktop/secrets/collection/login".to_owned();
        guard.locked = false;
    }

    let fresh_store_conn = bus.connect().await?;
    NetworkSecretKeyring::new(SessionBus::from_connection(fresh_store_conn.clone()))
        .store(
            "uuid-fresh",
            "FreshWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"fresh-psk"),
        )
        .await?;
    fresh_store_conn.close().await?;

    let fresh_lookup_conn = bus.connect().await?;
    let fresh_found =
        NetworkSecretKeyring::new(SessionBus::from_connection(fresh_lookup_conn.clone()))
            .lookup("uuid-fresh", "802-11-wireless-security")
            .await?;
    assert_eq!(
        fresh_found.get("psk").map(|b| b.bytes()),
        Some(b"fresh-psk".as_slice())
    );
    fresh_lookup_conn.close().await?;

    let fresh_delete_conn = bus.connect().await?;
    NetworkSecretKeyring::new(SessionBus::from_connection(fresh_delete_conn.clone()))
        .delete("uuid-fresh", Some("802-11-wireless-security"), Some("psk"))
        .await?;
    fresh_delete_conn.close().await?;

    {
        let mut guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 12);
        assert_eq!(guard.closed_sessions, 12);
        assert!(guard.active_sessions.is_empty());
        guard.default_alias = "/org/freedesktop/secrets/collection/login".to_owned();
        guard.locked = false;
        guard.reject_service_get_all = true;
    }

    let compat_conn = bus.connect().await?;
    let compat_bus = SessionBus::from_connection(compat_conn.clone());
    assert!(
        SecretCollectionProbe::new(compat_bus.clone())
            .unlocked()
            .await
    );
    let compat_kr = NetworkSecretKeyring::new(compat_bus);
    compat_kr
        .store(
            "uuid-compat",
            "CompatWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"compat-psk"),
        )
        .await?;
    assert_eq!(
        compat_kr
            .lookup("uuid-compat", "802-11-wireless-security")
            .await?
            .get("psk")
            .map(|b| b.bytes()),
        Some(b"compat-psk".as_slice())
    );
    compat_kr
        .delete("uuid-compat", Some("802-11-wireless-security"), Some("psk"))
        .await?;
    compat_conn.close().await?;
    {
        let mut guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 16);
        assert_eq!(guard.closed_sessions, 16);
        assert!(guard.active_sessions.is_empty());
        guard.reject_service_get_all = false;
        guard.stall_member = Some(("ReadAlias".to_owned(), Duration::from_secs(4)));
    }

    let stall_probe_start = std::time::Instant::now();
    assert!(!probe.unlocked().await);
    assert!(stall_probe_start.elapsed() < Duration::from_millis(3200));

    let stall_store_start = std::time::Instant::now();
    assert!(keyring
        .store(
            "uuid-stall",
            "StallWiFi",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"stall-psk"),
        )
        .await
        .is_err());
    assert!(stall_store_start.elapsed() < Duration::from_millis(3200));

    state.lock().expect("strict secret lock").stall_member =
        Some(("SearchItems".to_owned(), Duration::from_secs(4)));
    let stall_lookup_start = std::time::Instant::now();
    let lookup_under_outer = tokio::time::timeout(
        Duration::from_secs(3),
        keyring.lookup("uuid-stall", "802-11-wireless-security"),
    )
    .await;
    assert!(lookup_under_outer.is_ok());
    assert!(lookup_under_outer
        .expect("inner timeout must fire first")
        .is_err());
    assert!(stall_lookup_start.elapsed() < Duration::from_millis(3200));

    let stall_delete_start = std::time::Instant::now();
    assert!(keyring.delete("uuid-stall", None, None).await.is_err());
    assert!(stall_delete_start.elapsed() < Duration::from_millis(3200));
    {
        let mut guard = state.lock().expect("strict secret lock");
        assert!(guard.violations.is_empty(), "{:?}", guard.violations);
        assert_eq!(guard.opened_sessions, 20);
        assert_eq!(guard.closed_sessions, 20);
        assert!(
            guard.active_sessions.is_empty(),
            "timed-out operations must close their sessions on the shared bus"
        );
        guard.stall_member = None;
    }

    let rogue_conn = bus.connect().await?;
    let rogue_props = Proxy::new(
        &rogue_conn,
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets/collection/login",
        "org.freedesktop.DBus.Properties",
    )
    .await?;
    assert!(rogue_props
        .call::<_, _, zbus::zvariant::OwnedValue>(
            "Get",
            &("org.freedesktop.Secret.Collection", "Locked"),
        )
        .await
        .is_err());
    assert!(
        !state
            .lock()
            .expect("strict secret lock")
            .violations
            .is_empty(),
        "strict mock must catch Properties.Get before OpenSession"
    );

    rogue_conn.close().await?;
    server_task.abort();
    server.close().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn real_gnome_keyring_daemon_isolated_verification() -> Result<(), Box<dyn Error>> {
    use kaze_dbus::{
        network::network_secret_keyring::NetworkSecretKeyring, secret::SecretCollectionProbe,
        SessionBus,
    };
    use kaze_security::{
        secret_store_attributes, SecretId, SecretStore, SecretStoreBackend,
        SecretStoreCancellation, SecretStoreCollectionState, SecretStoreStatus, SecretToolBackend,
        SecureBuffer,
    };
    use std::ffi::OsString;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    struct EnvGuard {
        dbus: Option<OsString>,
        gkd_ctrl: Option<OsString>,
    }

    impl EnvGuard {
        fn set(address: &str) -> Self {
            let dbus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");
            let gkd_ctrl = std::env::var_os("GNOME_KEYRING_CONTROL");
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address);
            std::env::remove_var("GNOME_KEYRING_CONTROL");
            Self { dbus, gkd_ctrl }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.dbus {
                Some(val) => std::env::set_var("DBUS_SESSION_BUS_ADDRESS", val),
                None => std::env::remove_var("DBUS_SESSION_BUS_ADDRESS"),
            }
            match &self.gkd_ctrl {
                Some(val) => std::env::set_var("GNOME_KEYRING_CONTROL", val),
                None => std::env::remove_var("GNOME_KEYRING_CONTROL"),
            }
        }
    }

    let root = tempfile::tempdir()?;
    let run_dir = root.path().join("run");
    let home_dir = root.path().join("home");
    let data_dir = root.path().join("data");
    let cfg_dir = root.path().join("cfg");
    let cache_dir = root.path().join("cache");
    let svc_dir = root.path().join("services");
    for dir in [
        &run_dir, &home_dir, &data_dir, &cfg_dir, &cache_dir, &svc_dir,
    ] {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }

    let canary_marker = root.path().join("activated.marker");
    let canary_script = root.path().join("activate-canary.sh");
    std::fs::write(
        &canary_script,
        format!("#!/bin/sh\ntouch '{}'\n", canary_marker.display()),
    )?;
    std::fs::set_permissions(&canary_script, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(
        svc_dir.join("org.freedesktop.secrets.service"),
        format!(
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec={}\n",
            canary_script.display()
        ),
    )?;

    let bus = PrivateBus::start_with_servicedir(&svc_dir)?;
    let _env_guard = EnvGuard::set(&bus.address);

    let client_conn = bus.connect().await?;
    let session_bus = SessionBus::from_connection(client_conn);
    let probe = SecretCollectionProbe::new(session_bus.clone());
    let keyring = NetworkSecretKeyring::new(session_bus.clone());
    let cancel = SecretStoreCancellation::new();
    let tool = SecretToolBackend::default();

    assert!(!probe.unlocked().await);
    assert!(keyring
        .store(
            "gkd-uuid-0",
            "Absent",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"secret"),
        )
        .await
        .is_err());
    assert_eq!(tool.probe(&cancel).status, SecretStoreStatus::Unavailable);

    let libsecret_store = SecretStore::new();
    let absent_status = Arc::new(Mutex::new(None));
    let absent_ref = Arc::clone(&absent_status);
    libsecret_store.retry_availability_check(move |status| {
        *absent_ref.lock().expect("absent status lock") = Some(status);
    });
    let mut fds = vec![kaze_core::core::poll_source::readable(
        libsecret_store.poll_fd(),
    )];
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 3000) };
    assert_eq!(ready, 1);
    libsecret_store.dispatch_ready(&fds, 0);
    assert_eq!(
        *absent_status.lock().expect("absent status lock"),
        Some(SecretStoreStatus::Unavailable)
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !canary_marker.exists(),
        "absent org.freedesktop.secrets must never trigger D-Bus activation"
    );

    let spawn_gkd =
        |unlock: bool, stderr_path: &std::path::Path| -> Result<ChildGuard, Box<dyn Error>> {
            let stderr_file = std::fs::File::create(stderr_path)?;
            let mut cmd = Command::new("/usr/bin/gnome-keyring-daemon");
            cmd.arg("--foreground")
                .arg("--components=pkcs11,secrets")
                .arg(format!(
                    "--control-directory={}",
                    run_dir.join("keyring").display()
                ))
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("LANG", "C.UTF-8")
                .env("HOME", &home_dir)
                .env("XDG_RUNTIME_DIR", &run_dir)
                .env("XDG_DATA_HOME", &data_dir)
                .env("XDG_CONFIG_HOME", &cfg_dir)
                .env("XDG_CACHE_HOME", &cache_dir)
                .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
                .stdout(Stdio::null())
                .stderr(Stdio::from(stderr_file));
            if unlock {
                cmd.arg("--unlock").stdin(Stdio::piped());
            } else {
                cmd.stdin(Stdio::null());
            }
            let mut child = cmd.spawn()?;
            if unlock {
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(b"testpassword\n")?;
                }
            }
            Ok(ChildGuard(child))
        };

    let wait_for_owner = |conn: &Connection| {
        let conn = conn.clone();
        async move {
            let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
            let name: zbus::names::BusName<'_> = "org.freedesktop.secrets".try_into()?;
            for _ in 0..80 {
                if dbus.name_has_owner(name.clone()).await? {
                    return Ok::<(), Box<dyn Error>>(());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err("gnome-keyring-daemon did not acquire org.freedesktop.secrets".into())
        }
    };

    let gkd1_err_path = root.path().join("gkd1.stderr");
    let mut gkd1 = spawn_gkd(true, &gkd1_err_path)?;
    wait_for_owner(session_bus.connection()).await?;

    assert!(probe.unlocked().await);

    let mut probe_tasks = Vec::new();
    for _ in 0..16usize {
        let addr = bus.address.clone();
        probe_tasks.push(tokio::spawn(async move {
            for _ in 0..25usize {
                let conn = Builder::address(addr.as_str())
                    .expect("builder")
                    .build()
                    .await
                    .expect("connect");
                let p = SecretCollectionProbe::new(SessionBus::from_connection(conn.clone()));
                assert!(p.unlocked().await);
                let _ = conn.close().await;
            }
        }));
    }
    for task in probe_tasks {
        task.await?;
    }

    keyring
        .store(
            "gkd-uuid-1",
            "TestNet",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"gkd-wifi-secret"),
        )
        .await?;
    let loaded_net = keyring
        .lookup("gkd-uuid-1", "802-11-wireless-security")
        .await?;
    assert_eq!(
        loaded_net.get("psk").map(|b| b.bytes()),
        Some(b"gkd-wifi-secret".as_slice())
    );
    keyring
        .delete("gkd-uuid-1", Some("802-11-wireless-security"), Some("psk"))
        .await?;
    assert!(keyring
        .lookup("gkd-uuid-1", "802-11-wireless-security")
        .await?
        .is_empty());

    let mut keyring_tasks = Vec::new();
    for worker in 0..16usize {
        let addr = bus.address.clone();
        keyring_tasks.push(tokio::spawn(async move {
            for iter in 0..15usize {
                let conn = Builder::address(addr.as_str())
                    .expect("builder")
                    .build()
                    .await
                    .expect("connect");
                let kr = NetworkSecretKeyring::new(SessionBus::from_connection(conn.clone()));
                let uuid = format!("gkd-stress-{worker}-{iter}");
                kr.store(
                    &uuid,
                    "StressWiFi",
                    "802-11-wireless-security",
                    "psk",
                    &SecureBuffer::from_bytes(b"stress-secret"),
                )
                .await
                .expect("stress store");
                let found = kr
                    .lookup(&uuid, "802-11-wireless-security")
                    .await
                    .expect("stress lookup");
                assert_eq!(
                    found.get("psk").map(|b| b.bytes()),
                    Some(b"stress-secret".as_slice())
                );
                kr.delete(&uuid, Some("802-11-wireless-security"), Some("psk"))
                    .await
                    .expect("stress delete");
                let _ = conn.close().await;
            }
        }));
    }
    for task in keyring_tasks {
        task.await?;
    }

    let storage_id = SecretId {
        scope: "storage".to_owned(),
        owner: "encrypted-state".to_owned(),
        name: "master-key".to_owned(),
    };
    let attrs = secret_store_attributes(&storage_id);
    assert_eq!(tool.probe(&cancel).status, SecretStoreStatus::Success);
    assert_eq!(
        tool.store(
            &attrs,
            b"0123456789abcdef0123456789abcdef",
            "KazeTest",
            &cancel
        )
        .status,
        SecretStoreStatus::Success
    );
    let tool_lookup = tool.lookup(&attrs, &cancel);
    assert_eq!(tool_lookup.status, SecretStoreStatus::Success);
    assert_eq!(
        tool_lookup.value.bytes(),
        b"0123456789abcdef0123456789abcdef"
    );
    assert_eq!(
        tool.erase(&attrs, &cancel).status,
        SecretStoreStatus::Success
    );

    let mut tool_threads = Vec::new();
    for _ in 0..8usize {
        tool_threads.push(std::thread::spawn(|| {
            let t = SecretToolBackend::default();
            let c = SecretStoreCancellation::new();
            for _ in 0..10usize {
                assert_eq!(t.probe(&c).status, SecretStoreStatus::Success);
            }
        }));
    }
    for handle in tool_threads {
        handle.join().expect("join tool stress thread");
    }

    let pump_store = |store: &SecretStore| {
        let mut pfds = vec![kaze_core::core::poll_source::readable(store.poll_fd())];
        let ready = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 5000) };
        assert_eq!(ready, 1);
        store.dispatch_ready(&pfds, 0);
    };

    let status_slot = Arc::new(Mutex::new(None));
    let sref = Arc::clone(&status_slot);
    libsecret_store.retry_availability_check(move |st| {
        *sref.lock().expect("status lock") = Some(st);
    });
    pump_store(&libsecret_store);
    assert_eq!(
        *status_slot.lock().expect("status lock"),
        Some(SecretStoreStatus::Success)
    );

    let sref = Arc::clone(&status_slot);
    libsecret_store.store(
        &storage_id,
        SecureBuffer::from_bytes(&[0x5a; 32]),
        "KazeLibsecretTest",
        move |st| *sref.lock().expect("status lock") = Some(st),
    );
    pump_store(&libsecret_store);
    assert_eq!(
        *status_slot.lock().expect("status lock"),
        Some(SecretStoreStatus::Success)
    );

    let loaded_bytes = Arc::new(Mutex::new(Vec::new()));
    let lref = Arc::clone(&loaded_bytes);
    libsecret_store.lookup(&storage_id, move |st, buf| {
        assert_eq!(st, SecretStoreStatus::Success);
        *lref.lock().expect("bytes lock") = buf.bytes().to_vec();
    });
    pump_store(&libsecret_store);
    assert_eq!(*loaded_bytes.lock().expect("bytes lock"), vec![0x5au8; 32]);

    let sref = Arc::clone(&status_slot);
    libsecret_store.erase(&storage_id, move |st| {
        *sref.lock().expect("status lock") = Some(st);
    });
    pump_store(&libsecret_store);
    assert_eq!(
        *status_slot.lock().expect("status lock"),
        Some(SecretStoreStatus::Success)
    );

    assert!(
        gkd1.0.try_wait()?.is_none(),
        "unlocked gnome-keyring-daemon crashed during verification"
    );
    drop(gkd1);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let gkd1_stderr = std::fs::read_to_string(&gkd1_err_path)?;
    assert!(
        !gkd1_stderr.contains("CRITICAL")
            && !gkd1_stderr.contains("ERROR")
            && !gkd1_stderr.contains("assertion")
            && !gkd1_stderr.contains("Bail out"),
        "unexpected gnome-keyring-daemon unlocked stderr:\n{gkd1_stderr}"
    );

    let gkd2_err_path = root.path().join("gkd2.stderr");
    let mut gkd2 = spawn_gkd(false, &gkd2_err_path)?;
    wait_for_owner(session_bus.connection()).await?;

    assert!(!probe.unlocked().await);
    assert!(keyring
        .store(
            "gkd-uuid-2",
            "LockedNet",
            "802-11-wireless-security",
            "psk",
            &SecureBuffer::from_bytes(b"locked-secret"),
        )
        .await
        .is_err());

    let locked_probe = tool.probe(&cancel);
    assert_eq!(locked_probe.status, SecretStoreStatus::DeniedOrLocked);
    assert_eq!(
        locked_probe.default_collection_state,
        SecretStoreCollectionState::Locked
    );
    let locked_lookup = tool.lookup(&attrs, &cancel);
    assert_eq!(locked_lookup.status, SecretStoreStatus::DeniedOrLocked);

    let sref = Arc::clone(&status_slot);
    libsecret_store.retry_availability_check(move |st| {
        *sref.lock().expect("status lock") = Some(st);
    });
    pump_store(&libsecret_store);
    assert_eq!(
        *status_slot.lock().expect("status lock"),
        Some(SecretStoreStatus::DeniedOrLocked)
    );

    let sref = Arc::clone(&status_slot);
    libsecret_store.lookup(&storage_id, move |st, _| {
        *sref.lock().expect("status lock") = Some(st);
    });
    pump_store(&libsecret_store);
    assert_eq!(
        *status_slot.lock().expect("status lock"),
        Some(SecretStoreStatus::DeniedOrLocked)
    );

    assert!(
        gkd2.0.try_wait()?.is_none(),
        "locked gnome-keyring-daemon crashed during verification"
    );
    drop(gkd2);
    let gkd2_stderr = std::fs::read_to_string(&gkd2_err_path)?;
    assert!(
        !gkd2_stderr.contains("CRITICAL")
            && !gkd2_stderr.contains("ERROR")
            && !gkd2_stderr.contains("assertion")
            && !gkd2_stderr.contains("Bail out"),
        "unexpected gnome-keyring-daemon locked stderr:\n{gkd2_stderr}"
    );
    assert!(
        !canary_marker.exists(),
        "canary must never have been activated"
    );
    Ok(())
}
