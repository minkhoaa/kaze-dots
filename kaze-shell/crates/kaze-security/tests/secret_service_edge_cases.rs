use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use kaze_core::core::poll_source::readable;
use kaze_security::{SecretId, SecretStore, SecretStoreStatus};

struct PrivateBus {
    daemon: Child,
    _dir: tempfile::TempDir,
    address: String,
}

impl PrivateBus {
    fn start(servicedir: &std::path::Path) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("bus");
        let conf = dir.path().join("dbus.conf");
        std::fs::write(
            &conf,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen><servicedir>{}</servicedir><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>",
                sock.display(),
                servicedir.display()
            ),
        )
        .expect("write dbus.conf");
        let mut daemon = Command::new("dbus-daemon")
            .args([
                "--nofork",
                "--nopidfile",
                "--print-address=1",
                "--config-file",
            ])
            .arg(&conf)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dbus-daemon");
        let stdout = daemon.stdout.take().expect("stdout");
        let mut address = String::new();
        BufReader::new(stdout)
            .read_line(&mut address)
            .expect("read address");
        let address = address.trim().to_owned();
        assert!(address.starts_with("unix:path="));
        Self {
            daemon,
            _dir: dir,
            address,
        }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Default)]
struct LibsecretMockState {
    default_locked: bool,
    lock_default_after_session_close: bool,
    return_locked_item_on_search: bool,
    unlock_calls: usize,
    next_session_id: usize,
}

