use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kaze_dbus::{zbus, SessionBus, SystemBus};
use tokio::runtime::{Builder, Handle};
use tokio::sync::{oneshot, OnceCell};

#[derive(Clone, Default)]
pub struct SharedBuses {
    session: Arc<OnceCell<SessionBus>>,
    system: Arc<OnceCell<SystemBus>>,
}

impl SharedBuses {
    pub async fn session(&self) -> Option<SessionBus> {
        self.session
            .get_or_try_init(|| async {
                let conn = zbus::connection::Builder::session()?.build().await?;
                let _ = conn.object_server();
                tokio::task::yield_now().await;
                Ok::<SessionBus, zbus::Error>(SessionBus::from_connection(conn))
            })
            .await
            .ok()
            .cloned()
    }

    pub async fn system(&self) -> Option<SystemBus> {
        self.system
            .get_or_try_init(|| async {
                let conn = zbus::connection::Builder::system()?.build().await?;
                let _ = conn.object_server();
                tokio::task::yield_now().await;
                Ok::<SystemBus, zbus::Error>(SystemBus::from_connection(conn))
            })
            .await
            .ok()
            .cloned()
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
        unsafe {
            let _ = libc::write(fd.as_raw_fd(), (&byte as *const u8).cast(), 1);
        }
    }
}
