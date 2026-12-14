use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kaze_core::core::log::Logger;
use serde::{Deserialize, Serialize};

use crate::secret_store::{
    secret_store_attributes, SecretId, SecretStore, SecretStoreBackend, SecretStoreCancellation,
    SecretStoreOperation, SecretStoreStatus,
};
use crate::secure_buffer::{security_primitives_ready, SecureBuffer, SecureKey};

const LOG: Logger<'static> = Logger::new("storage-key");
const CLIPBOARD_CONTEXT: &[u8; 8] = b"NOCTCLIP";
const CALENDAR_CONTEXT: &[u8; 8] = b"NOCTCALE";
const NOTIFICATION_CONTEXT: &[u8; 8] = b"NOCTNOTI";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum StorageKeySource {
    #[default]
    SecretService = 0,
    File = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StorageKeyState {
    Opening,
    Ready,
    Unavailable,
    Cancelled,
    DeniedOrLocked,
    MissingKey,
    BackendError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StorageKeyPurpose {
    ClipboardHistory,
    CalendarEvents,
    NotificationHistory,
}

fn storage_master_key_id() -> SecretId {
    SecretId {
        scope: "storage".to_owned(),
        owner: "encrypted-state".to_owned(),
        name: "master-key".to_owned(),
    }
}

fn is_lower_hex(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}

pub fn derive_subkey(master_key: &SecureKey, purpose: StorageKeyPurpose) -> Option<SecureKey> {
    let context = match purpose {
        StorageKeyPurpose::ClipboardHistory => CLIPBOARD_CONTEXT,
        StorageKeyPurpose::CalendarEvents => CALENDAR_CONTEXT,
        StorageKeyPurpose::NotificationHistory => NOTIFICATION_CONTEXT,
    };
    master_key.derive_subkey(context)
}

type ChangeCallback = Arc<dyn Fn() + Send + Sync>;
type ResetCallback = Box<dyn FnOnce(bool) + Send>;

struct ProviderInner {
    secret_store: Arc<SecretStore>,
    operation: SecretStoreOperation,
    master_key: Option<SecureKey>,
    source: StorageKeySource,
    key_file: String,
    encrypted_data_exists: bool,
    configured: bool,
    pending_retry: bool,
    state: StorageKeyState,
    change_callback: Option<ChangeCallback>,
    reset_callback: Option<ResetCallback>,
    revision: u64,
}

impl ProviderInner {
    fn restart(&mut self, reset: Option<ResetCallback>) -> Opening {
        let previous_reset = std::mem::replace(&mut self.reset_callback, reset);
        let previous_operation = std::mem::take(&mut self.operation);
        self.master_key = None;
        self.pending_retry = false;
        self.revision += 1;
        let change = if self.state == StorageKeyState::Opening {
            None
        } else {
            self.state = StorageKeyState::Opening;
            self.change_callback.clone()
        };
        Opening {
            revision: self.revision,
            previous_reset,
            previous_operation,
            change,
        }
    }

    fn state_for_secret_store_status(status: SecretStoreStatus) -> StorageKeyState {
        match status {
            SecretStoreStatus::Success => StorageKeyState::Ready,
            SecretStoreStatus::NotFound => StorageKeyState::MissingKey,
            SecretStoreStatus::Unavailable => StorageKeyState::Unavailable,
            SecretStoreStatus::Cancelled => StorageKeyState::Cancelled,
            SecretStoreStatus::DeniedOrLocked => StorageKeyState::DeniedOrLocked,
            SecretStoreStatus::BackendError => StorageKeyState::BackendError,
        }
    }
}

struct Opening {
    revision: u64,
    previous_reset: Option<ResetCallback>,
    previous_operation: SecretStoreOperation,
    change: Option<ChangeCallback>,
}

enum Request {
    Lookup,
    Probe,
    Erase,
    Create,
}

pub fn resolve_key_file_path(path: &str) -> PathBuf {
    let trimmed = path.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join(rest);
            }
        }
    }
    PathBuf::from(trimmed)
}