fn spawn_libsecret_mock(
    conn: zbus::Connection,
    state: Arc<Mutex<LibsecretMockState>>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use std::future::poll_fn;
        use zbus::export::futures_core::Stream;
        let mut stream = std::pin::pin!(zbus::MessageStream::from(&conn));
        let err_name: zbus::names::ErrorName<'static> =
            zbus::names::ErrorName::from_static_str("org.freedesktop.DBus.Error.Failed")
                .expect("err");
        let is_locked_err: zbus::names::ErrorName<'static> =
            zbus::names::ErrorName::from_static_str("org.freedesktop.Secret.Error.IsLocked")
                .expect("locked");

        while let Some(Ok(msg)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            if msg.message_type() != zbus::message::Type::MethodCall {
                continue;
            }
            let header = msg.header();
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

            match (path.as_str(), iface.as_str(), member.as_str()) {
                ("/org/freedesktop/secrets", "org.freedesktop.DBus.Properties", "GetAll") => {
                    let cols = vec![zbus::zvariant::OwnedObjectPath::try_from(
                        "/org/freedesktop/secrets/collection/login",
                    )
                    .expect("col")];
                    let val =
                        zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from(cols))
                            .expect("val");
                    let props = HashMap::from([("Collections".to_owned(), val)]);
                    let _ = conn.reply(&header, &(props,)).await;
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "OpenSession") => {
                    let sp = {
                        let mut guard = state.lock().expect("lock");
                        guard.next_session_id += 1;
                        format!(
                            "/org/freedesktop/secrets/session/s{}",
                            guard.next_session_id
                        )
                    };
                    let op = zbus::zvariant::OwnedObjectPath::try_from(sp).expect("sp");
                    let _ = conn
                        .reply(&header, &(zbus::zvariant::Value::from(""), op))
                        .await;
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "ReadAlias") => {
                    let op = zbus::zvariant::OwnedObjectPath::try_from(
                        "/org/freedesktop/secrets/collection/login",
                    )
                    .expect("alias");
                    let _ = conn.reply(&header, &(op,)).await;
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "SearchItems") => {
                    let (unlocked, locked) = {
                        let guard = state.lock().expect("lock");
                        if guard.return_locked_item_on_search {
                            (
                                Vec::<zbus::zvariant::OwnedObjectPath>::new(),
                                vec![zbus::zvariant::OwnedObjectPath::try_from(
                                    "/org/freedesktop/secrets/collection/other/1",
                                )
                                .expect("item")],
                            )
                        } else {
                            (
                                Vec::<zbus::zvariant::OwnedObjectPath>::new(),
                                Vec::<zbus::zvariant::OwnedObjectPath>::new(),
                            )
                        }
                    };
                    let _ = conn.reply(&header, &(unlocked, locked)).await;
                }
                ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "Unlock") => {
                    state.lock().expect("lock").unlock_calls += 1;
                    let empty = Vec::<zbus::zvariant::OwnedObjectPath>::new();
                    let prompt =
                        zbus::zvariant::OwnedObjectPath::try_from("/").expect("root prompt");
                    let _ = conn.reply(&header, &(empty, prompt)).await;
                }
                (
                    "/org/freedesktop/secrets/collection/login",
                    "org.freedesktop.DBus.Properties",
                    "Get",
                ) => {
                    let (_, prop): (String, String) = msg.body().deserialize().unwrap_or_default();
                    if prop == "Locked" {
                        let locked = state.lock().expect("lock").default_locked;
                        let _ = conn
                            .reply(&header, &(zbus::zvariant::Value::from(locked),))
                            .await;
                    } else {
                        let _ = conn
                            .reply_error(&header, err_name.clone(), &"unknown prop")
                            .await;
                    }
                }
                (
                    "/org/freedesktop/secrets/collection/login",
                    "org.freedesktop.DBus.Properties",
                    "GetAll",
                ) => {
                    let locked = state.lock().expect("lock").default_locked;
                    let mut props = HashMap::<String, zbus::zvariant::OwnedValue>::new();
                    props.insert(
                        "Locked".to_owned(),
                        zbus::zvariant::OwnedValue::from(locked),
                    );
                    props.insert(
                        "Label".to_owned(),
                        zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from("Login"))
                            .expect("label"),
                    );
                    props.insert(
                        "Items".to_owned(),
                        zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<
                            zbus::zvariant::OwnedObjectPath,
                        >::new(
                        )))
                        .expect("items"),
                    );
                    props.insert("Created".to_owned(), zbus::zvariant::OwnedValue::from(0u64));
                    props.insert(
                        "Modified".to_owned(),
                        zbus::zvariant::OwnedValue::from(0u64),
                    );
                    let _ = conn.reply(&header, &(props,)).await;
                }
                (
                    "/org/freedesktop/secrets/collection/other/1",
                    "org.freedesktop.DBus.Properties",
                    "GetAll",
                ) => {
                    let mut props = HashMap::<String, zbus::zvariant::OwnedValue>::new();
                    props.insert("Locked".to_owned(), zbus::zvariant::OwnedValue::from(true));
                    props.insert(
                        "Label".to_owned(),
                        zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from("Other"))
                            .expect("label"),
                    );
                    props.insert(
                        "Attributes".to_owned(),
                        zbus::zvariant::OwnedValue::from(HashMap::<String, String>::new()),
                    );
                    props.insert("Created".to_owned(), zbus::zvariant::OwnedValue::from(0u64));
                    props.insert(
                        "Modified".to_owned(),
                        zbus::zvariant::OwnedValue::from(0u64),
                    );
                    let _ = conn.reply(&header, &(props,)).await;
                }
                (
                    "/org/freedesktop/secrets/collection/other/1",
                    "org.freedesktop.Secret.Item",
                    "GetSecret",
                ) => {
                    let _ = conn
                        .reply_error(&header, is_locked_err.clone(), &"item is locked")
                        .await;
                }
                (p, "org.freedesktop.Secret.Session", "Close")
                    if p.starts_with("/org/freedesktop/secrets/session/") =>
                {
                    {
                        let mut guard = state.lock().expect("lock");
                        if guard.lock_default_after_session_close {
                            guard.default_locked = true;
                            guard.lock_default_after_session_close = false;
                        }
                    }
                    let _ = conn.reply(&header, &()).await;
                }
                _ => {
                    let _ = conn
                        .reply_error(
                            &header,
                            err_name.clone(),
                            &format!("unhandled {path} {iface}.{member}"),
                        )
                        .await;
                }
            }
        }
    })
}

