use crate::{call, polkit::polkit_session_support, property, proxy, SystemBus};
use futures_util::{Stream, StreamExt};
use zbus::{
    zvariant::{OwnedFd, OwnedObjectPath},
    Proxy,
};

const NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const USER: &str = "org.freedesktop.login1.User";

#[derive(Clone, Copy, Debug)]
pub enum PowerAction {
    PowerOff,
    Reboot,
    Suspend,
    Hibernate,
    HybridSleep,
    SuspendThenHibernate,
}

impl PowerAction {
    fn method(self) -> &'static str {
        match self {
            Self::PowerOff => "PowerOff",
            Self::Reboot => "Reboot",
            Self::Suspend => "Suspend",
            Self::Hibernate => "Hibernate",
            Self::HybridSleep => "HybridSleep",
            Self::SuspendThenHibernate => "SuspendThenHibernate",
        }
    }
}

pub struct LogindService(SystemBus);

impl LogindService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }

    pub async fn manager(&self) -> zbus::Result<Proxy<'static>> {
        proxy(self.0.connection(), NAME, PATH, MANAGER).await
    }

    pub async fn session_path(&self) -> zbus::Result<OwnedObjectPath> {
        let manager = self.manager().await?;
        if let Some(id) = std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|id| !id.is_empty())
        {
            if let Ok(path) = call(&manager, "GetSession", &(id,)).await {
                return Ok(path);
            }
        }
        self.session_path_for_pid_or_user(std::process::id(), unsafe { libc::getuid() })
            .await
    }

    pub async fn session_path_for_pid(&self, pid: u32) -> zbus::Result<OwnedObjectPath> {
        let manager = self.manager().await?;
        call(&manager, "GetSessionByPID", &(pid,)).await
    }

    pub async fn display_session(
        &self,
        uid: u32,
    ) -> zbus::Result<Option<(String, OwnedObjectPath)>> {
        let manager = self.manager().await?;
        let user_path: OwnedObjectPath = call(&manager, "GetUser", &(uid,)).await?;
        let user = proxy(self.0.connection(), NAME, user_path.as_str(), USER).await?;
        let (id, path): (String, OwnedObjectPath) = property(&user, "Display").await?;
        if id.is_empty() || path.as_str() == "/" {
            return Ok(None);
        }
        Ok(Some((id, path)))
    }

    pub async fn session_path_for_pid_or_user(
        &self,
        pid: u32,
        uid: u32,
    ) -> zbus::Result<OwnedObjectPath> {
        match self.session_path_for_pid(pid).await {
            Ok(path) => Ok(path),
            Err(error) if polkit_session_support::is_no_session_for_pid_dbus_error(&error) => {
                match tokio::time::timeout(
                    std::time::Duration::from_millis(750),
                    self.display_session(uid),
                )
                .await
                {
                    Ok(Ok(Some((_, path)))) => Ok(path),
                    _ => Err(error),
                }
            }
            Err(error) => Err(error),
        }
    }

    pub async fn session<'a>(&self, path: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, SESSION).await
    }

    pub async fn session_properties(&self, path: &str) -> zbus::Result<crate::Properties> {
        crate::all_properties(&self.session(path).await?).await
    }

    pub async fn set_locked_hint(&self, path: &str, locked: bool) -> zbus::Result<()> {
        call(&self.session(path).await?, "SetLockedHint", &(locked,)).await
    }

    pub async fn prepare_for_sleep(&self) -> zbus::Result<impl Stream<Item = bool> + use<>> {
        let signals = self
            .manager()
            .await?
            .receive_signal("PrepareForSleep")
            .await?;
        Ok(signals.filter_map(|message| async move { message.body().deserialize::<bool>().ok() }))
    }

    pub async fn session_lock_events(
        &self,
        path: &str,
    ) -> zbus::Result<impl Stream<Item = bool> + use<>> {
        let session = self.session(path).await?;
        let lock = session.receive_signal("Lock").await?;
        let unlock = session.receive_signal("Unlock").await?;
        Ok(futures_util::stream::select(
            lock.map(|_| true),
            unlock.map(|_| false),
        ))
    }

    pub async fn perform(&self, action: PowerAction, interactive: bool) -> zbus::Result<()> {
        call(&self.manager().await?, action.method(), &(interactive,)).await
    }

    pub async fn can(&self, action: PowerAction) -> zbus::Result<String> {
        call(
            &self.manager().await?,
            &format!("Can{}", action.method()),
            &(),
        )
        .await
    }

    pub async fn inhibit_idle(&self) -> zbus::Result<OwnedFd> {
        call(
            &self.manager().await?,
            "Inhibit",
            &("idle", "kaze-shell", "Caffeine", "block"),
        )
        .await
    }

    pub async fn inhibit_sleep_delay(&self) -> zbus::Result<OwnedFd> {
        call(
            &self.manager().await?,
            "Inhibit",
            &("sleep", "kaze-shell", "Lock before sleep", "delay"),
        )
        .await
    }
}
