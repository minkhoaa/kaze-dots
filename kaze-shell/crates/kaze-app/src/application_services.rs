use std::collections::VecDeque;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kaze_auth as _;
use kaze_calendar as _;
use kaze_capture as _;
use kaze_compositors as _;
use kaze_config::config_service::{ConfigNotifications, ConfigPaths, ConfigProblem, ConfigService};
use kaze_config::config_types::StorageKeySource as ConfigStorageKeySource;
use kaze_core::core::poll_source::PollSource;
use kaze_dbus as _;
use kaze_hooks as _;
use kaze_idle as _;
use kaze_ipc as _;
use kaze_launcher as _;
use kaze_net as _;
use kaze_notification::notification_history_store::HistoryStore;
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

mod legacy;
pub(crate) mod storage;

const MAX_CLIPBOARD_PERSIST_BYTES: usize = 80 * 1024 * 1024;

pub struct EncryptedClipboardPersistence {
    path: PathBuf,
    legacy_path: PathBuf,
    provider: Arc<StorageKeyProvider>,
    authenticated_generation: Option<u64>,
}

impl EncryptedClipboardPersistence {
    pub fn new(path: impl Into<PathBuf>, provider: Arc<StorageKeyProvider>) -> Self {
        let path = path.into();
        Self {
            legacy_path: path.with_file_name("clipboard.json"),
            path,
            provider,
            authenticated_generation: None,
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
    fn generation(&self) -> u64 {
        self.provider.generation()
    }

    fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
        self.authenticated_generation = None;
        let generation = self.generation();
        let state = self.provider.state();
        if state != StorageKeyState::Ready {
            return Err(Self::map_state(state));
        }
        let key = self
            .provider
            .derive_key(StorageKeyPurpose::ClipboardHistory)
            .ok_or(ClipboardPersistenceState::MissingKey)?;
        if matches!(self.path.try_exists(), Ok(false))
            && !self.path.is_symlink()
            && !matches!(self.legacy_path.try_exists(), Ok(false))
        {
            legacy::migrate(&self.path, &self.legacy_path, &key)
                .map_err(|_| ClipboardPersistenceState::RecoveryRequired)?;
            self.provider.note_encrypted_data_exists();
        }
        let result = read_encrypted_file(
            &self.path,
            &key,
            &Self::context(),
            MAX_CLIPBOARD_PERSIST_BYTES,
        );
        if result.status == EncryptedReadStatus::NotFound {
            self.authenticated_generation = Some(generation);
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
        let entries = serde_json::from_slice(&result.plaintext)
            .map_err(|_| ClipboardPersistenceState::RecoveryRequired)?;
        self.authenticated_generation = Some(generation);
        Ok(entries)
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
        if self.authenticated_generation != Some(self.generation()) {
            return Err(ClipboardPersistenceState::RecoveryRequired);
        }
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
    store: Option<EncryptedClipboardPersistence>,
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
            store: None,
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
    fn generation(&self) -> u64 {
        self.storage_key_provider()
            .map_or(0, |provider| provider.generation())
    }

    fn prepare_save(&mut self) {
        self.ensure_provider();
    }

    fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
        let existing_provider = self.storage_key_provider();
        let provider = match existing_provider {
            Some(provider) => provider,
            None => {
                if matches!(self.path.try_exists(), Ok(false))
                    && matches!(self.legacy_path.try_exists(), Ok(false))
                {
                    return Ok(Vec::new());
                }
                self.ensure_provider()
                    .ok_or(ClipboardPersistenceState::BackendError)?
            }
        };
        let store = self
            .store
            .insert(EncryptedClipboardPersistence::new(&self.path, provider));
        store.legacy_path.clone_from(&self.legacy_path);
        store.load()
    }

    fn save(
        &mut self,
        entries: &VecDeque<ClipboardEntry>,
    ) -> Result<(), ClipboardPersistenceState> {
        self.store
            .as_mut()
            .ok_or(ClipboardPersistenceState::Unavailable)?
            .save(entries)
    }
}

#[derive(Default)]
enum NotificationPersistence {
    #[default]
    Pending,
    Ready(u64),
    RecoveryRequired(u64),
}

#[derive(Clone, Default)]
struct MigrationReminder(std::rc::Rc<std::cell::Cell<Option<String>>>);

impl ConfigNotifications for MigrationReminder {
    fn config_problem(&mut self, _: Option<&ConfigProblem>) {}

    fn legacy_config_reminder(&mut self, problem: &ConfigProblem) {
        self.0.set(Some(problem.to_string()));
    }
}

pub struct BackendServices {
    pub config: ConfigService,
    migration_reminder: MigrationReminder,
    pub config_root: PathBuf,
    pub notifications: kaze_notification::NotificationManager,
    notification_persistence: NotificationPersistence,
    notification_dirty: bool,
    notification_error: Option<String>,
    notification_serial: u64,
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
        let mut config = ConfigService::new(paths).map_err(|error| error.to_string())?;
        let migration_reminder = MigrationReminder::default();
        if live {
            config.set_notifications(Some(Box::new(migration_reminder.clone())));
        }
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
            migration_reminder,
            config_root,
            notifications: kaze_notification::NotificationManager::default(),
            notification_persistence: NotificationPersistence::Pending,
            notification_dirty: false,
            notification_error: None,
            notification_serial: 0,
            idle: kaze_idle::idle_manager::IdleManager::default(),
            aux_wayland_idle: false,
            storage_key_slot,
            live,
            services,
        })
    }

    pub(crate) fn deliver_migration_reminder(&mut self) -> bool {
        use kaze_notification::notification::{NotificationRequest, Origin};
        use std::time::{Instant, SystemTime, UNIX_EPOCH};
        let Some(body) = self.migration_reminder.0.take() else {
            return false;
        };
        if self.config.legacy_config_issues().is_empty() {
            return false;
        }
        let wall_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        self.notifications.add_or_replace(
            NotificationRequest {
                origin: Origin::Internal,
                app_name: "Kaze Shell Config".into(),
                summary: "Legacy configuration needs updating".into(),
                body,
                persist_in_history: true,
                timeout: -1,
                ..Default::default()
            },
            Instant::now(),
            wall_ms,
        );
        true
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

    pub fn clipboard_archive(&self) -> crate::clipboard_archive::ClipboardArchive {
        let state = self.state_dir();
        let paths = self.config.paths();
        let mut reserved = vec![
            self.storage_key_default_path(),
            self.clipboard_history_path(),
            self.notification_history_path(),
            self.calendar_cache_path(),
            state.join("clipboard.json"),
            state.join("notification-history.json"),
            paths.settings_path.clone(),
            paths.state_path.clone(),
            paths.setup_marker.clone(),
            paths.config_dir.join("config.toml"),
            state.join("layout-state.toml"),
        ];
        if let Some(parent) = state.parent() {
            reserved.push(parent.join("kaze/layout-state.toml"));
        }
        let key = &self.config.config().storage.key_file;
        if !key.trim().is_empty() {
            reserved.push(kaze_security::storage_key_provider::resolve_key_file_path(
                key,
            ));
        }
        crate::clipboard_archive::ClipboardArchive {
            path: self.clipboard_archive_path(),
            reserved,
        }
    }

    pub fn needs_storage_key(&self) -> bool {
        (self.config.config().shell.clipboard_enabled && self.clipboard_history_path().is_file())
            || self.notification_history_path().is_file()
            || self
                .notification_history_path()
                .with_extension("json")
                .is_file()
            || self.calendar_cache_path().is_file()
            || (self.config.config().calendar.enabled
                && !self.config.config().calendar.accounts.is_empty())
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
                let generation = provider.generation();
                provider.configure(source, key_file, slot.encrypted_data_exists);
                if provider.generation() != generation {
                    self.notification_persistence = NotificationPersistence::Pending;
                }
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

    pub fn calendar_credentials(
        &self,
    ) -> Option<kaze_calendar::calendar_credential_store::CalendarCredentialStore> {
        let store = self.storage_key_slot.lock().ok()?.secret_store.clone()?;
        Some(kaze_calendar::calendar_credential_store::CalendarCredentialStore::new(store))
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

    pub fn notification_history_changed(&self) -> bool {
        self.notification_serial != self.notifications.history().change_serial
    }

    pub fn notification_retention_deadline(&self) -> Option<i64> {
        let hours = self.config.config().notification.history_retention_hours;
        if hours <= 0 {
            return None;
        }
        self.notifications
            .history()
            .entries
            .iter()
            .filter(|entry| !entry.active && entry.notification.received_wall_ms > 0)
            .map(|entry| {
                entry
                    .notification
                    .received_wall_ms
                    .saturating_add(i64::from(hours) * 3_600_000)
            })
            .min()
    }

    pub fn prune_notification_history(&mut self, now_ms: i64) {
        let hours = self.config.config().notification.history_retention_hours;
        if hours > 0 {
            self.notifications.prune_history(
                now_ms
                    .saturating_sub(i64::from(hours) * 3_600_000)
                    .saturating_add(1),
            );
        }
    }

    pub fn save_encrypted_notification_history(&mut self) -> io::Result<bool> {
        self.notification_dirty = true;
        self.sync_encrypted_notification_history()
    }

    pub fn sync_encrypted_notification_history(&mut self) -> io::Result<bool> {
        let result = self.sync_notification_store();
        if let Err(error) = &result {
            self.notification_error = Some(error.to_string());
        } else if matches!(
            self.notification_persistence,
            NotificationPersistence::Ready(_)
        ) {
            self.notification_error = None;
        }
        result
    }

    fn sync_notification_store(&mut self) -> io::Result<bool> {
        self.notification_dirty |= self.notification_history_changed();
        self.notification_serial = self.notifications.history().change_serial;
        let provider = if self.notification_dirty {
            self.ensure_storage_key_provider()
        } else if let Some(provider) = self.storage_key_provider() {
            provider
        } else {
            return Ok(false);
        };
        let generation = provider.generation();
        let Some(key) = provider.derive_key(StorageKeyPurpose::NotificationHistory) else {
            self.notification_persistence = NotificationPersistence::Pending;
            return Ok(false);
        };
        let store = self.notification_history_store()?;
        match self.notification_persistence {
            NotificationPersistence::Ready(active) if active == generation => {}
            NotificationPersistence::RecoveryRequired(active) if active == generation => {
                return Ok(false)
            }
            _ => {
                self.notification_persistence =
                    NotificationPersistence::RecoveryRequired(generation);
                let loaded = store.load(&key)?;
                self.notifications.merge_restored_history(loaded);
                self.notification_serial = self.notifications.history().change_serial;
                self.notification_persistence = NotificationPersistence::Ready(generation);
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        self.prune_notification_history(now.as_millis() as i64);
        self.notification_dirty |= self.notification_history_changed();
        self.notification_serial = self.notifications.history().change_serial;
        if self.notification_dirty && generation == provider.generation() {
            store.save(self.notifications.history(), &key)?;
            provider.note_encrypted_data_exists();
            self.notification_dirty = false;
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::Path,
        time::{Instant, SystemTime},
    };

    fn file_services(root: &Path) -> BackendServices {
        fs::write(
            root.join("config.toml"),
            format!(
                "[storage]\nkey_source = 'file'\nkey_file = '{}'\n",
                root.join("active.key").display()
            ),
        )
        .expect("storage config");
        let mut services = BackendServices::new_headless(root).expect("services");
        assert_eq!(
            services.config.config().storage.key_source,
            ConfigStorageKeySource::File
        );
        services.ensure_storage_key_provider();
        services
    }

    fn notify(services: &mut BackendServices, summary: &str, time: i64) -> u32 {
        services.notifications.add_or_replace(
            kaze_notification::NotificationRequest {
                summary: summary.into(),
                ..Default::default()
            },
            Instant::now(),
            time,
        )
    }

    fn image(size: usize) -> ClipboardEntry {
        ClipboardEntry {
            mime_type: "image/webp".into(),
            mime_types: vec!["image/webp".into()],
            data: vec![7; size].into(),
            captured_at: SystemTime::now(),
            pinned: false,
        }
    }

    #[test]
    fn storage_retry_and_reset_keep_private_recovery_copies() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        use storage::{HistoryKind, StorageAction};
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("active.key"), "ab".repeat(32))?;
        let mut services = file_services(root.path());
        fs::create_dir_all(services.state_dir())?;
        let mut clipboard = kaze_wayland::shell_wl::clipboard_service::ClipboardService::default();
        for (kind, path) in [
            (HistoryKind::Clipboard, services.clipboard_history_path()),
            (
                HistoryKind::Notifications,
                services.notification_history_path(),
            ),
        ] {
            fs::write(&path, b"damaged")?;
            if kind == HistoryKind::Clipboard {
                clipboard.set_persistence(services.encrypted_clipboard_persistence());
                assert_eq!(
                    clipboard.persistence_state(),
                    ClipboardPersistenceState::RecoveryRequired
                );
            } else {
                assert!(services.sync_encrypted_notification_history().is_err());
                assert!(services
                    .notification_status()
                    .starts_with("Recovery required"));
            }
            let _ = services.storage_action(StorageAction::Retry(kind), Some(&mut clipboard));
            assert_eq!(fs::read(&path)?, b"damaged");
            services.storage_action(StorageAction::Reset(kind), Some(&mut clipboard))?;
            let copy = fs::read_dir(services.state_dir())?
                .flatten()
                .map(|entry| entry.path().join(path.file_name().expect("name")))
                .find(|file| file.is_file())
                .expect("backup");
            assert_eq!(fs::read(&copy)?, b"damaged");
            assert_eq!(copy.metadata()?.permissions().mode() & 0o777, 0o600);
            assert_ne!(fs::read(path)?, b"damaged");
        }
        assert!(services.notification_status().starts_with("Ready"));
        assert_eq!(
            clipboard.persistence_state(),
            ClipboardPersistenceState::Ready
        );
        Ok(())
    }

    #[test]
    fn legacy_reminder_delivers_once_and_uses_config_deadline(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("config.toml"),
            "[widget.volume]\nenable_scroll = false\nscroll_step = 10\n",
        )?;
        let mut services = BackendServices::new_headless(dir.path())?;
        assert!(!services.deliver_migration_reminder());
        services
            .config
            .set_notifications(Some(Box::new(services.migration_reminder.clone())));
        assert!(services.deliver_migration_reminder());
        assert!(services.config.next_deadline().is_some());
        services.config.force_reload();
        assert!(!services.deliver_migration_reminder());
        let item = services
            .notifications
            .toast_candidates()
            .next()
            .expect("reminder");
        assert!(item.data.body.contains("widget.volume"));
        Ok(())
    }

    #[test]
    fn legacy_manifest_is_removed_only_after_authenticated_migration() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("active.key"), "ab".repeat(32))?;
        let mut services = file_services(root.path());
        let entries = services.state_dir().join("entries");
        fs::create_dir_all(&entries)?;
        let path = services.state_dir().join("clipboard.json");
        let payload = entries.join("a.bin");
        let mut store = services.encrypted_clipboard_persistence();
        fs::write(
            &path,
            r#"{"entries":[{"id":"a","mime_types":["text/plain"],"data_mime_type":"text/plain","byte_size":3,"pinned":true}]}"#,
        )?;
        fs::write(&payload, b"hi")?;
        assert!(store.load().is_err());
        assert!(path.exists() && payload.exists() && !services.clipboard_history_path().exists());
        fs::write(&payload, b"abc")?;
        let loaded = store.load().expect("migrate");
        assert!(loaded[0].pinned);
        assert!(!path.exists() && !payload.exists());
        fs::write(&path, "broken")?;
        assert_eq!(
            store.load().expect("reload")[0].plain_text().as_deref(),
            Some("abc")
        );
        assert!(path.exists());
        Ok(())
    }

    #[test]
    fn encrypted_clipboard_round_trips_padded_maximum_images() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("active.key"), "ab".repeat(32))?;
        let mut services = file_services(dir.path());
        let mut store = services.encrypted_clipboard_persistence();
        assert!(store.load().expect("absent").is_empty());
        for size in [33_554_431, 33_554_432] {
            let entries = VecDeque::from([image(size)]);
            store.save(&entries).expect("save image");
            assert_eq!(store.load().expect("load image")[0].data, entries[0].data);
        }
        assert!(store.save(&VecDeque::from([image(33_554_433)])).is_err());
        assert_eq!(store.load().expect("preserved")[0].data.len(), 33_554_432);
        Ok(())
    }

    #[test]
    fn changing_key_file_or_its_material_blocks_both_history_writers() -> io::Result<()> {
        use kaze_wayland::shell_wl::clipboard_service::ClipboardService;
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("active.key"), "ab".repeat(32))?;
        let mut services = file_services(dir.path());
        let provider = services.ensure_storage_key_provider();
        let mut store = services.encrypted_clipboard_persistence();
        store.load().expect("baseline");
        store.save(&VecDeque::from([image(10)])).expect("save");
        let mut clipboard = ClipboardService::default();
        clipboard.set_persistence(store);
        notify(&mut services, "old", 100);
        assert!(services.save_encrypted_notification_history()?);
        let clip = fs::read(services.clipboard_history_path())?;
        let notifications = fs::read(services.notification_history_path())?;
        let generation = provider.generation();
        let other = dir.path().join("other.key");
        fs::write(&other, "cd".repeat(32))?;
        fs::write(
            dir.path().join("config.toml"),
            format!(
                "[storage]\nkey_source = 'file'\nkey_file = '{}'\n",
                other.display()
            ),
        )?;
        services.config.force_reload();
        services.reconfigure_storage_key_provider();
        assert!(provider.generation() > generation);
        assert_ne!(
            clipboard.persistence_state(),
            ClipboardPersistenceState::Ready
        );
        clipboard.clear_history();
        clipboard.sync_persistence();
        assert_eq!(
            clipboard.persistence_state(),
            ClipboardPersistenceState::RecoveryRequired
        );
        notify(&mut services, "new", 200);
        assert!(services.save_encrypted_notification_history().is_err());
        assert!(!services.save_encrypted_notification_history()?);
        assert_eq!(fs::read(services.clipboard_history_path())?, clip);
        assert_eq!(
            fs::read(services.notification_history_path())?,
            notifications
        );
        fs::write(other, "ab".repeat(32))?;
        services.reconfigure_storage_key_provider();
        clipboard.retry_persistence();
        clipboard.sync_persistence();
        assert!(services.sync_encrypted_notification_history()?);
        assert_eq!(services.notifications.history().entries.len(), 2);
        assert!(services
            .encrypted_clipboard_persistence()
            .load()
            .expect("restored")
            .is_empty());
        Ok(())
    }

    #[test]
    fn locked_notifications_restore_before_flush_and_rebase_colliding_ids() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("active.key");
        fs::write(&path, "ab".repeat(32))?;
        let mut initial = file_services(dir.path());
        let old = notify(&mut initial, "restored", 100);
        initial.save_encrypted_notification_history()?;
        let original = fs::read(initial.notification_history_path())?;
        fs::remove_file(&path)?;
        let mut locked = file_services(dir.path());
        assert!(!locked.sync_encrypted_notification_history()?);
        let live = notify(&mut locked, "live", 200);
        assert_eq!(old, live);
        assert!(!locked.save_encrypted_notification_history()?);
        assert_eq!(fs::read(locked.notification_history_path())?, original);
        fs::write(&path, "ab".repeat(32))?;
        locked.reconfigure_storage_key_provider();
        assert!(locked.sync_encrypted_notification_history()?);
        assert_eq!(locked.notifications.all()[0].id, live);
        let mut reopened = file_services(dir.path());
        reopened.sync_encrypted_notification_history()?;
        let entries = &reopened.notifications.history().entries;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].notification.data.summary, "restored");
        assert_ne!(entries[0].notification.id, live);
        assert_eq!(entries[1].notification.id, live);
        assert!(entries[0].event_serial < entries[1].event_serial);
        fs::remove_file(&path)?;
        let mut removed = file_services(dir.path());
        removed.notifications.remove_history(live);
        assert!(!removed.sync_encrypted_notification_history()?);
        fs::write(&path, "ab".repeat(32))?;
        removed.reconfigure_storage_key_provider();
        assert!(removed.sync_encrypted_notification_history()?);
        assert_eq!(removed.notifications.history().entries.len(), 1);
        assert_eq!(
            removed.notifications.history().entries[0]
                .notification
                .data
                .summary,
            "restored"
        );
        fs::remove_file(&path)?;
        let mut cleared = file_services(dir.path());
        cleared.notifications.clear_history();
        assert!(!cleared.sync_encrypted_notification_history()?);
        fs::write(&path, "ab".repeat(32))?;
        cleared.reconfigure_storage_key_provider();
        assert!(cleared.sync_encrypted_notification_history()?);
        assert!(cleared.notifications.history().entries.is_empty());
        Ok(())
    }

    #[test]
    fn invalid_notification_envelopes_json_and_versions_are_write_protected() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("active.key"), "ab".repeat(32))?;
        for payload in [
            None,
            Some("bad json"),
            Some(r#"{"version":77,"entries":[]}"#),
        ] {
            let mut services = file_services(dir.path());
            let path = services.notification_history_path();
            if let Some(payload) = payload {
                let key = services
                    .derive_storage_key(StorageKeyPurpose::NotificationHistory)
                    .expect("key");
                let context = EncryptionContext {
                    purpose: "notification-history-v1".into(),
                    object_id: "history".into(),
                };
                assert!(write_encrypted_file(
                    &path,
                    payload.as_bytes(),
                    &key,
                    &context
                ));
            } else {
                fs::write(&path, "corrupt header")?;
            }
            let initial = fs::read(&path)?;
            notify(&mut services, "live", 100);
            assert!(services.save_encrypted_notification_history().is_err());
            services.notifications.clear_history();
            assert!(!services.save_encrypted_notification_history()?);
            assert_eq!(fs::read(path)?, initial);
        }
        Ok(())
    }

    #[test]
    fn notification_delete_prune_dismiss_and_clear_survive_restart() -> io::Result<()> {
        use kaze_notification::CloseReason;
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("active.key"), "ab".repeat(32))?;
        let mut services = file_services(dir.path());
        let expired = notify(&mut services, "expired", 10);
        let delete = notify(&mut services, "delete", 100);
        let keep = notify(&mut services, "kept", 200);
        let dismiss = notify(&mut services, "dismiss", 300);
        services.save_encrypted_notification_history()?;
        services.notifications.close(expired, CloseReason::Expired);
        services.notifications.close(keep, CloseReason::Dismissed);
        services.notifications.remove_history(delete);
        services.notifications.keep_dismissed = false;
        services
            .notifications
            .close(dismiss, CloseReason::Dismissed);
        services.notifications.prune_history(50);
        assert!(services.sync_encrypted_notification_history()?);
        let mut reopened = file_services(dir.path());
        reopened.sync_encrypted_notification_history()?;
        assert_eq!(reopened.notifications.history().entries.len(), 1);
        assert_eq!(
            reopened.notifications.history().entries[0].notification.id,
            keep
        );
        reopened.notifications.clear_history();
        assert!(reopened.sync_encrypted_notification_history()?);
        let mut cleared = file_services(dir.path());
        cleared.sync_encrypted_notification_history()?;
        assert!(cleared.notifications.history().entries.is_empty());
        Ok(())
    }

    #[test]
    fn archive_cannot_create_the_configured_key_through_a_directory_alias() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(dir.path(), &alias)?;
        let path = dir.path().join("custom.key");
        fs::write(dir.path().join("config.toml"), format!("[storage]\nkey_source = 'file'\nkey_file = '{}'\n[shell]\nclipboard_text_archive = true\nclipboard_text_archive_path = '{}'\n", alias.join("custom.key").display(), path.display()))?;
        let services = BackendServices::new_headless(dir.path()).expect("services");
        assert_eq!(services.clipboard_archive_path(), path);
        assert!(services
            .clipboard_archive()
            .append_entry(SystemTime::now(), "text/plain", "no")
            .is_err());
        assert!(!path.exists());
        Ok(())
    }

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