pub fn read_key_file(path: &str) -> Result<SecureKey, StorageKeyState> {
    if path.trim().is_empty() {
        LOG.warn(format_args!("file key source has no configured key file"));
        return Err(StorageKeyState::BackendError);
    }

    let resolved = resolve_key_file_path(path);
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&resolved)
        .map_err(|err| {
            LOG.warn(format_args!(
                "failed to open configured storage key file: {err}"
            ));
            match err.raw_os_error() {
                Some(libc::ENOENT | libc::ENOTDIR) => StorageKeyState::MissingKey,
                Some(libc::EACCES | libc::EPERM) => StorageKeyState::DeniedOrLocked,
                _ => StorageKeyState::BackendError,
            }
        })?;
    let info = file.metadata().map_err(|_| StorageKeyState::BackendError)?;
    let hex_len = SecureKey::SIZE * 2;
    let size = info.len() as usize;
    if !info.is_file() || !matches!(info.len(), 64 | 65) {
        LOG.warn(format_args!(
            "storage key file must contain one 64-character lowercase hexadecimal key"
        ));
        return Err(StorageKeyState::BackendError);
    }

    let mut encoded = SecureBuffer::new(hex_len + 1);
    if file.read_exact(&mut encoded.bytes_mut()[..size]).is_err()
        || !matches!(
            file.read(&mut encoded.bytes_mut()[size..]).or_else(|err| {
                if err.kind() == io::ErrorKind::Interrupted {
                    Ok(0)
                } else {
                    Err(err)
                }
            }),
            Ok(0)
        )
    {
        LOG.warn(format_args!("failed to read configured storage key file"));
        return Err(StorageKeyState::BackendError);
    }
    if size > hex_len && encoded.bytes()[hex_len] != b'\n' {
        LOG.warn(format_args!("storage key file has invalid trailing data"));
        return Err(StorageKeyState::BackendError);
    }

    let hex = &encoded.bytes()[..hex_len];
    let mut key = SecureBuffer::new(SecureKey::SIZE);
    if !hex.iter().copied().all(is_lower_hex) || hex::decode_to_slice(hex, key.bytes_mut()).is_err()
    {
        LOG.warn(format_args!(
            "storage key file must contain lowercase hexadecimal characters"
        ));
        return Err(StorageKeyState::BackendError);
    }
    SecureKey::from_buffer(key).ok_or(StorageKeyState::BackendError)
}

pub fn validate_key_file(path: &str) -> Result<(), StorageKeyState> {
    read_key_file(path).map(|_| ())
}

pub fn write_key_file(path: &Path, key: &SecureKey) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(parent)?;
        }
    }
    let hex_len = SecureKey::SIZE * 2;
    let mut encoded = SecureBuffer::new(hex_len + 1);
    hex::encode_to_slice(key.bytes(), &mut encoded.bytes_mut()[..hex_len])
        .map_err(|_| io::Error::other("failed to hex-encode storage key"))?;
    encoded.bytes_mut()[hex_len] = b'\n';
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(encoded.bytes())?;
    file.sync_all()?;
    Ok(())
}

pub fn lookup_master_key_sync(
    backend: &dyn SecretStoreBackend,
) -> Result<SecureKey, StorageKeyState> {
    let attrs = secret_store_attributes(&storage_master_key_id());
    let cancel = SecretStoreCancellation::new();
    let result = backend.lookup(&attrs, &cancel);
    match result.status {
        SecretStoreStatus::Success => {
            SecureKey::from_buffer(result.value).ok_or(StorageKeyState::BackendError)
        }
        status => Err(ProviderInner::state_for_secret_store_status(status)),
    }
}

pub struct StorageKeyProvider {
    inner: Arc<Mutex<ProviderInner>>,
}

