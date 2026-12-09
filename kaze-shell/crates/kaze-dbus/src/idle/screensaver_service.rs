use futures_util::{pin_mut, StreamExt};
use std::{
    collections::{btree_map::Entry, BTreeMap},
    sync::Arc,
};
use tokio::{
    sync::{watch, Mutex},
    task::JoinHandle,
};
use zbus::{connection::Builder, fdo, message::Header, object_server::SignalEmitter, Connection};

pub const NAME: &str = "org.freedesktop.ScreenSaver";
pub const PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];
const MAX_INHIBITORS: usize = 1024;
const MAX_INHIBITOR_TEXT_BYTES: usize = 256;

fn truncate_text(mut value: String) -> String {
    if value.len() > MAX_INHIBITOR_TEXT_BYTES {
        let end = value.floor_char_boundary(MAX_INHIBITOR_TEXT_BYTES);
        value.truncate(end);
    }
    value
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inhibitor {
    pub application: String,
    pub reason: String,
    pub owner: String,
}

#[derive(Default)]
struct State {
    next: u32,
    entries: BTreeMap<u32, Inhibitor>,
    logind: bool,
}

impl State {
    fn insert(&mut self, entry: Inhibitor) -> Option<u32> {
        if self.entries.len() >= MAX_INHIBITORS {
            return None;
        }
        loop {
            self.next = self.next.wrapping_add(1).max(1);
            if let Entry::Vacant(slot) = self.entries.entry(self.next) {
                slot.insert(entry);
                return Some(self.next);
            }
        }
    }
}

#[derive(Clone)]
pub struct ScreenSaver {
    state: Arc<Mutex<State>>,
    changes: watch::Sender<usize>,
}

impl Default for ScreenSaver {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            changes: watch::channel(0).0,
        }
    }
}

impl ScreenSaver {
    pub fn subscribe(&self) -> watch::Receiver<usize> {
        self.changes.subscribe()
    }

    pub async fn inhibitors(&self) -> BTreeMap<u32, Inhibitor> {
        self.state.lock().await.entries.clone()
    }

    pub async fn set_logind_inhibited(&self, block_inhibited: &str) {
        let mut state = self.state.lock().await;
        state.logind = block_inhibited.split(':').any(|kind| kind == "idle");
        self.publish(&state);
    }

    fn publish(&self, state: &State) {
        self.changes.send_if_modified(|previous| {
            let count = state.entries.len() + usize::from(state.logind);
            let changed = *previous != count;
            *previous = count;
            changed
        });
    }

    async fn disconnect(&self, owner: &str) {
        let mut state = self.state.lock().await;
        state.entries.retain(|_, entry| entry.owner != owner);
        self.publish(&state);
    }
}

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaver {
    async fn inhibit(
        &self,
        application_name: String,
        reason_for_inhibit: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<u32> {
        let owner = header
            .sender()
            .ok_or_else(|| fdo::Error::AccessDenied("Missing sender".into()))?
            .as_str();
        let mut state = self.state.lock().await;
        if !crate::system_bus::name_has_owner(connection, owner).await? {
            return Err(fdo::Error::NameHasNoOwner(owner.into()));
        }
        let cookie = state
            .insert(Inhibitor {
                application: truncate_text(application_name),
                reason: truncate_text(reason_for_inhibit),
                owner: owner.into(),
            })
            .ok_or_else(|| fdo::Error::LimitsExceeded("Inhibitor limit exceeded".into()))?;
        self.publish(&state);
        Ok(cookie)
    }

    #[zbus(name = "UnInhibit")]
    async fn uninhibit(&self, cookie: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let mut state = self.state.lock().await;
        if let Entry::Occupied(entry) = state.entries.entry(cookie) {
            if !header
                .sender()
                .is_some_and(|sender| sender.as_str() == entry.get().owner)
            {
                return Err(fdo::Error::AccessDenied(
                    "Inhibitor belongs to another peer".into(),
                ));
            }
            entry.remove();
            self.publish(&state);
        }
        Ok(())
    }

    #[zbus(signal)]
    async fn active_changed(emitter: &SignalEmitter<'_>, active: bool) -> zbus::Result<()>;
}

pub struct ScreenSaverService {
    connection: Connection,
    saver: ScreenSaver,
    cleanup: JoinHandle<()>,
}

impl ScreenSaverService {
    pub async fn start(builder: Builder<'_>) -> zbus::Result<Self> {
        let saver = ScreenSaver::default();
        let connection = builder
            .serve_at(PATHS[0], saver.clone())?
            .serve_at(PATHS[1], saver.clone())?
            .build()
            .await?;
        Self::finish_start(connection, saver).await
    }

    pub async fn start_on(connection: Connection) -> zbus::Result<Self> {
        let saver = ScreenSaver::default();
        for path in PATHS {
            if !connection.object_server().at(path, saver.clone()).await? {
                let _ = connection
                    .object_server()
                    .remove::<ScreenSaver, _>(path)
                    .await;
                connection.object_server().at(path, saver.clone()).await?;
            }
        }
        Self::finish_start(connection, saver).await
    }

    async fn finish_start(connection: Connection, saver: ScreenSaver) -> zbus::Result<Self> {
        let changes = match crate::session_bus_poll_source::name_changes(&connection).await {
            Ok(changes) => changes,
            Err(error) => {
                for path in PATHS {
                    let _ = connection
                        .object_server()
                        .remove::<ScreenSaver, _>(path)
                        .await;
                }
                return Err(error);
            }
        };
        if let Err(error) = connection
            .request_name_with_flags(NAME, fdo::RequestNameFlags::DoNotQueue.into())
            .await
        {
            for path in PATHS {
                let _ = connection
                    .object_server()
                    .remove::<ScreenSaver, _>(path)
                    .await;
            }
            return Err(error);
        }
        let state = saver.clone();
        let cleanup = tokio::spawn(async move {
            pin_mut!(changes);
            while let Some(change) = changes.next().await {
                if change.name.as_str().starts_with(':') && change.owner.is_none() {
                    state.disconnect(change.name.as_str()).await;
                }
            }
            let mut inner = state.state.lock().await;
            inner.entries.clear();
            state.publish(&inner);
        });
        Ok(Self {
            connection,
            saver,
            cleanup,
        })
    }

    pub fn state(&self) -> &ScreenSaver {
        &self.saver
    }

    pub async fn emit_active_changed(&self, active: bool) -> zbus::Result<()> {
        for path in PATHS {
            ScreenSaver::active_changed(&SignalEmitter::new(&self.connection, path)?, active)
                .await?;
        }
        Ok(())
    }
}

impl Drop for ScreenSaverService {
    fn drop(&mut self) {
        self.cleanup.abort();
    }
}
