use std::future::poll_fn;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kaze_dbus::{zbus, SessionBus, SystemBus};
use tokio::runtime::{Builder, Handle};
use tokio::sync::{oneshot, watch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusRetryPolicy {
    pub initial: Duration,
    pub max: Duration,
}

impl Default for BusRetryPolicy {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(500),
            max: Duration::from_secs(30),
        }
    }
}

pub(crate) fn next_backoff_delay(current: Duration, max: Duration) -> Duration {
    let cap = max.max(Duration::from_millis(1));
    if current.is_zero() {
        return Duration::from_millis(1).min(cap);
    }
    current.saturating_mul(2).min(cap)
}

#[derive(Clone)]
pub struct BusLease<T: Clone> {
    pub generation: u64,
    pub bus: T,
}

#[derive(Clone, Debug)]
enum BusEndpoint {
    Session,
    System,
    #[cfg(test)]
    Address(String),
    #[cfg(test)]
    Disabled,
}

struct BusSlotInner<T: Clone + Send + Sync + 'static> {
    label: &'static str,
    endpoint: BusEndpoint,
    policy: BusRetryPolicy,
    wrap: fn(zbus::Connection) -> T,
    state: watch::Sender<Option<BusLease<T>>>,
    connect_lock: tokio::sync::Mutex<()>,
    generation: AtomicU64,
    err_logged: AtomicBool,
    reconnect_attempts: AtomicU64,
    monitor_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    reconnect_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl<T: Clone + Send + Sync + 'static> Drop for BusSlotInner<T> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.monitor_task.lock() {
            if let Some(handle) = slot.take() {
                handle.abort();
            }
        }
        if let Ok(mut slot) = self.reconnect_task.lock() {
            if let Some(handle) = slot.take() {
                handle.abort();
            }
        }
    }
}

