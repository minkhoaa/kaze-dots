use crate::{
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Lock,
    Logout,
    Suspend,
    LockAndSuspend,
    Reboot,
    RebootUefi,
    Shutdown,
    Command(String),
}

impl SessionAction {
    fn metadata(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Lock => ("lock", "Lock", "lock", "lock screen session"),
            Self::Logout => (
                "logout",
                "Log out",
                "logout",
                "logout log out sign out exit session",
            ),
            Self::Suspend => ("suspend", "Suspend", "moon", "suspend sleep pause"),
            Self::LockAndSuspend => (
                "lock_and_suspend",
                "Lock and suspend",
                "lock",
                "lock and suspend sleep pause",
            ),
            Self::Reboot => ("reboot", "Reboot", "restart", "reboot restart"),
            Self::RebootUefi => (
                "reboot_uefi",
                "Reboot to firmware",
                "settings",
                "reboot uefi bios firmware setup",
            ),
            Self::Shutdown => (
                "shutdown",
                "Shut down",
                "power",
                "shutdown shut down power off poweroff",
            ),
            Self::Command(_) => (
                "command",
                "Custom command",
                "terminal",
                "custom command action",
            ),
        }
    }
}

pub struct SessionEntry {
    pub action: SessionAction,
    pub enabled: bool,
    pub label: Option<String>,
    pub glyph: Option<String>,
    pub command_override: Option<String>,
}

pub struct SessionProvider {
    pub actions: Vec<SessionEntry>,
    pub lock_enabled: bool,
}

impl SessionProvider {
    fn available(&self, entry: &SessionEntry) -> bool {
        entry.enabled
            && (self.lock_enabled
                || !matches!(
                    entry.action,
                    SessionAction::Lock | SessionAction::LockAndSuspend
                ))
            && !matches!(&entry.action, SessionAction::Command(s) if s.trim().is_empty())
    }
}

impl LauncherProvider for SessionProvider {
    fn id(&self) -> &str {
        "Session"
    }
    fn default_prefix(&self) -> &str {
        "session"
    }
    fn supports_grid(&self) -> bool {
        true
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let mut results: Vec<_> = self
            .actions
            .iter()
            .enumerate()
            .filter(|(_, e)| self.available(e))
            .filter_map(|(i, entry)| {
                let (key, title, glyph, aliases) = entry.action.metadata();
                let title = entry
                    .label
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(title);
                let command = entry
                    .command_override
                    .as_deref()
                    .or(match &entry.action {
                        SessionAction::Command(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let s = score(
                    text.trim(),
                    &format!("{title} {key} {aliases} {command}").to_ascii_lowercase(),
                );
                s.is_finite().then(|| LauncherResult {
                    id: format!("session:{i}:{key}"),
                    provider_id: self.id().into(),
                    title: title.into(),
                    glyph_name: entry
                        .glyph
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(glyph)
                        .into(),
                    subtitle: if command.is_empty() {
                        "Session action"
                    } else {
                        "Run command"
                    }
                    .into(),
                    score: s,
                    ..Default::default()
                })
            })
            .collect();
        rank(&mut results, 50);
        results
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        let (index, key) = result.id.strip_prefix("session:")?.split_once(':')?;
        let entry = self.actions.get(index.parse::<usize>().ok()?)?;
        (self.available(entry)
            && result.provider_id == self.id()
            && entry.action.metadata().0 == key)
            .then(|| {
                entry
                    .command_override
                    .as_ref()
                    .filter(|cmd| !cmd.trim().is_empty())
                    .map_or_else(
                        || Activation::Session(entry.action.clone()),
                        |cmd| Activation::RunCommand(cmd.clone()),
                    )
            })
    }
}
