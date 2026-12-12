use std::collections::VecDeque;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kaze_auth as _;
use kaze_calendar as _;
use kaze_capture as _;
use kaze_compositors as _;
use kaze_config::config_service::{ConfigPaths, ConfigService};
use kaze_config::config_types::StorageKeySource as ConfigStorageKeySource;
use kaze_core::core::poll_source::PollSource;
use kaze_dbus as _;
use kaze_hooks as _;
use kaze_idle as _;
use kaze_ipc as _;
use kaze_launcher as _;
use kaze_net as _;
use kaze_notification::notification_history_store::{HistorySnapshot, HistoryStore};
use kaze_pipewire as _;
use kaze_scripting as _;
use kaze_security::{
    read_encrypted_file, write_encrypted_file, EncryptedReadStatus, EncryptionContext, SecretStore,
    SecretStorePollSource, SecureKey, StorageKeyProvider, StorageKeyPurpose, StorageKeySource,
    StorageKeyState,
};
use kaze_system as _;
use kaze_theme as _;
use kaze_wayland::shell_wl::clipboard_service::{
    ClipboardEntry, ClipboardPersistence, ClipboardPersistenceState,
};

const MAX_CLIPBOARD_PERSIST_BYTES: usize = 80 * 1024 * 1024;

pub struct EncryptedClipboardPersistence {
    path: PathBuf,
    provider: Arc<StorageKeyProvider>,
}

impl EncryptedClipboardPersistence {
    pub fn new(path: impl Into<PathBuf>, provider: Arc<StorageKeyProvider>) -> Self {
        Self {
            path: path.into(),
            provider,
        }
    }

    fn map_state(state: StorageKeyState) -> ClipboardPersistenceState {
        match state {
            StorageKeyState::Opening => ClipboardPersistenceState::Opening,
            StorageKeyState::Ready => ClipboardPersistenceState::Ready,
            StorageKeyState::Unavailable => ClipboardPersistenceState::Unavailable,
            StorageKeyState::Cancelled => ClipboardPersistenceState::Cancelled,
            StorageKeyState::DeniedOrLocked => ClipboardPersistenceState::DeniedOrLocked,
            StorageKeyState::MissingKey => ClipboardPersistenceState::MissingKey,
            StorageKeyState::BackendError => ClipboardPersistenceState::BackendError,
        }
    }

    fn context() -> EncryptionContext {
        EncryptionContext {
            purpose: "clipboard-history-v1".to_owned(),
            object_id: "history".to_owned(),
        }
    }
}

impl ClipboardPersistence for EncryptedClipboardPersistence {
    fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
        let state = self.provider.state();
        if state != StorageKeyState::Ready {
            return Err(Self::map_state(state));
        }
        let key = self
            .provider
            .derive_key(StorageKeyPurpose::ClipboardHistory)
            .ok_or(ClipboardPersistenceState::MissingKey)?;
        let result = read_encrypted_file(
            &self.path,
            &key,
            &Self::context(),
            MAX_CLIPBOARD_PERSIST_BYTES,
        );
        if result.status == EncryptedReadStatus::NotFound {
            return Ok(Vec::new());
        }
        if matches!(
            result.status,
            EncryptedReadStatus::InvalidHeader
                | EncryptedReadStatus::UnsupportedVersion
                | EncryptedReadStatus::UnsupportedAlgorithm
                | EncryptedReadStatus::Oversized
                | EncryptedReadStatus::Truncated
                | EncryptedReadStatus::AuthenticationFailed
        ) {
            return Err(ClipboardPersistenceState::RecoveryRequired);
        }
        if !result.succeeded() {
            return Err(ClipboardPersistenceState::BackendError);
        }
        serde_json::from_slice(&result.plaintext)
            .map_err(|_| ClipboardPersistenceState::RecoveryRequired)
    }

    fn save(
        &mut self,
        entries: &VecDeque<ClipboardEntry>,
    ) -> Result<(), ClipboardPersistenceState> {
        let state = self.provider.state();
        if state != StorageKeyState::Ready {
            return Err(Self::map_state(state));
        }
        let key = self
            .provider
            .derive_key(StorageKeyPurpose::ClipboardHistory)
            .ok_or(ClipboardPersistenceState::MissingKey)?;
        let data =
            serde_json::to_vec(entries).map_err(|_| ClipboardPersistenceState::BackendError)?;
        if data.len() > MAX_CLIPBOARD_PERSIST_BYTES {
            return Err(ClipboardPersistenceState::BackendError);
        }
        if !write_encrypted_file(&self.path, &data, &key, &Self::context()) {
            return Err(ClipboardPersistenceState::BackendError);
        }
        self.provider.note_encrypted_data_exists();
        Ok(())
    }
}

