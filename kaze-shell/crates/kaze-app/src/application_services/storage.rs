use super::*;
use kaze_wayland::shell_wl::clipboard_service::{
    ClipboardPersistenceState as State, ClipboardService,
};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryKind {
    Clipboard,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StorageAction {
    Retry(HistoryKind),
    Reset(HistoryKind),
}

pub(crate) fn diagnostic(state: State) -> &'static str {
    match state {
        State::Ready => "Ready - encrypted storage available",
        State::Opening => "Opening encrypted storage",
        State::Unavailable => "Unavailable - retry to open storage",
        State::Cancelled => "Unavailable - key request cancelled",
        State::DeniedOrLocked => "Locked - unlock the keyring and retry",
        State::MissingKey => "Unavailable - restore the original storage key",
        State::RecoveryRequired => "Recovery required - check the key and history file",
        State::BackendError => "Error - check storage permissions and disk space",
    }
}

fn backup(path: &Path, assets: bool) -> io::Result<PathBuf> {
    let root = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = path.with_extension(format!("{timestamp}.bak"));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => {
            let meta = file.metadata()?;
            if !meta.is_file() || meta.nlink() != 1 || meta.uid() != unsafe { libc::geteuid() } {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.sync_all()?;
            fs::rename(
                path,
                dir.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?),
            )?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if assets {
        let name = "notification_history_assets";
        if root.join(name).try_exists()? {
            fs::rename(root.join(name), dir.join(name))?;
        }
    }
    File::open(&dir)?.sync_all()?;
    File::open(root)?.sync_all()?;
    Ok(dir)
}

impl BackendServices {
    pub(crate) fn notification_status(&self) -> String {
        let state = match self.storage_key_provider() {
            Some(provider) if provider.state() != StorageKeyState::Ready => {
                EncryptedClipboardPersistence::map_state(provider.state())
            }
            _ => match self.notification_persistence {
                NotificationPersistence::Ready(_) if self.notification_error.is_none() => {
                    State::Ready
                }
                NotificationPersistence::RecoveryRequired(_) => State::RecoveryRequired,
                _ if self.notification_error.is_some() => State::BackendError,
                _ => State::Unavailable,
            },
        };
        match &self.notification_error {
            Some(error) if state == State::BackendError => format!("Error: {error}"),
            Some(error) if state == State::RecoveryRequired => {
                format!("Recovery required: {error}")
            }
            _ => diagnostic(state).into(),
        }
    }

    pub(crate) fn storage_action(
        &mut self,
        action: StorageAction,
        clipboard: Option<&mut ClipboardService>,
    ) -> io::Result<()> {
        let provider = self.ensure_storage_key_provider();
        if matches!(action, StorageAction::Retry(_)) && provider.state() != StorageKeyState::Ready {
            provider.retry();
        }
        if matches!(action, StorageAction::Reset(_)) && provider.state() != StorageKeyState::Ready {
            return Err(io::Error::other(
                "Unlock or restore the key before resetting",
            ));
        }
        match action {
            StorageAction::Retry(HistoryKind::Notifications) => {
                self.notification_persistence = NotificationPersistence::Pending;
                self.sync_encrypted_notification_history()?;
            }
            StorageAction::Reset(HistoryKind::Notifications) => {
                let key = provider
                    .derive_key(StorageKeyPurpose::NotificationHistory)
                    .ok_or_else(|| io::Error::other("Missing key"))?;
                let path = self.notification_history_path();
                let store = self.notification_history_store()?;
                backup(&path, true)?;
                store.save(&Default::default(), &key)?;
                store.load(&key)?;
                provider.note_encrypted_data_exists();
                self.notifications.clear_history();
                self.notification_persistence = NotificationPersistence::Pending;
                self.save_encrypted_notification_history()?;
            }
            StorageAction::Retry(HistoryKind::Clipboard)
            | StorageAction::Reset(HistoryKind::Clipboard) => {
                let clipboard = clipboard
                    .filter(|c| c.history_retention())
                    .ok_or_else(|| io::Error::other("Clipboard history unavailable"))?;
                if matches!(action, StorageAction::Reset(_)) {
                    let path = self.clipboard_history_path();
                    let key = provider
                        .derive_key(StorageKeyPurpose::ClipboardHistory)
                        .ok_or_else(|| io::Error::other("Missing key"))?;
                    backup(&path, false)?;
                    if !write_encrypted_file(
                        &path,
                        b"[]",
                        &key,
                        &EncryptedClipboardPersistence::context(),
                    ) {
                        return Err(io::Error::other("Could not create fresh clipboard storage"));
                    }
                    provider.note_encrypted_data_exists();
                    let mut store = self.encrypted_clipboard_persistence();
                    store.load().map_err(|s| io::Error::other(diagnostic(s)))?;
                    clipboard.clear_history();
                    clipboard.set_persistence(store);
                } else {
                    clipboard.retry_persistence();
                }
                clipboard.sync_persistence();
            }
        }
        Ok(())
    }
}