impl<T: Clone + Send + Sync + 'static> BusSlotInner<T> {
    fn new(
        label: &'static str,
        endpoint: BusEndpoint,
        policy: BusRetryPolicy,
        wrap: fn(zbus::Connection) -> T,
    ) -> Arc<Self> {
        let (state, _) = watch::channel(None);
        Arc::new(Self {
            label,
            endpoint,
            policy,
            wrap,
            state,
            connect_lock: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            err_logged: AtomicBool::new(false),
            reconnect_attempts: AtomicU64::new(0),
            monitor_task: Mutex::new(None),
            reconnect_task: Mutex::new(None),
        })
    }

    fn is_disabled(&self) -> bool {
        #[cfg(test)]
        {
            matches!(self.endpoint, BusEndpoint::Disabled)
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    async fn build_connection(&self) -> zbus::Result<zbus::Connection> {
        let builder = match &self.endpoint {
            BusEndpoint::Session => zbus::connection::Builder::session()?,
            BusEndpoint::System => zbus::connection::Builder::system()?,
            #[cfg(test)]
            BusEndpoint::Address(addr) => zbus::connection::Builder::address(addr.as_str())?,
            #[cfg(test)]
            BusEndpoint::Disabled => {
                return Err(zbus::Error::Failure("bus disabled in test".to_owned()));
            }
        };
        let conn = builder.build().await?;
        let _ = conn.object_server();
        tokio::task::yield_now().await;
        Ok(conn)
    }

    fn is_reconnect_running(&self) -> bool {
        self.reconnect_task
            .lock()
            .ok()
            .is_some_and(|slot| slot.as_ref().is_some_and(|handle| !handle.is_finished()))
    }

    fn install_connection(self: &Arc<Self>, conn: zbus::Connection) -> BusLease<T> {
        let next_gen = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
            .max(1);
        let was_unavailable = self.err_logged.swap(false, Ordering::Relaxed);
        if next_gen > 1 || was_unavailable {
            eprintln!("kaze-shell: {} D-Bus connected", self.label);
        }
        let bus = (self.wrap)(conn.clone());
        let lease = BusLease {
            generation: next_gen,
            bus,
        };
        let _ = self.state.send(Some(lease.clone()));
        let weak: Weak<Self> = Arc::downgrade(self);
        let monitor = tokio::spawn(async move {
            wait_for_bus_disconnect(conn).await;
            if let Some(inner) = weak.upgrade() {
                inner.invalidate_internal(next_gen, true).await;
            }
        });
        if let Ok(mut slot) = self.monitor_task.lock() {
            if let Some(prev) = slot.replace(monitor) {
                prev.abort();
            }
        }
        lease
    }

    fn spawn_reconnect_locked(self: &Arc<Self>) {
        if self.is_disabled() {
            return;
        }
        let Ok(mut slot) = self.reconnect_task.lock() else {
            return;
        };
        if slot.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        let policy = self.policy;
        let handle = tokio::spawn(async move {
            let mut delay = policy.initial;
            loop {
                tokio::time::sleep(delay).await;
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let guard = inner.connect_lock.lock().await;
                if inner.state.borrow().is_some() {
                    if let Ok(mut s) = inner.reconnect_task.lock() {
                        *s = None;
                    }
                    return;
                }
                inner.reconnect_attempts.fetch_add(1, Ordering::Relaxed);
                match inner.build_connection().await {
                    Ok(conn) => {
                        let _ = inner.install_connection(conn);
                        if let Ok(mut s) = inner.reconnect_task.lock() {
                            *s = None;
                        }
                        return;
                    }
                    Err(_) => {
                        drop(guard);
                        delay = next_backoff_delay(delay, policy.max);
                    }
                }
            }
        });
        *slot = Some(handle);
    }

    async fn get_lease(self: &Arc<Self>) -> Option<BusLease<T>> {
        if self.is_disabled() {
            return None;
        }
        if let Some(lease) = self.state.borrow().clone() {
            return Some(lease);
        }
        let _guard = self.connect_lock.lock().await;
        if let Some(lease) = self.state.borrow().clone() {
            return Some(lease);
        }
        if self.is_reconnect_running() {
            return None;
        }
        match self.build_connection().await {
            Ok(conn) => Some(self.install_connection(conn)),
            Err(error) => {
                if !self.err_logged.swap(true, Ordering::Relaxed) {
                    eprintln!("kaze-shell: {} D-Bus unavailable: {error}", self.label);
                }
                self.spawn_reconnect_locked();
                None
            }
        }
    }

    async fn invalidate_internal(self: &Arc<Self>, expected_generation: u64, from_monitor: bool) {
        if self.is_disabled() {
            return;
        }
        let _guard = self.connect_lock.lock().await;
        let matches_current = self
            .state
            .borrow()
            .as_ref()
            .is_some_and(|lease| lease.generation == expected_generation);
        if !matches_current {
            return;
        }
        let _ = self.state.send(None);
        if !self.err_logged.swap(true, Ordering::Relaxed) {
            eprintln!(
                "kaze-shell: {} D-Bus disconnected; scheduling reconnect",
                self.label
            );
        }
        self.spawn_reconnect_locked();
        if let Ok(mut slot) = self.monitor_task.lock() {
            if let Some(handle) = slot.take() {
                if !from_monitor {
                    handle.abort();
                }
            }
        }
    }
}

async fn wait_for_bus_disconnect(conn: zbus::Connection) {
    use kaze_dbus::zbus::export::futures_core::Stream;

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg(0, "org.freedesktop.DBus"));
    let Ok(rule) = rule else {
        return;
    };
    let Ok(stream) = zbus::MessageStream::for_match_rule(rule.build(), &conn, Some(1)).await else {
        return;
    };
    let mut stream = std::pin::pin!(stream);
    while matches!(
        poll_fn(|cx| stream.as_mut().poll_next(cx)).await,
        Some(Ok(_))
    ) {}
}

#[derive(Clone)]
pub struct SharedBuses {
    session: Arc<BusSlotInner<SessionBus>>,
    system: Arc<BusSlotInner<SystemBus>>,
}

impl Default for SharedBuses {
    fn default() -> Self {
        let policy = BusRetryPolicy::default();
        Self {
            session: BusSlotInner::new(
                "session",
                BusEndpoint::Session,
                policy,
                SessionBus::from_connection,
            ),
            system: BusSlotInner::new(
                "system",
                BusEndpoint::System,
                policy,
                SystemBus::from_connection,
            ),
        }
    }
}

