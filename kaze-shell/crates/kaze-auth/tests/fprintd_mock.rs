#![deny(clippy::unwrap_used)]

use kaze_auth::fingerprint_authenticator::{authenticate_on, Outcome, Status};
use std::collections::HashMap;
use std::{
    error::Error,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::TempDir;
use tokio::sync::{mpsc, watch};
use zbus::{
    connection::Builder,
    fdo,
    object_server::SignalEmitter,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
    Connection, DBusError,
};

#[derive(Debug, DBusError)]
#[zbus(prefix = "net.reactivated.Fprint.Error")]
enum FprintError {
    ClaimDevice(String),
}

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
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>",
                socket.display()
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
        let stdout = bus.daemon.stdout.take().ok_or("missing daemon stdout")?;
        BufReader::new(stdout).read_line(&mut bus.address)?;
        bus.address = bus.address.trim().to_owned();
        if !bus.address.starts_with("unix:path=") {
            return Err("missing private bus address".into());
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
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Default)]
struct MockState {
    calls: Vec<String>,
    fail_verify_claim_once: bool,
    finger_present: bool,
}

struct MockManager;

#[zbus::interface(name = "net.reactivated.Fprint.Manager")]
impl MockManager {
    fn get_default_device(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        OwnedObjectPath::try_from("/net/reactivated/Fprint/Device/0")
            .map_err(|e| fdo::Error::Failed(e.to_string()))
    }
}

struct MockDevice {
    state: Arc<Mutex<MockState>>,
    started: mpsc::UnboundedSender<String>,
}

#[zbus::interface(name = "net.reactivated.Fprint.Device")]
impl MockDevice {
    fn claim(&self, username: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.calls.push(format!("Claim:{username}"));
        }
    }

    fn verify_start(&self, finger_name: &str) -> Result<(), FprintError> {
        let fail = if let Ok(mut state) = self.state.lock() {
            state.calls.push(format!("VerifyStart:{finger_name}"));
            let fail = state.fail_verify_claim_once;
            state.fail_verify_claim_once = false;
            fail
        } else {
            false
        };
        if fail {
            return Err(FprintError::ClaimDevice("Device not claimed".into()));
        }
        let _ = self.started.send(finger_name.to_owned());
        Ok(())
    }

    fn verify_stop(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.calls.push("VerifyStop".into());
        }
    }

    fn release(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.calls.push("Release".into());
        }
    }

    #[zbus(property)]
    fn finger_present(&self) -> bool {
        self.state.lock().map(|s| s.finger_present).unwrap_or(false)
    }

    #[zbus(signal)]
    async fn verify_status(
        emitter: &SignalEmitter<'_>,
        result: &str,
        done: bool,
    ) -> zbus::Result<()>;
}

struct MockLogin;

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl MockLogin {
    #[zbus(signal)]
    async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, preparing: bool) -> zbus::Result<()>;
}

async fn setup_mock(
    bus: &PrivateBus,
    fail_verify_claim_once: bool,
) -> Result<
    (
        Connection,
        Connection,
        Arc<Mutex<MockState>>,
        mpsc::UnboundedReceiver<String>,
    ),
    Box<dyn Error>,
> {
    let state = Arc::new(Mutex::new(MockState {
        fail_verify_claim_once,
        ..Default::default()
    }));
    let (tx, rx) = mpsc::unbounded_channel();
    let fprint = bus
        .builder()?
        .serve_at("/net/reactivated/Fprint/Manager", MockManager)?
        .serve_at(
            "/net/reactivated/Fprint/Device/0",
            MockDevice {
                state: Arc::clone(&state),
                started: tx,
            },
        )?
        .name("net.reactivated.Fprint")?
        .build()
        .await?;
    let login = bus
        .builder()?
        .serve_at("/org/freedesktop/login1", MockLogin)?
        .name("org.freedesktop.login1")?
        .build()
        .await?;
    Ok((fprint, login, state, rx))
}