struct LazyStorageKeySlot {
    secret_store: Option<Arc<SecretStore>>,
    storage_key_provider: Option<Arc<StorageKeyProvider>>,
    source: ConfigStorageKeySource,
    key_file: String,
    encrypted_data_exists: bool,
}

impl LazyStorageKeySlot {
    fn new(source: ConfigStorageKeySource, key_file: String, encrypted_data_exists: bool) -> Self {
        Self {
            secret_store: None,
            storage_key_provider: None,
            source,
            key_file,
            encrypted_data_exists,
        }
    }

    fn ensure(&mut self) -> Arc<StorageKeyProvider> {
        if let Some(provider) = &self.storage_key_provider {
            return Arc::clone(provider);
        }
        let (store, provider) = crate::live_services::create_storage_key_provider(
            self.source,
            self.key_file.clone(),
            self.encrypted_data_exists,
        );
        self.secret_store = Some(store);
        self.storage_key_provider = Some(Arc::clone(&provider));
        provider
    }
}

pub struct LazyEncryptedClipboardPersistence {
    path: PathBuf,
    legacy_path: PathBuf,
    slot: Arc<Mutex<LazyStorageKeySlot>>,
}

impl LazyEncryptedClipboardPersistence {
    pub fn new(
        path: impl Into<PathBuf>,
        legacy_path: impl Into<PathBuf>,
        source: ConfigStorageKeySource,
        key_file: String,
        encrypted_data_exists: bool,
    ) -> Self {
        Self::with_slot(
            path,
            legacy_path,
            Arc::new(Mutex::new(LazyStorageKeySlot::new(
                source,
                key_file,
                encrypted_data_exists,
            ))),
        )
    }

    fn with_slot(
        path: impl Into<PathBuf>,
        legacy_path: impl Into<PathBuf>,
        slot: Arc<Mutex<LazyStorageKeySlot>>,
    ) -> Self {
        Self {
            path: path.into(),
            legacy_path: legacy_path.into(),
            slot,
        }
    }

    pub fn storage_key_provider(&self) -> Option<Arc<StorageKeyProvider>> {
        self.slot
            .lock()
            .ok()
            .and_then(|slot| slot.storage_key_provider.clone())
    }

    fn ensure_provider(&self) -> Option<Arc<StorageKeyProvider>> {
        self.slot.lock().ok().map(|mut slot| slot.ensure())
    }
}

impl ClipboardPersistence for LazyEncryptedClipboardPersistence {
    fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
        let existing_provider = self.storage_key_provider();
        let provider = match existing_provider {
            Some(provider) => provider,
            None => {
                if !self.path.is_file() && !self.legacy_path.is_file() {
                    return Ok(Vec::new());
                }
                self.ensure_provider()
                    .ok_or(ClipboardPersistenceState::BackendError)?
            }
        };
        EncryptedClipboardPersistence::new(&self.path, provider).load()
    }

    fn save(
        &mut self,
        entries: &VecDeque<ClipboardEntry>,
    ) -> Result<(), ClipboardPersistenceState> {
        let existing_provider = self.storage_key_provider();
        let provider = match existing_provider {
            Some(provider) => provider,
            None => {
                if entries.is_empty() && !self.path.is_file() {
                    return Ok(());
                }
                self.ensure_provider()
                    .ok_or(ClipboardPersistenceState::BackendError)?
            }
        };
        EncryptedClipboardPersistence::new(&self.path, provider).save(entries)
    }
}

pub struct BackendServices {
    pub config: ConfigService,
    pub config_root: PathBuf,
    pub notifications: kaze_notification::NotificationManager,
    pub idle: kaze_idle::idle_manager::IdleManager,
    pub aux_wayland_idle: bool,
    storage_key_slot: Arc<Mutex<LazyStorageKeySlot>>,
    live: bool,
    services: Vec<&'static str>,
}

impl BackendServices {
    pub fn new_headless(config_root: impl Into<PathBuf>) -> Result<Self, String> {
        Self::build(config_root.into(), false)
    }