impl StorageKeyProvider {
    pub fn new(secret_store: Arc<SecretStore>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ProviderInner {
                secret_store,
                operation: SecretStoreOperation::default(),
                master_key: None,
                source: StorageKeySource::SecretService,
                key_file: String::new(),
                encrypted_data_exists: false,
                configured: false,
                pending_retry: false,
                state: StorageKeyState::Opening,
                change_callback: None,
                reset_callback: None,
                revision: 0,
            })),
        }
    }

    pub fn configure(
        &self,
        source: StorageKeySource,
        key_file: String,
        encrypted_data_exists: bool,
    ) {
        let opening = {
            let mut inner = self.inner.lock().expect("provider lock");
            if inner.configured && inner.source == source && inner.key_file == key_file {
                inner.encrypted_data_exists |= encrypted_data_exists;
                if source == StorageKeySource::SecretService
                    || inner.master_key.as_ref().is_some_and(|key| {
                        read_key_file(&key_file).is_ok_and(|current| current.constant_time_eq(key))
                    })
                {
                    return;
                }
            }
            inner.source = source;
            inner.key_file = key_file;
            inner.encrypted_data_exists = encrypted_data_exists;
            inner.configured = true;
            inner.restart(None)
        };
        Self::start(&self.inner, opening, Request::Lookup);
    }

    pub fn retry(&self) {
        let opening = {
            let mut inner = self.inner.lock().expect("provider lock");
            if inner.state == StorageKeyState::Opening {
                inner.pending_retry = true;
                return;
            }
            inner.restart(None)
        };
        Self::start(&self.inner, opening, Request::Probe);
    }

    pub fn generation(&self) -> u64 {
        self.inner.lock().expect("provider lock").revision
    }

    pub fn reset_after_encrypted_data_cleared<F>(&self, callback: F)
    where
        F: FnOnce(bool) + Send + 'static,
    {
        let opening = {
            let mut inner = self.inner.lock().expect("provider lock");
            inner.encrypted_data_exists = false;
            inner.restart(Some(Box::new(callback)))
        };
        Self::start(&self.inner, opening, Request::Erase);
    }

    pub fn note_encrypted_data_exists(&self) {
        self.inner
            .lock()
            .expect("provider lock")
            .encrypted_data_exists = true;
    }

    pub fn set_change_callback<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.inner.lock().expect("provider lock").change_callback = Some(Arc::new(callback));
    }

    pub fn state(&self) -> StorageKeyState {
        self.inner.lock().expect("provider lock").state
    }

    pub fn derive_key(&self, purpose: StorageKeyPurpose) -> Option<SecureKey> {
        let inner = self.inner.lock().expect("provider lock");
        if inner.state != StorageKeyState::Ready {
            return None;
        }
        let master = inner.master_key.as_ref()?;
        derive_subkey(master, purpose)
    }

    fn start(shared: &Arc<Mutex<ProviderInner>>, opening: Opening, request: Request) {
        let Opening {
            revision,
            previous_reset,
            previous_operation,
            change,
        } = opening;
        previous_operation.cancel();
        if let Some(reset) = previous_reset {
            reset(false);
        }
        if let Some(change) = change {
            change();
        }
        if !security_primitives_ready() {
            Self::finish(shared, revision, Err(StorageKeyState::BackendError));
            return;
        }
        let path = {
            let inner = shared.lock().expect("provider lock");
            if inner.revision != revision {
                return;
            }
            (inner.source == StorageKeySource::File).then(|| inner.key_file.clone())
        };
        if let Some(path) = path {
            Self::finish(shared, revision, read_key_file(&path));
        } else {
            Self::submit(shared, revision, request);
        }
    }

    fn finish(
        shared: &Arc<Mutex<ProviderInner>>,
        revision: u64,
        result: Result<SecureKey, StorageKeyState>,
    ) {
        let (change, reset, ready, retry) = {
            let mut inner = shared.lock().expect("provider lock");
            if inner.revision != revision {
                return;
            }
            let state = match result {
                Ok(key) => {
                    inner.master_key = Some(key);
                    StorageKeyState::Ready
                }
                Err(state) => state,
            };
            let ready = state == StorageKeyState::Ready;
            let change = (ready || inner.state != state)
                .then(|| inner.change_callback.clone())
                .flatten();
            inner.state = state;
            let reset = inner.reset_callback.take();
            let retry =
                (std::mem::take(&mut inner.pending_retry) && !ready).then(|| inner.restart(None));
            (change, reset, ready, retry)
        };
        if let Some(change) = change {
            change();
        }
        if let Some(reset) = reset {
            reset(ready);
        }
        if let Some(opening) = retry {
            Self::start(shared, opening, Request::Probe);
        }
    }

    fn submit(shared: &Arc<Mutex<ProviderInner>>, revision: u64, request: Request) {
        let mut inner = shared.lock().expect("provider lock");
        if inner.revision != revision {
            return;
        }
        if !inner.secret_store.is_available() {
            drop(inner);
            Self::finish(shared, revision, Err(StorageKeyState::Unavailable));
            return;
        }
        let weak = Arc::downgrade(shared);
        inner.operation = match request {
            Request::Lookup => {
                inner
                    .secret_store
                    .lookup(&storage_master_key_id(), move |status, value| {
                        let Some(shared) = weak.upgrade() else {
                            return;
                        };
                        match status {
                            SecretStoreStatus::Success => {
                                let size = value.len();
                                let result = SecureKey::from_buffer(value).ok_or_else(|| {
                                    LOG.warn(format_args!(
                                        "storage master key has an invalid size ({size} bytes)"
                                    ));
                                    StorageKeyState::BackendError
                                });
                                Self::finish(&shared, revision, result);
                            }
                            SecretStoreStatus::NotFound => {
                                Self::submit(&shared, revision, Request::Create)
                            }
                            status => Self::finish(
                                &shared,
                                revision,
                                Err(ProviderInner::state_for_secret_store_status(status)),
                            ),
                        }
                    })
            }
            Request::Probe => inner.secret_store.retry_availability_check(move |status| {
                if let Some(shared) = weak.upgrade() {
                    if status == SecretStoreStatus::Success {
                        Self::submit(&shared, revision, Request::Lookup);
                    } else {
                        Self::finish(
                            &shared,
                            revision,
                            Err(ProviderInner::state_for_secret_store_status(status)),
                        );
                    }
                }
            }),
            Request::Erase => inner
                .secret_store
                .erase(&storage_master_key_id(), move |status| {
                    if let Some(shared) = weak.upgrade() {
                        if matches!(
                            status,
                            SecretStoreStatus::Success | SecretStoreStatus::NotFound
                        ) {
                            Self::submit(&shared, revision, Request::Create);
                        } else {
                            Self::finish(
                                &shared,
                                revision,
                                Err(ProviderInner::state_for_secret_store_status(status)),
                            );
                        }
                    }
                }),
            Request::Create => {
                let generated = if inner.encrypted_data_exists {
                    LOG.warn(format_args!(
                        "encrypted cache/history exists, but its storage master key is missing"
                    ));
                    Err(StorageKeyState::MissingKey)
                } else {
                    SecureKey::generate().ok_or(StorageKeyState::BackendError)
                };
                let key = match generated {
                    Ok(key) => key,
                    Err(state) => {
                        drop(inner);
                        Self::finish(shared, revision, Err(state));
                        return;
                    }
                };
                inner.secret_store.store(
                    &storage_master_key_id(),
                    SecureBuffer::from_bytes(key.bytes()),
                    "Kaze Shell encrypted storage key",
                    move |status| {
                        if let Some(shared) = weak.upgrade() {
                            let result = if status == SecretStoreStatus::Success {
                                Ok(key)
                            } else {
                                Err(ProviderInner::state_for_secret_store_status(status))
                            };
                            Self::finish(&shared, revision, result);
                        }
                    },
                )
            }
        };
    }
}