impl SharedBuses {
    #[cfg(test)]
    pub(crate) fn with_addresses(
        session: Option<String>,
        system: Option<String>,
        policy: BusRetryPolicy,
    ) -> Self {
        let session_ep = session.map_or(BusEndpoint::Disabled, BusEndpoint::Address);
        let system_ep = system.map_or(BusEndpoint::Disabled, BusEndpoint::Address);
        Self {
            session: BusSlotInner::new("session", session_ep, policy, SessionBus::from_connection),
            system: BusSlotInner::new("system", system_ep, policy, SystemBus::from_connection),
        }
    }

    pub async fn session(&self) -> Option<SessionBus> {
        self.session.get_lease().await.map(|lease| lease.bus)
    }

    pub async fn system(&self) -> Option<SystemBus> {
        self.system.get_lease().await.map(|lease| lease.bus)
    }

    pub fn subscribe_session(&self) -> watch::Receiver<Option<BusLease<SessionBus>>> {
        self.session.state.subscribe()
    }

    pub fn subscribe_system(&self) -> watch::Receiver<Option<BusLease<SystemBus>>> {
        self.system.state.subscribe()
    }

    pub async fn invalidate_session(&self, generation: u64) {
        self.session.invalidate_internal(generation, false).await;
    }

    pub async fn invalidate_system(&self, generation: u64) {
        self.system.invalidate_internal(generation, false).await;
    }