    pub fn new_live() -> Result<Self, String> {
        let paths = ConfigPaths::from_environment();
        Self::build(paths.config_dir, true)
    }

    fn build(config_root: PathBuf, live: bool) -> Result<Self, String> {
        let mut paths = if live {
            let mut paths = ConfigPaths::from_environment();
            paths.config_dir = config_root.clone();
            paths
        } else {
            ConfigPaths::new(&config_root, config_root.join("state"))
        };
        if !live {
            paths.system_dirs.clear();
        }
        let config = ConfigService::new(paths).map_err(|error| error.to_string())?;
        let services = vec![
            "config",
            "system",
            "ipc",
            "net",
            "security",
            "hooks",
            "wayland",
            "theme",
            "compositors",
            "dbus",
            "pipewire",
            "auth",
            "idle",
            "launcher",
            "notification",
            "calendar",
            "capture",
            "scripting",
        ];
        let storage_cfg = &config.config().storage;
        let storage_key_slot = Arc::new(Mutex::new(LazyStorageKeySlot::new(
            storage_cfg.key_source,
            storage_cfg.key_file.clone(),
            false,
        )));
        Ok(Self {
            config,
            config_root,
            notifications: kaze_notification::NotificationManager::default(),
            idle: kaze_idle::idle_manager::IdleManager::default(),
            aux_wayland_idle: false,
            storage_key_slot,
            live,
            services,
        })
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    pub fn initialized_service_names(&self) -> &[&'static str] {
        &self.services
    }

    pub fn state_dir(&self) -> PathBuf {
        self.config
            .paths()
            .state_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map_or_else(|| self.config_root.join("state"), PathBuf::from)
    }

    pub fn clipboard_history_path(&self) -> PathBuf {
        self.state_dir().join("clipboard-history.enc")
    }

    pub fn clipboard_archive_path(&self) -> PathBuf {
        crate::clipboard_archive::resolve_archive_path(
            &self.state_dir(),
            &self.config.config().shell.clipboard_text_archive_path,
        )
    }

    pub fn storage_key_default_path(&self) -> PathBuf {
        self.state_dir().join("storage.key")
    }

    pub fn notification_history_path(&self) -> PathBuf {
        self.state_dir().join("notification-history.enc")
    }

    pub fn calendar_cache_path(&self) -> PathBuf {
        self.state_dir().join("calendar-cache.enc")
    }

    pub fn has_encrypted_state(&self) -> bool {
        self.clipboard_history_path().is_file()
            || self.notification_history_path().is_file()
            || self.calendar_cache_path().is_file()
    }

    fn storage_config_params(&self) -> (StorageKeySource, String, bool) {
        let storage = &self.config.config().storage;
        let source = match storage.key_source {
            ConfigStorageKeySource::SecretService => StorageKeySource::SecretService,
            ConfigStorageKeySource::File => StorageKeySource::File,
        };
        (source, storage.key_file.clone(), self.has_encrypted_state())
    }

    pub fn ensure_storage_key_provider(&mut self) -> Arc<StorageKeyProvider> {
        let storage = &self.config.config().storage;
        let key_source = storage.key_source;
        let key_file = storage.key_file.clone();
        let exists = self.has_encrypted_state();
        if let Ok(mut slot) = self.storage_key_slot.lock() {
            slot.source = key_source;
            slot.key_file = key_file;
            slot.encrypted_data_exists |= exists;
            return slot.ensure();
        }
        let (_, provider) = crate::live_services::create_storage_key_provider(
            key_source,
            self.config.config().storage.key_file.clone(),
            exists,
        );
        provider
    }

    pub fn reconfigure_storage_key_provider(&mut self) {
        let (source, key_file, exists) = self.storage_config_params();
        let cfg_source = self.config.config().storage.key_source;
        if let Ok(mut slot) = self.storage_key_slot.lock() {
            slot.source = cfg_source;
            slot.key_file = key_file.clone();
            slot.encrypted_data_exists |= exists;
            if let Some(provider) = &slot.storage_key_provider {
                provider.configure(source, key_file, slot.encrypted_data_exists);
            }
        }
    }

    pub fn storage_key_provider(&self) -> Option<Arc<StorageKeyProvider>> {
        self.storage_key_slot
            .lock()
            .ok()
            .and_then(|slot| slot.storage_key_provider.clone())
    }

    pub fn derive_storage_key(&self, purpose: StorageKeyPurpose) -> Option<SecureKey> {
        self.storage_key_provider()
            .and_then(|provider| provider.derive_key(purpose))
    }

    pub fn storage_key_poll_fd(&self) -> Option<RawFd> {
        let store = self
            .storage_key_slot
            .lock()
            .ok()
            .and_then(|slot| slot.secret_store.clone())?;
        let mut source = SecretStorePollSource(store);
        let mut fds = Vec::new();
        source.append_poll_fds(&mut fds);
        fds.first().map(|fd| fd.fd)
    }

    pub fn dispatch_storage_key_poll(&self) {
        if self.storage_key_provider().is_none() {
            return;
        }
        let store = self
            .storage_key_slot
            .lock()
            .ok()
            .and_then(|slot| slot.secret_store.clone());
        if let Some(store) = store {
            let mut source = SecretStorePollSource(store);
            let mut fds = Vec::new();
            let start = source.add_poll_fds(&mut fds);
            for fd in &mut fds {
                fd.revents = libc::POLLIN;
            }
            source.dispatch(&fds, start);
        }
    }

    pub fn encrypted_clipboard_persistence(&mut self) -> Box<dyn ClipboardPersistence> {
        let path = self.clipboard_history_path();
        let legacy_path = self.state_dir().join("clipboard.json");
        let storage = &self.config.config().storage;
        let key_source = storage.key_source;
        let key_file = storage.key_file.clone();
        let exists = self.has_encrypted_state();
        if let Ok(mut slot) = self.storage_key_slot.lock() {
            slot.source = key_source;
            slot.key_file = key_file;
            slot.encrypted_data_exists |= exists;
        }
        Box::new(LazyEncryptedClipboardPersistence::with_slot(
            path,
            legacy_path,
            Arc::clone(&self.storage_key_slot),
        ))
    }

    pub fn notification_history_store(&self) -> io::Result<HistoryStore> {
        HistoryStore::new(self.notification_history_path())
    }

    pub fn load_encrypted_notification_history(&mut self) -> Option<HistorySnapshot> {
        let provider = self.ensure_storage_key_provider();
        let key = provider.derive_key(StorageKeyPurpose::NotificationHistory)?;
        let store = self.notification_history_store().ok()?;
        store.load(&key).ok()
    }

    pub fn save_encrypted_notification_history(&mut self) -> io::Result<bool> {
        let provider = self.ensure_storage_key_provider();
        let Some(key) = provider.derive_key(StorageKeyPurpose::NotificationHistory) else {
            return Ok(false);
        };
        let store = self.notification_history_store()?;
        store.save(self.notifications.history(), &key)?;
        provider.note_encrypted_data_exists();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::BackendServices;

    #[test]
    fn headless_services_initialize_without_live_backends() {
        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create temporary config root: {error}"),
        };
        let services = match BackendServices::new_headless(directory.path()) {
            Ok(services) => services,
            Err(error) => panic!("failed to construct headless services: {error}"),
        };
        assert!(!services.is_live());
        assert_eq!(services.initialized_service_names().len(), 18);
        assert_eq!(services.config.paths().config_dir, directory.path());
    }

    #[test]
    fn corrupt_clipboard_envelope_maps_to_recovery_required() -> std::io::Result<()> {
        use super::{
            ClipboardPersistence, ClipboardPersistenceState, ConfigStorageKeySource,
            EncryptedClipboardPersistence,
        };
        use std::os::unix::fs::PermissionsExt;

        assert!(kaze_security::initialize_security_primitives());
        let dir = tempfile::tempdir()?;
        let key_path = dir.path().join("storage.key");
        std::fs::write(&key_path, "07".repeat(32))?;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))?;
        let history_path = dir.path().join("clipboard.enc");
        std::fs::write(&history_path, b"corrupt-header")?;
        let (_store, provider) = crate::live_services::create_storage_key_provider(
            ConfigStorageKeySource::File,
            key_path.to_string_lossy().into_owned(),
            true,
        );
        let mut persistence = EncryptedClipboardPersistence::new(&history_path, provider);
        assert_eq!(
            persistence.load().err(),
            Some(ClipboardPersistenceState::RecoveryRequired)
        );
        Ok(())
    }
}