impl Drop for StorageKeyProvider {
    fn drop(&mut self) {
        let operation = {
            let mut inner = self.inner.lock().expect("provider lock");
            inner.revision += 1;
            std::mem::take(&mut inner.operation)
        };
        operation.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret_store::{EncryptedFileSecretBackend, SecretStorePollSource};
    use crate::secure_buffer::initialize_security_primitives;
    use kaze_core::core::poll_source::PollSource;
    use std::fs;

    fn pump(store: &Arc<SecretStore>) {
        let mut source = SecretStorePollSource(Arc::clone(store));
        let mut fds = Vec::new();
        let start = source.add_poll_fds(&mut fds);
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 2000) };
        assert_eq!(ready, 1);
        source.dispatch(&fds, start);
    }

    #[test]
    fn loads_hex_key_file_and_derives_distinct_purpose_subkeys() {
        assert!(initialize_security_primitives());
        let dir = tempfile::tempdir().expect("tempdir");
        let fallback_key = SecureKey::generate().expect("fallback key");
        let store = Arc::new(SecretStore::with_backend(Box::new(
            EncryptedFileSecretBackend::new(dir.path().join("store.enc"), fallback_key),
        )));
        let provider = StorageKeyProvider::new(store);

        let missing = dir.path().join("absent.key");
        provider.configure(
            StorageKeySource::File,
            missing.to_string_lossy().into_owned(),
            false,
        );
        assert_eq!(provider.state(), StorageKeyState::MissingKey);
        assert!(provider
            .derive_key(StorageKeyPurpose::ClipboardHistory)
            .is_none());

        let bad_hex = dir.path().join("bad.key");
        fs::write(&bad_hex, "A".repeat(64)).expect("write bad hex");
        provider.configure(
            StorageKeySource::File,
            bad_hex.to_string_lossy().into_owned(),
            false,
        );
        assert_eq!(provider.state(), StorageKeyState::BackendError);

        let good_hex = dir.path().join("good.key");
        let mut content = hex::encode([0xab; 32]);
        content.push('\n');
        fs::write(&good_hex, content).expect("write good hex");
        provider.configure(
            StorageKeySource::File,
            good_hex.to_string_lossy().into_owned(),
            false,
        );
        assert_eq!(provider.state(), StorageKeyState::Ready);

        let k_clip = provider
            .derive_key(StorageKeyPurpose::ClipboardHistory)
            .expect("clip key");
        let k_cal = provider
            .derive_key(StorageKeyPurpose::CalendarEvents)
            .expect("cal key");
        let k_noti = provider
            .derive_key(StorageKeyPurpose::NotificationHistory)
            .expect("noti key");
        assert_eq!(
            hex::encode(k_clip.bytes()),
            "8ae7463d46cea4e4698b058f8989b2f7352f69e2d574d1165d98e79dd94a4a76"
        );
        assert_eq!(
            hex::encode(k_cal.bytes()),
            "7805b7d5bd47dc0ff146b6588fdf4255be0035ac7c7a2c6c82a4dc83d4b71b9e"
        );
        assert_eq!(
            hex::encode(k_noti.bytes()),
            "72dfeea39fba600d4320e17eac8daac18ebf64ed050da2a6962f71aeaf45a53a"
        );
    }

    #[test]
    fn secret_service_creates_missing_key_or_reports_missing_when_data_exists() {
        assert!(initialize_security_primitives());
        let dir = tempfile::tempdir().expect("tempdir");
        let backend_key = SecureKey::generate().expect("backend key");
        let store = Arc::new(SecretStore::with_backend(Box::new(
            EncryptedFileSecretBackend::new(dir.path().join("secrets.enc"), backend_key),
        )));

        let provider = StorageKeyProvider::new(Arc::clone(&store));
        provider.configure(StorageKeySource::SecretService, String::new(), true);
        let generation = provider.generation();
        provider.retry();
        provider.retry();
        assert_eq!(provider.generation(), generation);
        pump(&store);
        assert_eq!(provider.state(), StorageKeyState::Opening);
        pump(&store);
        pump(&store);
        assert_eq!(provider.generation(), generation + 1);
        assert_eq!(provider.state(), StorageKeyState::MissingKey);

        let reset_ok = Arc::new(Mutex::new(None));
        let rref = Arc::clone(&reset_ok);
        provider.reset_after_encrypted_data_cleared(move |ok| {
            *rref.lock().expect("reset lock") = Some(ok);
        });
        pump(&store);
        pump(&store);
        assert_eq!(provider.state(), StorageKeyState::Ready);
        assert_eq!(*reset_ok.lock().expect("reset lock"), Some(true));
        assert!(provider
            .derive_key(StorageKeyPurpose::CalendarEvents)
            .is_some());
    }

    #[test]
    fn write_key_file_creates_0600_roundtrips_and_refuses_overwrite() {
        use std::os::unix::fs::PermissionsExt;

        assert!(initialize_security_primitives());
        let dir = tempfile::tempdir().expect("tempdir");
        let key_path = dir.path().join("keys").join("storage.key");
        let generated = SecureKey::generate().expect("generate key");

        write_key_file(&key_path, &generated).expect("write key file");
        let mode = fs::metadata(&key_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        let dup = write_key_file(&key_path, &generated);
        assert!(dup.is_err());

        let path_str = key_path.to_string_lossy().into_owned();
        assert_eq!(validate_key_file(&path_str), Ok(()));
        let loaded = read_key_file(&path_str).expect("read key file");
        assert_eq!(loaded.bytes(), generated.bytes());
    }
}