fn pump_store(store: &SecretStore) {
    let mut fds = vec![readable(store.poll_fd())];
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 5000) };
    assert_eq!(ready, 1);
    store.dispatch_ready(&fds, 0);
}

#[test]
fn libsecret_backend_never_activates_absent_service_or_calls_unlock() {
    let service_dir = tempfile::tempdir().expect("servicedir");
    let canary_marker = service_dir.path().join("activated.marker");
    let canary_script = service_dir.path().join("activate-canary.sh");
    std::fs::write(
        &canary_script,
        format!("#!/bin/sh\ntouch '{}'\n", canary_marker.display()),
    )
    .expect("write canary");
    std::fs::set_permissions(&canary_script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod canary");
    std::fs::write(
        service_dir.path().join("org.freedesktop.secrets.service"),
        format!(
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec={}\n",
            canary_script.display()
        ),
    )
    .expect("write service");

    let bus = PrivateBus::start(service_dir.path());
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &bus.address);
    std::env::remove_var("GNOME_KEYRING_CONTROL");

    let store = SecretStore::new();
    let id = SecretId {
        scope: "storage".to_owned(),
        owner: "encrypted-state".to_owned(),
        name: "master-key".to_owned(),
    };
    let status_slot = Arc::new(Mutex::new(None));

    let sref = Arc::clone(&status_slot);
    store.retry_availability_check(move |st| {
        *sref.lock().expect("slot") = Some(st);
    });
    pump_store(&store);
    assert_eq!(
        *status_slot.lock().expect("slot"),
        Some(SecretStoreStatus::Unavailable)
    );
    thread::sleep(Duration::from_millis(100));
    assert!(
        !canary_marker.exists(),
        "LibsecretBackend must never activate absent org.freedesktop.secrets"
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("rt");
    let state = Arc::new(Mutex::new(LibsecretMockState {
        default_locked: false,
        return_locked_item_on_search: true,
        ..LibsecretMockState::default()
    }));
    let (server_conn, server_task) = rt.block_on(async {
        let conn = zbus::connection::Builder::address(bus.address.as_str())
            .expect("builder")
            .name("org.freedesktop.secrets")
            .expect("name")
            .build()
            .await
            .expect("connect");
        let task = spawn_libsecret_mock(conn.clone(), Arc::clone(&state));
        (conn, task)
    });

    let sref = Arc::clone(&status_slot);
    store.lookup(&id, move |st, _| {
        *sref.lock().expect("slot") = Some(st);
    });
    pump_store(&store);
    assert_eq!(
        *status_slot.lock().expect("slot"),
        Some(SecretStoreStatus::DeniedOrLocked)
    );
    assert_eq!(
        state.lock().expect("lock").unlock_calls,
        0,
        "LibsecretBackend::lookup must never call Unlock for locked secondary items"
    );

    {
        let mut guard = state.lock().expect("lock");
        guard.return_locked_item_on_search = false;
        guard.default_locked = false;
        guard.lock_default_after_session_close = true;
    }
    let sref = Arc::clone(&status_slot);
    store.lookup(&id, move |st, _| {
        *sref.lock().expect("slot") = Some(st);
    });
    pump_store(&store);
    assert_eq!(
        *status_slot.lock().expect("slot"),
        Some(SecretStoreStatus::DeniedOrLocked)
    );
    assert_eq!(
        state.lock().expect("lock").unlock_calls,
        0,
        "LibsecretBackend::lookup must never call Unlock when default collection locks mid-call"
    );

    assert!(
        !canary_marker.exists(),
        "org.freedesktop.secrets activation canary must stay absent"
    );
    server_task.abort();
    rt.block_on(async {
        let _ = server_conn.close().await;
    });
}