#[tokio::test]
async fn fprintd_match_retry_scan_and_finger_present() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let (fprint, _login, state, mut started) = setup_mock(&bus, false).await?;
    let client = bus.connect().await?;
    let (_tx, cancel) = watch::channel(false);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let statuses_cb = Arc::clone(&statuses);
    let task = tokio::spawn(async move {
        authenticate_on(client, cancel, false, move |status| {
            if let Ok(mut list) = statuses_cb.lock() {
                list.push(status);
            }
        })
        .await
    });
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    let iface = fprint
        .object_server()
        .interface::<_, MockDevice>("/net/reactivated/Fprint/Device/0")
        .await?;
    {
        let guard = iface.get().await;
        if let Ok(mut st) = guard.state.lock() {
            st.finger_present = true;
        }
        let mut changed: HashMap<&str, Value<'_>> = HashMap::new();
        changed.insert("finger-present", Value::from(true));
        let owned_changed: HashMap<String, OwnedValue> = changed
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_owned(), OwnedValue::try_from(v).ok()?)))
            .collect();
        fprint
            .emit_signal(
                Option::<&str>::None,
                "/net/reactivated/Fprint/Device/0",
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                &(
                    "net.reactivated.Fprint.Device",
                    owned_changed,
                    Vec::<String>::new(),
                ),
            )
            .await?;
    }
    MockDevice::verify_status(iface.signal_emitter(), "verify-retry-scan", false).await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    MockDevice::verify_status(iface.signal_emitter(), "verify-match", true).await?;
    let outcome = tokio::time::timeout(Duration::from_secs(3), task).await???;
    assert_eq!(outcome, Outcome::Authenticated);
    let recorded = statuses.lock().map_err(|_| "lock")?.clone();
    assert!(recorded.contains(&Status::Ready));
    assert!(recorded.contains(&Status::FingerPresent));
    assert!(recorded.contains(&Status::RetryScan));
    assert!(!Status::RetryScan.is_error());
    assert!(!Status::RetryScan.localized().is_empty());
    let calls = state.lock().map_err(|_| "lock")?.calls.clone();
    assert!(calls.contains(&"Claim:".to_owned()));
    assert!(calls.contains(&"VerifyStart:any".to_owned()));
    assert!(calls.contains(&"VerifyStop".to_owned()));
    assert!(calls.contains(&"Release".to_owned()));
    Ok(())
}

#[tokio::test]
async fn fprintd_no_match_exhausts_retries_to_too_many_attempts() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let (fprint, _login, state, mut started) = setup_mock(&bus, false).await?;
    let client = bus.connect().await?;
    let (_tx, cancel) = watch::channel(false);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let statuses_cb = Arc::clone(&statuses);
    let task = tokio::spawn(async move {
        authenticate_on(client, cancel, false, move |status| {
            if let Ok(mut list) = statuses_cb.lock() {
                list.push(status);
            }
        })
        .await
    });
    let iface = fprint
        .object_server()
        .interface::<_, MockDevice>("/net/reactivated/Fprint/Device/0")
        .await?;
    for _ in 0..4 {
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
            Some("any".to_owned())
        );
        MockDevice::verify_status(iface.signal_emitter(), "verify-no-match", true).await?;
    }
    let outcome = tokio::time::timeout(Duration::from_secs(3), task).await???;
    assert_eq!(outcome, Outcome::TooManyAttempts);
    let recorded = statuses.lock().map_err(|_| "lock")?.clone();
    assert_eq!(
        recorded.iter().filter(|s| **s == Status::NoMatch).count(),
        3
    );
    assert_eq!(recorded.last().copied(), Some(Status::TooManyAttempts));
    assert!(Status::NoMatch.is_error());
    assert!(Status::TooManyAttempts.is_error());
    assert!(!Status::TooManyAttempts.localized().is_empty());
    let calls = state.lock().map_err(|_| "lock")?.calls.clone();
    assert_eq!(calls.iter().filter(|c| *c == "VerifyStart:any").count(), 4);
    assert!(calls.contains(&"Release".to_owned()));
    Ok(())
}

