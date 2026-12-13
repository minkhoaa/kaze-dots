use crate::{logind::LogindService, property, SystemBus};
use std::time::Duration;

const DISPLAY_SESSION_TIMEOUT: Duration = Duration::from_millis(750);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentSubject {
    Session(String),
    User(u32),
}

impl AgentSubject {
    pub async fn current(bus: SystemBus) -> zbus::Result<Self> {
        if let Some(session) = std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|id| !id.is_empty())
            .or_else(|| {
                std::env::var("KAZE_SESSION_ID")
                    .ok()
                    .filter(|id| !id.is_empty())
            })
        {
            return Ok(Self::Session(session));
        }
        Self::resolve_from_logind(bus, std::process::id(), unsafe { libc::getuid() }).await
    }

    pub async fn resolve_from_logind(bus: SystemBus, pid: u32, uid: u32) -> zbus::Result<Self> {
        let logind = LogindService::new(bus);
        let path = match logind.session_path_for_pid(pid).await {
            Ok(path) => path,
            Err(error) if is_no_session_for_pid_dbus_error(&error) => {
                if let Ok(Ok(Some((id, _)))) =
                    tokio::time::timeout(DISPLAY_SESSION_TIMEOUT, logind.display_session(uid)).await
                {
                    return Ok(Self::Session(id));
                }
                return Ok(Self::User(uid));
            }
            Err(error) => return Err(error),
        };
        let session = logind.session(path.as_str()).await?;
        Ok(Self::Session(property(&session, "Id").await?))
    }
}

pub fn likely_supported(logind_on_bus: bool) -> bool {
    logind_on_bus
        || std::env::var_os("XDG_SESSION_ID").is_some_and(|id| !id.is_empty())
        || std::env::var_os("KAZE_SESSION_ID").is_some_and(|id| !id.is_empty())
}

pub fn no_session_for_pid(error: &str) -> bool {
    error.contains("NoSessionForPID")
        || error.contains("does not belong to any known session")
        || error.to_ascii_lowercase().contains("no session for pid")
}

pub fn is_no_session_for_pid_dbus_error(error: &zbus::Error) -> bool {
    matches!(
        error,
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.login1.NoSessionForPID"
                || name.as_str().ends_with(".NoSessionForPID")
    ) || no_session_for_pid(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_session_for_pid_matches_real_systemd_logind_errors() {
        assert!(no_session_for_pid(
            "org.freedesktop.login1.NoSessionForPID: PID 535707 does not belong to any known session"
        ));
        assert!(no_session_for_pid("org.freedesktop.login1.NoSessionForPID"));
        assert!(no_session_for_pid(
            "PID 42 does not belong to any known session"
        ));
        assert!(no_session_for_pid("No session for pid 1234"));
        assert!(no_session_for_pid("no session for pid"));
        assert!(!no_session_for_pid(
            "org.freedesktop.DBus.Error.AccessDenied: permission denied"
        ));
        assert!(!no_session_for_pid(
            "org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.login1 was not provided"
        ));
    }
}
