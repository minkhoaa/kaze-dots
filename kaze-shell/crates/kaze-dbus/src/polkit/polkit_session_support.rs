use crate::{logind::LogindService, property, SystemBus};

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
        {
            return Ok(Self::Session(session));
        }
        let logind = LogindService::new(bus);
        let path = match logind.session_path().await {
            Ok(path) => path,
            Err(error) if no_session_for_pid(&error.to_string()) => {
                return Ok(Self::User(unsafe { libc::getuid() }))
            }
            Err(error) => return Err(error),
        };
        let session = logind.session(path.as_str()).await?;
        Ok(Self::Session(property(&session, "Id").await?))
    }
}

pub fn likely_supported(logind_on_bus: bool) -> bool {
    logind_on_bus || std::env::var_os("XDG_SESSION_ID").is_some_and(|id| !id.is_empty())
}

pub fn no_session_for_pid(error: &str) -> bool {
    error.contains("No session for pid")
}