    #[cfg(test)]
    pub(crate) fn session_reconnect_attempts(&self) -> u64 {
        self.session.reconnect_attempts.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn system_reconnect_attempts(&self) -> u64 {
        self.system.reconnect_attempts.load(Ordering::Relaxed)
    }
}

pub struct LiveRuntime {
    handle: Handle,
    buses: SharedBuses,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl LiveRuntime {
    pub fn new() -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<Handle, String>>(1);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let thread = thread::Builder::new()
            .name("kaze-async".to_owned())
            .spawn(move || {
                let runtime = match Builder::new_current_thread()
                    .max_blocking_threads(4)
                    .thread_keep_alive(Duration::from_millis(200))
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error.to_string()));
                        return;
                    }
                };
                if ready_tx.send(Ok(runtime.handle().clone())).is_err() {
                    runtime.shutdown_timeout(Duration::from_millis(250));
                    return;
                }
                runtime.block_on(async move {
                    let _ = shutdown_rx.await;
                });
                runtime.shutdown_timeout(Duration::from_millis(250));
            })
            .map_err(|error| error.to_string())?;
        let handle = ready_rx
            .recv()
            .map_err(|_| "async runtime thread exited early".to_owned())??;
        Ok(Self {
            handle,
            buses: SharedBuses::default(),
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn buses(&self) -> SharedBuses {
        self.buses.clone()
    }
}

impl Drop for LiveRuntime {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn notify_wakeup_fd(fd: Option<&Arc<OwnedFd>>) {
    if let Some(fd) = fd {
        let byte = 1u8;
        for _ in 0..8 {
            let written = unsafe { libc::write(fd.as_raw_fd(), (&byte as *const u8).cast(), 1) };
            if written >= 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EINTR) {
                break;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    pub(crate) struct RestartablePrivateBus {
        daemon: Option<Child>,
        _dir: tempfile::TempDir,
        socket_path: PathBuf,
        config_path: PathBuf,
        address: String,
    }

    impl RestartablePrivateBus {
        pub(crate) fn new_stopped() -> Result<Self, Box<dyn std::error::Error>> {
            let dir = tempfile::tempdir()?;
            let socket_path = dir.path().join("bus");
            let config_path = dir.path().join("dbus.conf");
            std::fs::write(
                &config_path,
                format!(
                    "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>",
                    socket_path.display()
                ),
            )?;
            let address = format!("unix:path={}", socket_path.display());
            Ok(Self {
                daemon: None,
                _dir: dir,
                socket_path,
                config_path,
                address,
            })
        }

        pub(crate) fn start(&mut self) -> Result<(), Box<dyn std::error::Error>> {
            self.stop();
            let _ = std::fs::remove_file(&self.socket_path);
            let spawn_daemon = |program: &str| {
                Command::new(program)
                    .arg("--nofork")
                    .arg("--nopidfile")
                    .arg("--print-address=1")
                    .arg("--config-file")
                    .arg(&self.config_path)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
            };
            let mut daemon = match spawn_daemon("dbus-daemon") {
                Ok(child) => child,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    spawn_daemon("/usr/bin/dbus-daemon")?
                }
                Err(err) => return Err(err.into()),
            };
            let stdout = daemon
                .stdout
                .take()
                .ok_or_else(|| std::io::Error::other("missing dbus-daemon stdout"))?;
            let mut line = String::new();
            BufReader::new(stdout).read_line(&mut line)?;
            if !line.trim().starts_with("unix:path=") {
                let _ = daemon.kill();
                let _ = daemon.wait();
                return Err(std::io::Error::other("dbus-daemon did not print address").into());
            }
            self.daemon = Some(daemon);
            Ok(())
        }

        pub(crate) fn stop(&mut self) {
            if let Some(mut child) = self.daemon.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = std::fs::remove_file(&self.socket_path);
        }

        pub(crate) fn address(&self) -> String {
            self.address.clone()
        }

        pub(crate) fn builder(
            &self,
        ) -> kaze_dbus::zbus::Result<kaze_dbus::zbus::connection::Builder<'_>> {
            kaze_dbus::zbus::connection::Builder::address(self.address.as_str())
        }
    }

    impl Drop for RestartablePrivateBus {
        fn drop(&mut self) {
            self.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::RestartablePrivateBus;
    use super::*;

    #[test]
    fn backoff_delay_doubles_and_caps() {
        let max = Duration::from_secs(30);
        let mut d = Duration::from_millis(500);
        d = next_backoff_delay(d, max);
        assert_eq!(d, Duration::from_secs(1));
        d = next_backoff_delay(d, max);
        assert_eq!(d, Duration::from_secs(2));
        d = next_backoff_delay(Duration::from_secs(20), max);
        assert_eq!(d, Duration::from_secs(30));
        assert_eq!(
            next_backoff_delay(Duration::ZERO, Duration::from_millis(10)),
            Duration::from_millis(1)
        );
    }

    #[tokio::test]
    async fn shared_buses_recovers_from_initial_failure_and_socket_drop_with_bounded_backoff(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        let policy = BusRetryPolicy {
            initial: Duration::from_millis(30),
            max: Duration::from_millis(80),
        };
        let buses = SharedBuses::with_addresses(Some(bus_daemon.address()), None, policy);
        let mut rx = buses.subscribe_session();

        let (first, second) = tokio::join!(buses.session(), buses.session());
        assert!(first.is_none());
        assert!(second.is_none());

        tokio::time::sleep(Duration::from_millis(180)).await;
        let attempts = buses.session_reconnect_attempts();
        assert!(
            (1..=6).contains(&attempts),
            "expected bounded backoff attempts, got {attempts}"
        );

        bus_daemon.start()?;
        tokio::time::timeout(Duration::from_secs(3), rx.wait_for(|opt| opt.is_some())).await??;
        let lease1 = rx.borrow().clone().expect("gen 1 lease");
        assert_eq!(lease1.generation, 1);
        assert!(lease1.bus.name_has_owner("org.freedesktop.DBus").await?);

        let same = buses.session().await.expect("cached bus");
        assert_eq!(
            same.connection().unique_name().map(|n| n.as_str()),
            lease1.bus.connection().unique_name().map(|n| n.as_str())
        );

        bus_daemon.stop();
        tokio::time::timeout(Duration::from_secs(3), rx.wait_for(|opt| opt.is_none())).await??;

        bus_daemon.start()?;
        tokio::time::timeout(
            Duration::from_secs(3),
            rx.wait_for(|opt| opt.as_ref().is_some_and(|l| l.generation > 1)),
        )
        .await??;
        let lease2 = rx.borrow().clone().expect("gen 2 lease");
        assert_eq!(lease2.generation, 2);
        assert!(lease2.bus.name_has_owner("org.freedesktop.DBus").await?);

        buses.invalidate_session(1).await;
        assert_eq!(rx.borrow().as_ref().map(|l| l.generation), Some(2));
        Ok(())
    }
}