#[tokio::test]
async fn fprintd_reclaims_claim_device_and_respects_prepare_for_sleep() -> Result<(), Box<dyn Error>>
{
    let bus = PrivateBus::start()?;
    let (fprint, login, state, mut started) = setup_mock(&bus, true).await?;
    let client = bus.connect().await?;
    let (_tx, cancel) = watch::channel(false);
    let task = tokio::spawn(async move { authenticate_on(client, cancel, true, |_| {}).await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(state.lock().map_err(|_| "lock")?.calls.is_empty());
    let login_iface = login
        .object_server()
        .interface::<_, MockLogin>("/org/freedesktop/login1")
        .await?;
    MockLogin::prepare_for_sleep(login_iface.signal_emitter(), false).await?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    MockLogin::prepare_for_sleep(login_iface.signal_emitter(), true).await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    MockLogin::prepare_for_sleep(login_iface.signal_emitter(), false).await?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    let iface = fprint
        .object_server()
        .interface::<_, MockDevice>("/net/reactivated/Fprint/Device/0")
        .await?;
    MockDevice::verify_status(iface.signal_emitter(), "verify-match", true).await?;
    let outcome = tokio::time::timeout(Duration::from_secs(3), task).await???;
    assert_eq!(outcome, Outcome::Authenticated);
    let calls = state.lock().map_err(|_| "lock")?.calls.clone();
    assert_eq!(calls.iter().filter(|c| *c == "Claim:").count(), 2);
    assert_eq!(calls.iter().filter(|c| *c == "VerifyStart:any").count(), 3);
    Ok(())
}

#[tokio::test]
async fn fprintd_cancellation_calls_verify_stop_and_release() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let (_fprint, _login, state, mut started) = setup_mock(&bus, false).await?;
    let client = bus.connect().await?;
    let (tx, cancel) = watch::channel(false);
    let task = tokio::spawn(async move { authenticate_on(client, cancel, false, |_| {}).await });
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    let _ = tx.send(true);
    let outcome = tokio::time::timeout(Duration::from_secs(3), task).await???;
    assert_eq!(outcome, Outcome::Stopped);
    let calls = state.lock().map_err(|_| "lock")?.calls.clone();
    assert!(calls.contains(&"VerifyStop".to_owned()));
    assert!(calls.contains(&"Release".to_owned()));
    assert!(!Status::Cleared.is_error());
    assert!(Status::Cleared.localized().is_empty());
    let _ = Value::from(true);
    Ok(())
}

#[tokio::test]
async fn fprintd_sleep_during_retry_backoff_and_disconnect() -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let (fprint, login, state, mut started) = setup_mock(&bus, false).await?;
    let client = bus.connect().await?;
    let (_tx, cancel) = watch::channel(false);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let statuses_cb = Arc::clone(&statuses);
    let task = tokio::spawn(async move {
        authenticate_on(client, cancel, false, move |status| {
            if let Ok(mut list) = statuses_cb.lock() {
                list.push(status);
            }
        })
        .await
    });
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    let iface = fprint
        .object_server()
        .interface::<_, MockDevice>("/net/reactivated/Fprint/Device/0")
        .await?;
    for signal in [
        "verify-swipe-too-short",
        "verify-finger-not-centered",
        "verify-remove-and-retry",
    ] {
        MockDevice::verify_status(iface.signal_emitter(), signal, false).await?;
    }
    MockDevice::verify_status(iface.signal_emitter(), "verify-no-match", true).await?;
    tokio::time::sleep(Duration::from_millis(20)).await;
    let login_iface = login
        .object_server()
        .interface::<_, MockLogin>("/org/freedesktop/login1")
        .await?;
    MockLogin::prepare_for_sleep(login_iface.signal_emitter(), true).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(started.try_recv().is_err());
    MockDevice::verify_status(iface.signal_emitter(), "verify-match", true).await?;
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(!task.is_finished());

    MockLogin::prepare_for_sleep(login_iface.signal_emitter(), false).await?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), started.recv()).await?,
        Some("any".to_owned())
    );
    MockDevice::verify_status(iface.signal_emitter(), "verify-disconnected", true).await?;
    let outcome = tokio::time::timeout(Duration::from_secs(3), task).await???;
    assert_eq!(outcome, Outcome::Disconnected);

    let recorded = statuses.lock().map_err(|_| "lock")?.clone();
    assert!(recorded.contains(&Status::SwipeTooShort));
    assert!(recorded.contains(&Status::FingerNotCentered));
    assert!(recorded.contains(&Status::RemoveAndRetry));
    assert!(recorded.contains(&Status::NoMatch));
    assert_eq!(recorded.last().copied(), Some(Status::Disconnected));
    assert!(Status::Disconnected.is_error());
    let calls = state.lock().map_err(|_| "lock")?.calls.clone();
    assert_eq!(calls.iter().filter(|c| *c == "VerifyStart:any").count(), 2);
    assert!(calls.contains(&"VerifyStop".to_owned()));
    assert!(calls.contains(&"Release".to_owned()));
    Ok(())
}
