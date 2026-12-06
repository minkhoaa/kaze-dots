use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Write};
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kaze_core::core::log::Logger;
use kaze_core::core::poll_source::{readable, PollFd, PollSource};
use kaze_core::util::base64;
use zeroize::Zeroize;

use crate::encrypted_file_store::{
    read_encrypted_file, write_encrypted_file, EncryptedReadStatus, EncryptionContext,
};
use crate::secure_buffer::{SecureBuffer, SecureKey};

const LOG: Logger<'static> = Logger::new("secret-store");
const REPEATED_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(30);
const MAX_FALLBACK_STORE_BYTES: usize = 4 * 1024 * 1024;

pub const SECRET_STORE_SCHEMA_NAME: &str = "dev.kaze.Secret";

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SecretId {
    pub scope: String,
    pub owner: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SecretStoreAttributes {
    pub application: String,
    pub scope: String,
    pub owner: String,
    pub name: String,
    pub version: String,
}

pub fn secret_store_attributes(id: &SecretId) -> SecretStoreAttributes {
    SecretStoreAttributes {
        application: "kaze-shell".to_owned(),
        scope: id.scope.clone(),
        owner: id.owner.clone(),
        name: id.name.clone(),
        version: "1".to_owned(),
    }
}

pub fn is_valid_secret_id(id: &SecretId) -> bool {
    if id.owner.is_empty() {
        return false;
    }
    if id.scope == "calendar" {
        return id.name == "password" || id.name == "refresh-token";
    }
    if id.scope == "storage" {
        return id.owner == "encrypted-state" && id.name == "master-key";
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretStoreStatus {
    Success,
    NotFound,
    Unavailable,
    Cancelled,
    DeniedOrLocked,
    BackendError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretStoreErrorCategory {
    None,
    ProviderUnavailable,
    Cancelled,
    Locked,
    PermissionDenied,
    Protocol,
    InvalidRequest,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretStoreCollectionState {
    Unknown,
    Missing,
    Locked,
    Unlocked,
}

#[derive(Debug)]
pub struct SecretStoreBackendResult {
    pub status: SecretStoreStatus,
    pub error_category: SecretStoreErrorCategory,
    pub default_collection_state: SecretStoreCollectionState,
    pub value: SecureBuffer,
}

impl Default for SecretStoreBackendResult {
    fn default() -> Self {
        Self {
            status: SecretStoreStatus::BackendError,
            error_category: SecretStoreErrorCategory::Other,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }
}

impl SecretStoreBackendResult {
    pub fn success() -> Self {
        Self {
            status: SecretStoreStatus::Success,
            error_category: SecretStoreErrorCategory::None,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }

    pub fn success_with_value(value: SecureBuffer) -> Self {
        Self {
            status: SecretStoreStatus::Success,
            error_category: SecretStoreErrorCategory::None,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value,
        }
    }

    pub fn not_found() -> Self {
        Self {
            status: SecretStoreStatus::NotFound,
            error_category: SecretStoreErrorCategory::None,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }

    pub fn cancelled() -> Self {
        Self {
            status: SecretStoreStatus::Cancelled,
            error_category: SecretStoreErrorCategory::Cancelled,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }

    pub fn invalid_request() -> Self {
        Self {
            status: SecretStoreStatus::BackendError,
            error_category: SecretStoreErrorCategory::InvalidRequest,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            status: SecretStoreStatus::Unavailable,
            error_category: SecretStoreErrorCategory::ProviderUnavailable,
            default_collection_state: SecretStoreCollectionState::Unknown,
            value: SecureBuffer::default(),
        }
    }
}

struct CancellationState {
    cancelled: bool,
    callback: Option<Box<dyn Fn() + Send + Sync>>,
}

pub struct SecretStoreCancellation {
    state: Mutex<CancellationState>,
}

impl Default for SecretStoreCancellation {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStoreCancellation {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(CancellationState {
                cancelled: false,
                callback: None,
            }),
        }
    }

    pub fn cancel(&self) {
        let callback = {
            let mut state = self.state.lock().expect("cancellation lock");
            if state.cancelled {
                return;
            }
            state.cancelled = true;
            state.callback.take()
        };
        if let Some(callback) = callback {
            callback();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.state.lock().expect("cancellation lock").cancelled
    }

    pub fn set_cancel_callback<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let cancel_now = {
            let mut state = self.state.lock().expect("cancellation lock");
            if state.cancelled {
                true
            } else {
                state.callback = Some(Box::new(callback));
                return;
            }
        };
        if cancel_now {
            callback();
        }
    }

    pub fn clear_cancel_callback(&self) {
        self.state.lock().expect("cancellation lock").callback = None;
    }
}

#[derive(Clone, Default)]
pub struct SecretStoreOperation {
    cancellation: Weak<SecretStoreCancellation>,
}

impl SecretStoreOperation {
    fn new(cancellation: Weak<SecretStoreCancellation>) -> Self {
        Self { cancellation }
    }

    pub fn cancel(&self) {
        if let Some(cancellation) = self.cancellation.upgrade() {
            cancellation.cancel();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancellation
            .upgrade()
            .is_none_or(|cancellation| cancellation.cancelled())
    }
}

pub trait SecretStoreBackend: Send + Sync {
    fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult;
    fn lookup(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult;
    fn store(
        &self,
        attributes: &SecretStoreAttributes,
        value: &[u8],
        label: &str,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult;
    fn erase(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult;
}

fn attribute_storage_key(attributes: &SecretStoreAttributes) -> String {
    format!(
        "{}\x1f{}\x1f{}\x1f{}\x1f{}",
        attributes.application,
        attributes.scope,
        attributes.owner,
        attributes.name,
        attributes.version
    )
}

pub struct EncryptedFileSecretBackend {
    path: PathBuf,
    key: SecureKey,
    mutex: Mutex<()>,
}

impl EncryptedFileSecretBackend {
    pub fn new(path: PathBuf, key: SecureKey) -> Self {
        Self {
            path,
            key,
            mutex: Mutex::new(()),
        }
    }

    fn context() -> EncryptionContext {
        EncryptionContext {
            purpose: "secret-store-fallback-v1".to_owned(),
            object_id: "secrets".to_owned(),
        }
    }

    fn load_map(&self) -> Result<BTreeMap<String, String>, SecretStoreBackendResult> {
        let result = read_encrypted_file(
            &self.path,
            &self.key,
            &Self::context(),
            MAX_FALLBACK_STORE_BYTES,
        );
        match result.status {
            EncryptedReadStatus::NotFound => Ok(BTreeMap::new()),
            EncryptedReadStatus::Success => serde_json::from_slice::<BTreeMap<String, String>>(
                &result.plaintext,
            )
            .map_err(|_| SecretStoreBackendResult {
                status: SecretStoreStatus::BackendError,
                error_category: SecretStoreErrorCategory::Protocol,
                ..SecretStoreBackendResult::default()
            }),
            EncryptedReadStatus::AuthenticationFailed => Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                ..SecretStoreBackendResult::default()
            }),
            _ => Err(SecretStoreBackendResult {
                status: SecretStoreStatus::BackendError,
                error_category: SecretStoreErrorCategory::Other,
                ..SecretStoreBackendResult::default()
            }),
        }
    }

    fn save_map(&self, map: &BTreeMap<String, String>) -> Result<(), SecretStoreBackendResult> {
        let mut encoded =
            serde_json::to_vec(map).map_err(|_| SecretStoreBackendResult::default())?;
        let ok = write_encrypted_file(&self.path, &encoded, &self.key, &Self::context());
        encoded.zeroize();
        if ok {
            Ok(())
        } else {
            Err(SecretStoreBackendResult::default())
        }
    }
}

impl SecretStoreBackend for EncryptedFileSecretBackend {
    fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult {
        if cancellation.cancelled() {
            return SecretStoreBackendResult::cancelled();
        }
        let _guard = self.mutex.lock().expect("fallback backend lock");
        match self.load_map() {
            Ok(_) => SecretStoreBackendResult {
                status: SecretStoreStatus::Success,
                error_category: SecretStoreErrorCategory::None,
                default_collection_state: SecretStoreCollectionState::Unlocked,
                value: SecureBuffer::default(),
            },
            Err(err) => err,
        }
    }

    fn lookup(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if cancellation.cancelled() {
            return SecretStoreBackendResult::cancelled();
        }
        let _guard = self.mutex.lock().expect("fallback backend lock");
        let map = match self.load_map() {
            Ok(map) => map,
            Err(err) => return err,
        };
        let key = attribute_storage_key(attributes);
        let Some(encoded) = map.get(&key) else {
            return SecretStoreBackendResult::not_found();
        };
        let mut decoded = base64::decode(encoded);
        if decoded.is_empty() {
            return SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                ..SecretStoreBackendResult::default()
            };
        }
        let value = SecureBuffer::from_bytes(&decoded);
        decoded.zeroize();
        SecretStoreBackendResult::success_with_value(value)
    }

    fn store(
        &self,
        attributes: &SecretStoreAttributes,
        value: &[u8],
        _label: &str,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if value.is_empty() {
            return SecretStoreBackendResult::invalid_request();
        }
        if cancellation.cancelled() {
            return SecretStoreBackendResult::cancelled();
        }
        let _guard = self.mutex.lock().expect("fallback backend lock");
        let mut map = match self.load_map() {
            Ok(map) => map,
            Err(err) => return err,
        };
        map.insert(attribute_storage_key(attributes), base64::encode(value));
        match self.save_map(&map) {
            Ok(()) => SecretStoreBackendResult::success(),
            Err(err) => err,
        }
    }

    fn erase(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if cancellation.cancelled() {
            return SecretStoreBackendResult::cancelled();
        }
        let _guard = self.mutex.lock().expect("fallback backend lock");
        let mut map = match self.load_map() {
            Ok(map) => map,
            Err(err) => return err,
        };
        if map.remove(&attribute_storage_key(attributes)).is_none() {
            return SecretStoreBackendResult::not_found();
        }
        match self.save_map(&map) {
            Ok(()) => SecretStoreBackendResult::success(),
            Err(err) => err,
        }
    }
}

pub struct SecretToolBackend {
    binary: String,
}

impl Default for SecretToolBackend {
    fn default() -> Self {
        Self::new("secret-tool")
    }
}

impl SecretToolBackend {
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    fn attribute_args(attributes: &SecretStoreAttributes) -> Vec<String> {
        vec![
            "application".to_owned(),
            attributes.application.clone(),
            "scope".to_owned(),
            attributes.scope.clone(),
            "owner".to_owned(),
            attributes.owner.clone(),
            "name".to_owned(),
            attributes.name.clone(),
            "version".to_owned(),
            attributes.version.clone(),
        ]
    }

    fn classify_stderr(stderr: &str) -> SecretStoreBackendResult {
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("serviceunknown")
            || lower.contains("namehasnoowner")
            || lower.contains("cannot autolaunch d-bus")
            || lower.contains("no such interface")
            || lower.contains("failed to connect to bus")
        {
            return SecretStoreBackendResult::unavailable();
        }
        if lower.contains("locked") {
            return SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Locked,
                value: SecureBuffer::default(),
            };
        }
        if lower.contains("accessdenied") || lower.contains("permission denied") {
            return SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::PermissionDenied,
                ..SecretStoreBackendResult::default()
            };
        }
        if lower.contains("cancelled") || lower.contains("canceled") {
            return SecretStoreBackendResult::cancelled();
        }
        SecretStoreBackendResult {
            status: SecretStoreStatus::BackendError,
            error_category: SecretStoreErrorCategory::Protocol,
            ..SecretStoreBackendResult::default()
        }
    }

    fn run_command(
        &self,
        args: &[String],
        stdin_bytes: Option<&[u8]>,
        cancellation: &SecretStoreCancellation,
    ) -> Result<std::process::Output, SecretStoreBackendResult> {
        if cancellation.cancelled() {
            return Err(SecretStoreBackendResult::cancelled());
        }
        let mut command = Command::new(&self.binary);
        command
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if stdin_bytes.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(SecretStoreBackendResult::unavailable());
            }
            Err(_) => {
                return Err(SecretStoreBackendResult::default());
            }
        };

        let pid = child.id() as libc::pid_t;
        cancellation.set_cancel_callback(move || unsafe {
            libc::kill(pid, libc::SIGKILL);
        });

        if let Some(input) = stdin_bytes {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input);
            }
        }

        let output = child.wait_with_output();
        cancellation.clear_cancel_callback();

        if cancellation.cancelled() {
            return Err(SecretStoreBackendResult::cancelled());
        }

        output.map_err(|_| SecretStoreBackendResult::default())
    }

    fn passive_collection_guard(
        &self,
        cancellation: &SecretStoreCancellation,
    ) -> Result<(), SecretStoreBackendResult> {
        if self.binary != "secret-tool" {
            return Ok(());
        }
        if cancellation.cancelled() {
            return Err(SecretStoreBackendResult::cancelled());
        }
        let has_bus =
            std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty());
        if !has_bus {
            return Err(SecretStoreBackendResult::unavailable());
        }
        let Ok(owner) = Command::new("busctl")
            .args([
                "--user",
                "--timeout=1s",
                "call",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "NameHasOwner",
                "s",
                "org.freedesktop.secrets",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .output()
        else {
            return Ok(());
        };
        if !owner.status.success() {
            return Err(SecretStoreBackendResult::unavailable());
        }
        let owner_text = String::from_utf8_lossy(&owner.stdout);
        if owner_text.trim() != "b true" {
            return Err(SecretStoreBackendResult::unavailable());
        }
        let Ok(alias) = Command::new("busctl")
            .args([
                "--user",
                "--timeout=1s",
                "call",
                "org.freedesktop.secrets",
                "/org/freedesktop/secrets",
                "org.freedesktop.Secret.Service",
                "ReadAlias",
                "s",
                "default",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .output()
        else {
            return Ok(());
        };
        if !alias.status.success() {
            return Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Missing,
                value: SecureBuffer::default(),
            });
        }
        let alias_stdout = String::from_utf8_lossy(&alias.stdout);
        let collection_path = alias_stdout
            .trim()
            .strip_prefix("o ")
            .map(|s| s.trim().trim_matches('"'))
            .unwrap_or("/");
        if collection_path.is_empty() || collection_path == "/" {
            return Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Missing,
                value: SecureBuffer::default(),
            });
        }
        let Ok(locked) = Command::new("busctl")
            .args([
                "--user",
                "--timeout=1s",
                "get-property",
                "org.freedesktop.secrets",
                collection_path,
                "org.freedesktop.Secret.Collection",
                "Locked",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .output()
        else {
            return Ok(());
        };
        if !locked.status.success() || String::from_utf8_lossy(&locked.stdout).trim() != "b false" {
            return Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Locked,
                value: SecureBuffer::default(),
            });
        }
        Ok(())
    }
}

impl SecretStoreBackend for SecretToolBackend {
    fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult {
        if let Err(err) = self.passive_collection_guard(cancellation) {
            return err;
        }
        let args = vec![
            "lookup".to_owned(),
            "application".to_owned(),
            "kaze-shell".to_owned(),
            "scope".to_owned(),
            "probe".to_owned(),
        ];
        match self.run_command(&args, None, cancellation) {
            Ok(output) => {
                if output.status.success() {
                    return SecretStoreBackendResult::success();
                }
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.trim().is_empty() {
                    SecretStoreBackendResult::success()
                } else {
                    Self::classify_stderr(&stderr)
                }
            }
            Err(err) => err,
        }
    }

    fn lookup(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if let Err(err) = self.passive_collection_guard(cancellation) {
            return err;
        }
        let mut args = vec!["lookup".to_owned()];
        args.extend(Self::attribute_args(attributes));
        match self.run_command(&args, None, cancellation) {
            Ok(mut output) => {
                if output.status.success() {
                    if output.stdout.is_empty() {
                        return SecretStoreBackendResult {
                            status: SecretStoreStatus::DeniedOrLocked,
                            error_category: SecretStoreErrorCategory::Locked,
                            ..SecretStoreBackendResult::default()
                        };
                    }
                    let mut raw = output.stdout.clone();
                    output.stdout.zeroize();
                    let decoded = if let Some(b64) = raw.strip_prefix(b"b64:") {
                        let bytes = base64::decode(b64);
                        raw.zeroize();
                        bytes
                    } else {
                        raw
                    };
                    let mut decoded = decoded;
                    let value = SecureBuffer::from_bytes(&decoded);
                    decoded.zeroize();
                    return SecretStoreBackendResult::success_with_value(value);
                }
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.trim().is_empty() {
                    SecretStoreBackendResult::not_found()
                } else {
                    Self::classify_stderr(&stderr)
                }
            }
            Err(err) => err,
        }
    }

    fn store(
        &self,
        attributes: &SecretStoreAttributes,
        value: &[u8],
        label: &str,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if value.is_empty() {
            return SecretStoreBackendResult::invalid_request();
        }
        if let Err(err) = self.passive_collection_guard(cancellation) {
            return err;
        }
        let mut args = vec!["store".to_owned(), format!("--label={label}")];
        args.extend(Self::attribute_args(attributes));
        let mut encoded = format!("b64:{}", base64::encode(value)).into_bytes();
        let result = self.run_command(&args, Some(&encoded), cancellation);
        encoded.zeroize();
        match result {
            Ok(output) => {
                if output.status.success() {
                    SecretStoreBackendResult::success()
                } else {
                    Self::classify_stderr(&String::from_utf8_lossy(&output.stderr))
                }
            }
            Err(err) => err,
        }
    }

    fn erase(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if let Err(err) = self.passive_collection_guard(cancellation) {
            return err;
        }
        let mut args = vec!["clear".to_owned()];
        args.extend(Self::attribute_args(attributes));
        match self.run_command(&args, None, cancellation) {
            Ok(output) => {
                if output.status.success() {
                    SecretStoreBackendResult::success()
                } else {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if stderr.trim().is_empty() {
                        SecretStoreBackendResult::not_found()
                    } else {
                        Self::classify_stderr(&stderr)
                    }
                }
            }
            Err(err) => err,
        }
    }
}

pub struct FallbackSecretStoreBackend {
    primary: Box<dyn SecretStoreBackend>,
    fallback: Option<EncryptedFileSecretBackend>,
}

impl FallbackSecretStoreBackend {
    pub fn new(
        primary: Box<dyn SecretStoreBackend>,
        fallback: Option<EncryptedFileSecretBackend>,
    ) -> Self {
        Self { primary, fallback }
    }
}

impl SecretStoreBackend for FallbackSecretStoreBackend {
    fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult {
        let res = self.primary.probe(cancellation);
        if res.status == SecretStoreStatus::Unavailable {
            if let Some(fallback) = &self.fallback {
                return fallback.probe(cancellation);
            }
        }
        res
    }

    fn lookup(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        let res = self.primary.lookup(attributes, cancellation);
        if res.status == SecretStoreStatus::Unavailable {
            if let Some(fallback) = &self.fallback {
                return fallback.lookup(attributes, cancellation);
            }
        }
        res
    }

    fn store(
        &self,
        attributes: &SecretStoreAttributes,
        value: &[u8],
        label: &str,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        let res = self.primary.store(attributes, value, label, cancellation);
        if res.status == SecretStoreStatus::Unavailable {
            if let Some(fallback) = &self.fallback {
                return fallback.store(attributes, value, label, cancellation);
            }
        }
        res
    }

    fn erase(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        let res = self.primary.erase(attributes, cancellation);
        if res.status == SecretStoreStatus::Unavailable {
            if let Some(fallback) = &self.fallback {
                return fallback.erase(attributes, cancellation);
            }
        }
        res
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OperationKind {
    Probe,
    Lookup,
    Store,
    Erase,
}

const fn operation_name(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Probe => "probe",
        OperationKind::Lookup => "lookup",
        OperationKind::Store => "store",
        OperationKind::Erase => "erase",
    }
}

const fn status_name(status: SecretStoreStatus) -> &'static str {
    match status {
        SecretStoreStatus::Success => "success",
        SecretStoreStatus::NotFound => "not-found",
        SecretStoreStatus::Unavailable => "unavailable",
        SecretStoreStatus::Cancelled => "cancelled",
        SecretStoreStatus::DeniedOrLocked => "denied-or-locked",
        SecretStoreStatus::BackendError => "backend-error",
    }
}

const fn category_name(category: SecretStoreErrorCategory) -> &'static str {
    match category {
        SecretStoreErrorCategory::None => "none",
        SecretStoreErrorCategory::ProviderUnavailable => "provider-unavailable",
        SecretStoreErrorCategory::Cancelled => "cancelled",
        SecretStoreErrorCategory::Locked => "locked",
        SecretStoreErrorCategory::PermissionDenied => "permission-denied",
        SecretStoreErrorCategory::Protocol => "protocol",
        SecretStoreErrorCategory::InvalidRequest => "invalid-request",
        SecretStoreErrorCategory::Other => "other",
    }
}

const fn collection_state_name(state: SecretStoreCollectionState) -> &'static str {
    match state {
        SecretStoreCollectionState::Unknown => "unknown",
        SecretStoreCollectionState::Missing => "missing",
        SecretStoreCollectionState::Locked => "locked",
        SecretStoreCollectionState::Unlocked => "unlocked",
    }
}

pub type LookupCallback = Box<dyn FnOnce(SecretStoreStatus, SecureBuffer) + Send>;
pub type StatusCallback = Box<dyn FnOnce(SecretStoreStatus) + Send>;

struct Request {
    kind: OperationKind,
    id: SecretId,
    attributes: SecretStoreAttributes,
    value: SecureBuffer,
    label: String,
    lookup_callback: Option<LookupCallback>,
    status_callback: Option<StatusCallback>,
    cancellation: Arc<SecretStoreCancellation>,
    valid: bool,
}

struct Completion {
    kind: OperationKind,
    id: SecretId,
    result: SecretStoreBackendResult,
    lookup_callback: Option<LookupCallback>,
    status_callback: Option<StatusCallback>,
    cancellation: Arc<SecretStoreCancellation>,
}

struct QueueState {
    requests: VecDeque<Request>,
    active_cancellation: Option<Arc<SecretStoreCancellation>>,
    shutdown: bool,
}

struct DispatchState {
    availability_status: Option<SecretStoreStatus>,
    last_logged_status: Option<SecretStoreStatus>,
    last_error_log: Option<Instant>,
}

struct SharedState {
    backend: Box<dyn SecretStoreBackend>,
    event_fd: RawFd,
    queue: Mutex<QueueState>,
    queue_cv: Condvar,
    completions: Mutex<VecDeque<Completion>>,
    dispatch_state: Mutex<DispatchState>,
}

impl SharedState {
    fn signal_main(&self) {
        let one: u64 = 1;
        let written = unsafe {
            libc::write(
                self.event_fd,
                (&raw const one).cast(),
                std::mem::size_of::<u64>(),
            )
        };
        if written < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EAGAIN) {
                LOG.warn(format_args!(
                    "failed to signal SecretStore eventfd: {}",
                    err
                ));
            }
        }
    }

    fn drain_event_fd(&self) {
        let mut ignored: u64 = 0;
        loop {
            let n = unsafe {
                libc::read(
                    self.event_fd,
                    (&raw mut ignored).cast(),
                    std::mem::size_of::<u64>(),
                )
            };
            if n <= 0 {
                break;
            }
        }
    }

    fn worker_loop(&self) {
        loop {
            let request = {
                let mut queue = self.queue.lock().expect("queue lock");
                while !queue.shutdown && queue.requests.is_empty() {
                    queue = self.queue_cv.wait(queue).expect("queue condvar");
                }
                if queue.shutdown {
                    return;
                }
                let Some(request) = queue.requests.pop_front() else {
                    continue;
                };
                queue.active_cancellation = Some(Arc::clone(&request.cancellation));
                request
            };

            let result = if !request.valid {
                SecretStoreBackendResult::invalid_request()
            } else if request.cancellation.cancelled() {
                SecretStoreBackendResult::cancelled()
            } else {
                match request.kind {
                    OperationKind::Probe => self.backend.probe(&request.cancellation),
                    OperationKind::Lookup => self
                        .backend
                        .lookup(&request.attributes, &request.cancellation),
                    OperationKind::Store => self.backend.store(
                        &request.attributes,
                        request.value.bytes(),
                        &request.label,
                        &request.cancellation,
                    ),
                    OperationKind::Erase => self
                        .backend
                        .erase(&request.attributes, &request.cancellation),
                }
            };

            {
                let mut queue = self.queue.lock().expect("queue lock");
                queue.active_cancellation = None;
                if queue.shutdown {
                    return;
                }
            }

            {
                let mut completions = self.completions.lock().expect("completions lock");
                completions.push_back(Completion {
                    kind: request.kind,
                    id: request.id,
                    result,
                    lookup_callback: request.lookup_callback,
                    status_callback: request.status_callback,
                    cancellation: request.cancellation,
                });
            }
            self.signal_main();
        }
    }

    fn log_result(&self, state: &mut DispatchState, completion: &Completion) {
        let status = completion.result.status;
        if status == SecretStoreStatus::Success {
            return;
        }
        if status == SecretStoreStatus::NotFound {
            LOG.debug(format_args!(
                "operation={} scope={} status={} default-collection={}",
                operation_name(completion.kind),
                completion.id.scope,
                status_name(status),
                collection_state_name(completion.result.default_collection_state)
            ));
            return;
        }
        if status == SecretStoreStatus::Cancelled {
            LOG.debug(format_args!(
                "operation={} scope={} status={} category={} default-collection={}",
                operation_name(completion.kind),
                completion.id.scope,
                status_name(status),
                category_name(completion.result.error_category),
                collection_state_name(completion.result.default_collection_state)
            ));
            return;
        }

        let now = Instant::now();
        let repeated = state.last_logged_status == Some(status);
        if repeated
            && state.last_error_log.is_some_and(|last| {
                now.saturating_duration_since(last) < REPEATED_ERROR_LOG_INTERVAL
            })
        {
            return;
        }
        state.last_logged_status = Some(status);
        state.last_error_log = Some(now);
        LOG.warn(format_args!(
            "operation={} scope={} status={} category={} default-collection={}",
            operation_name(completion.kind),
            completion.id.scope,
            status_name(status),
            category_name(completion.result.error_category),
            collection_state_name(completion.result.default_collection_state)
        ));
    }
}

pub struct SecretStore {
    shared: Arc<SharedState>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Default for SecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore {
    pub fn new() -> Self {
        Self::with_backend(Box::new(crate::libsecret_backend::LibsecretBackend))
    }

    pub fn with_backend(backend: Box<dyn SecretStoreBackend>) -> Self {
        let event_fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        assert!(event_fd >= 0, "failed to create SecretStore eventfd");

        let shared = Arc::new(SharedState {
            backend,
            event_fd,
            queue: Mutex::new(QueueState {
                requests: VecDeque::new(),
                active_cancellation: None,
                shutdown: false,
            }),
            queue_cv: Condvar::new(),
            completions: Mutex::new(VecDeque::new()),
            dispatch_state: Mutex::new(DispatchState {
                availability_status: None,
                last_logged_status: None,
                last_error_log: None,
            }),
        });

        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("kaze-secret-store".to_owned())
            .spawn(move || worker_shared.worker_loop())
            .expect("spawn SecretStore worker thread");

        Self {
            shared,
            worker: Mutex::new(Some(handle)),
        }
    }

    fn enqueue(&self, request: Request) -> SecretStoreOperation {
        let cancellation = Arc::clone(&request.cancellation);
        {
            let mut queue = self.shared.queue.lock().expect("queue lock");
            if queue.shutdown {
                drop(queue);
                cancellation.cancel();
                return SecretStoreOperation::new(Arc::downgrade(&cancellation));
            }
            queue.requests.push_back(request);
        }
        self.shared.queue_cv.notify_one();
        SecretStoreOperation::new(Arc::downgrade(&cancellation))
    }

    pub fn lookup<F>(&self, id: &SecretId, callback: F) -> SecretStoreOperation
    where
        F: FnOnce(SecretStoreStatus, SecureBuffer) + Send + 'static,
    {
        let valid = is_valid_secret_id(id);
        self.enqueue(Request {
            kind: OperationKind::Lookup,
            id: id.clone(),
            attributes: secret_store_attributes(id),
            value: SecureBuffer::default(),
            label: String::new(),
            lookup_callback: Some(Box::new(callback)),
            status_callback: None,
            cancellation: Arc::new(SecretStoreCancellation::new()),
            valid,
        })
    }

    pub fn store<F>(
        &self,
        id: &SecretId,
        value: SecureBuffer,
        label: impl Into<String>,
        callback: F,
    ) -> SecretStoreOperation
    where
        F: FnOnce(SecretStoreStatus) + Send + 'static,
    {
        let valid = is_valid_secret_id(id);
        self.enqueue(Request {
            kind: OperationKind::Store,
            id: id.clone(),
            attributes: secret_store_attributes(id),
            value,
            label: label.into(),
            lookup_callback: None,
            status_callback: Some(Box::new(callback)),
            cancellation: Arc::new(SecretStoreCancellation::new()),
            valid,
        })
    }

    pub fn erase<F>(&self, id: &SecretId, callback: F) -> SecretStoreOperation
    where
        F: FnOnce(SecretStoreStatus) + Send + 'static,
    {
        let valid = is_valid_secret_id(id);
        self.enqueue(Request {
            kind: OperationKind::Erase,
            id: id.clone(),
            attributes: secret_store_attributes(id),
            value: SecureBuffer::default(),
            label: String::new(),
            lookup_callback: None,
            status_callback: Some(Box::new(callback)),
            cancellation: Arc::new(SecretStoreCancellation::new()),
            valid,
        })
    }

    pub fn retry_availability_check<F>(&self, callback: F) -> SecretStoreOperation
    where
        F: FnOnce(SecretStoreStatus) + Send + 'static,
    {
        self.enqueue(Request {
            kind: OperationKind::Probe,
            id: SecretId::default(),
            attributes: SecretStoreAttributes::default(),
            value: SecureBuffer::default(),
            label: String::new(),
            lookup_callback: None,
            status_callback: Some(Box::new(callback)),
            cancellation: Arc::new(SecretStoreCancellation::new()),
            valid: true,
        })
    }

    pub fn availability_status(&self) -> Option<SecretStoreStatus> {
        self.shared
            .dispatch_state
            .lock()
            .expect("dispatch state lock")
            .availability_status
    }

    pub fn poll_fd(&self) -> RawFd {
        self.shared.event_fd
    }

    pub fn dispatch_ready(&self, fds: &[PollFd], start: usize) {
        let Some(entry) = fds.get(start) else {
            return;
        };
        if (entry.revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP)) == 0 {
            return;
        }
        self.shared.drain_event_fd();

        let completions = {
            let mut guard = self.shared.completions.lock().expect("completions lock");
            std::mem::take(&mut *guard)
        };

        for completion in completions {
            if completion.cancellation.cancelled() {
                continue;
            }
            {
                let mut state = self
                    .shared
                    .dispatch_state
                    .lock()
                    .expect("dispatch state lock");
                let status = completion.result.status;
                state.availability_status = Some(if status == SecretStoreStatus::NotFound {
                    SecretStoreStatus::Success
                } else {
                    status
                });
                self.shared.log_result(&mut state, &completion);
            }
            if completion.kind == OperationKind::Lookup {
                if let Some(callback) = completion.lookup_callback {
                    callback(completion.result.status, completion.result.value);
                }
            } else if let Some(callback) = completion.status_callback {
                callback(completion.result.status);
            }
        }
    }
}

impl PollSource for SecretStore {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.poll_fd()));
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        self.dispatch_ready(fds, start);
    }
}

pub struct SecretStorePollSource(pub Arc<SecretStore>);

impl PollSource for SecretStorePollSource {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.0.poll_fd()));
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        self.0.dispatch_ready(fds, start);
    }
}

impl Drop for SecretStore {
    fn drop(&mut self) {
        let active = {
            let mut queue = self.shared.queue.lock().expect("queue lock");
            queue.shutdown = true;
            let queued = std::mem::take(&mut queue.requests);
            for request in queued {
                request.cancellation.cancel();
            }
            queue.active_cancellation.clone()
        };
        if let Some(active) = active {
            active.cancel();
        }
        self.shared.queue_cv.notify_all();
        if let Some(handle) = self.worker.lock().expect("worker lock").take() {
            let _ = handle.join();
        }
        self.shared
            .completions
            .lock()
            .expect("completions lock")
            .clear();
        unsafe {
            libc::close(self.shared.event_fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure_buffer::initialize_security_primitives;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct FakeState {
        values: BTreeMap<String, Vec<u8>>,
        forced: Option<(SecretStoreStatus, SecretStoreErrorCategory)>,
        last_attributes: Option<SecretStoreAttributes>,
        worker_thread: Option<thread::ThreadId>,
        calls: usize,
        blocked: bool,
    }

    struct FakeBackend {
        state: Arc<(Mutex<FakeState>, Condvar)>,
    }

    impl FakeBackend {
        fn new() -> (Self, Arc<(Mutex<FakeState>, Condvar)>) {
            let state = Arc::new((
                Mutex::new(FakeState {
                    values: BTreeMap::new(),
                    forced: None,
                    last_attributes: None,
                    worker_thread: None,
                    calls: 0,
                    blocked: false,
                }),
                Condvar::new(),
            ));
            (
                Self {
                    state: Arc::clone(&state),
                },
                state,
            )
        }

        fn prepare(
            &self,
            cancellation: &SecretStoreCancellation,
        ) -> Option<SecretStoreBackendResult> {
            let notify_state = Arc::clone(&self.state);
            cancellation.set_cancel_callback(move || {
                notify_state.1.notify_all();
            });
            let (lock, cv) = &*self.state;
            let mut guard = lock.lock().expect("fake lock");
            guard.calls += 1;
            guard.worker_thread = Some(thread::current().id());
            cv.notify_all();
            while guard.blocked && !cancellation.cancelled() {
                guard = cv.wait(guard).expect("fake wait");
            }
            let result = if cancellation.cancelled() {
                Some(SecretStoreBackendResult::cancelled())
            } else {
                guard
                    .forced
                    .map(|(status, category)| SecretStoreBackendResult {
                        status,
                        error_category: category,
                        ..SecretStoreBackendResult::default()
                    })
            };
            drop(guard);
            cancellation.clear_cancel_callback();
            result
        }
    }

    impl SecretStoreBackend for FakeBackend {
        fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult {
            if let Some(forced) = self.prepare(cancellation) {
                return forced;
            }
            SecretStoreBackendResult::success()
        }

        fn lookup(
            &self,
            attributes: &SecretStoreAttributes,
            cancellation: &SecretStoreCancellation,
        ) -> SecretStoreBackendResult {
            self.state.0.lock().expect("fake lock").last_attributes = Some(attributes.clone());
            if let Some(forced) = self.prepare(cancellation) {
                return forced;
            }
            let guard = self.state.0.lock().expect("fake lock");
            match guard.values.get(&attribute_storage_key(attributes)) {
                Some(bytes) => {
                    SecretStoreBackendResult::success_with_value(SecureBuffer::from_bytes(bytes))
                }
                None => SecretStoreBackendResult::not_found(),
            }
        }

        fn store(
            &self,
            attributes: &SecretStoreAttributes,
            value: &[u8],
            _label: &str,
            cancellation: &SecretStoreCancellation,
        ) -> SecretStoreBackendResult {
            self.state.0.lock().expect("fake lock").last_attributes = Some(attributes.clone());
            if let Some(forced) = self.prepare(cancellation) {
                return forced;
            }
            self.state
                .0
                .lock()
                .expect("fake lock")
                .values
                .insert(attribute_storage_key(attributes), value.to_vec());
            SecretStoreBackendResult::success()
        }

        fn erase(
            &self,
            attributes: &SecretStoreAttributes,
            cancellation: &SecretStoreCancellation,
        ) -> SecretStoreBackendResult {
            self.state.0.lock().expect("fake lock").last_attributes = Some(attributes.clone());
            if let Some(forced) = self.prepare(cancellation) {
                return forced;
            }
            let removed = self
                .state
                .0
                .lock()
                .expect("fake lock")
                .values
                .remove(&attribute_storage_key(attributes))
                .is_some();
            if removed {
                SecretStoreBackendResult::success()
            } else {
                SecretStoreBackendResult::not_found()
            }
        }
    }

    fn dispatch_completion(store: &mut SecretStore) {
        let mut fds = Vec::new();
        let start = store.add_poll_fds(&mut fds);
        assert_eq!(start, 0);
        assert_eq!(fds.len(), 1);
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 2000) };
        assert_eq!(ready, 1);
        store.dispatch(&fds, start);
    }

    #[test]
    fn validates_secret_ids_and_attributes() {
        let id = SecretId {
            scope: "calendar".to_owned(),
            owner: "personal".to_owned(),
            name: "refresh-token".to_owned(),
        };
        let attrs = secret_store_attributes(&id);
        assert_eq!(SECRET_STORE_SCHEMA_NAME, "dev.kaze.Secret");
        assert_eq!(attrs.application, "kaze-shell");
        assert_eq!(attrs.scope, "calendar");
        assert_eq!(attrs.owner, "personal");
        assert_eq!(attrs.name, "refresh-token");
        assert_eq!(attrs.version, "1");
        assert!(is_valid_secret_id(&id));
        assert!(is_valid_secret_id(&SecretId {
            scope: "storage".to_owned(),
            owner: "encrypted-state".to_owned(),
            name: "master-key".to_owned(),
        }));
        assert!(!is_valid_secret_id(&SecretId {
            scope: "calendar".to_owned(),
            owner: "personal".to_owned(),
            name: "access-token".to_owned(),
        }));
        assert!(!is_valid_secret_id(&SecretId {
            scope: "storage".to_owned(),
            owner: "".to_owned(),
            name: "master-key".to_owned(),
        }));

        let (backend, state) = FakeBackend::new();
        let mut store = SecretStore::with_backend(Box::new(backend));
        let received = Arc::new(Mutex::new(None));
        let recv_ref = Arc::clone(&received);
        store.lookup(
            &SecretId {
                scope: "calendar".to_owned(),
                owner: "personal".to_owned(),
                name: "access-token".to_owned(),
            },
            move |status, _| {
                *recv_ref.lock().expect("recv lock") = Some(status);
            },
        );
        dispatch_completion(&mut store);
        assert_eq!(
            *received.lock().expect("recv lock"),
            Some(SecretStoreStatus::BackendError)
        );
        assert_eq!(state.0.lock().expect("fake lock").calls, 0);
    }

    #[test]
    fn binary_store_replace_lookup_and_erase_on_worker_thread() {
        let (backend, state) = FakeBackend::new();
        let mut store = SecretStore::with_backend(Box::new(backend));
        let main_thread = thread::current().id();
        let id = SecretId {
            scope: "storage".to_owned(),
            owner: "encrypted-state".to_owned(),
            name: "master-key".to_owned(),
        };

        let status_slot = Arc::new(Mutex::new(None));
        let sref = Arc::clone(&status_slot);
        store.store(
            &id,
            SecureBuffer::from_bytes(&[1, 0, 2, 0, 3]),
            "Kaze Shell key",
            move |status| *sref.lock().expect("status") = Some(status),
        );
        dispatch_completion(&mut store);
        assert_eq!(
            *status_slot.lock().expect("status"),
            Some(SecretStoreStatus::Success)
        );

        let sref = Arc::clone(&status_slot);
        store.store(
            &id,
            SecureBuffer::from_bytes(&[9, 0, 8, 7]),
            "Kaze Shell key",
            move |status| *sref.lock().expect("status") = Some(status),
        );
        dispatch_completion(&mut store);
        assert_eq!(
            *status_slot.lock().expect("status"),
            Some(SecretStoreStatus::Success)
        );

        let loaded = Arc::new(Mutex::new(Vec::new()));
        let cb_thread = Arc::new(Mutex::new(None));
        let lref = Arc::clone(&loaded);
        let tref = Arc::clone(&cb_thread);
        store.lookup(&id, move |status, buf| {
            assert_eq!(status, SecretStoreStatus::Success);
            *lref.lock().expect("loaded") = buf.bytes().to_vec();
            *tref.lock().expect("thread") = Some(thread::current().id());
        });
        dispatch_completion(&mut store);
        assert_eq!(*loaded.lock().expect("loaded"), vec![9, 0, 8, 7]);
        assert_eq!(*cb_thread.lock().expect("thread"), Some(main_thread));
        assert_ne!(
            state.0.lock().expect("fake lock").worker_thread,
            Some(main_thread)
        );

        let sref = Arc::clone(&status_slot);
        store.erase(&id, move |status| {
            *sref.lock().expect("status") = Some(status);
        });
        dispatch_completion(&mut store);
        assert_eq!(
            *status_slot.lock().expect("status"),
            Some(SecretStoreStatus::Success)
        );

        let sref = Arc::clone(&status_slot);
        store.erase(&id, move |status| {
            *sref.lock().expect("status") = Some(status);
        });
        dispatch_completion(&mut store);
        assert_eq!(
            *status_slot.lock().expect("status"),
            Some(SecretStoreStatus::NotFound)
        );
        assert_eq!(
            store.availability_status(),
            Some(SecretStoreStatus::Success)
        );
    }

    #[test]
    fn cancellation_prevents_callback_delivery() {
        let (backend, state) = FakeBackend::new();
        state.0.lock().expect("fake lock").blocked = true;
        let mut store = SecretStore::with_backend(Box::new(backend));
        let called = Arc::new(AtomicBool::new(false));
        let cref = Arc::clone(&called);

        let op = store.lookup(
            &SecretId {
                scope: "calendar".to_owned(),
                owner: "personal".to_owned(),
                name: "password".to_owned(),
            },
            move |_, _| {
                cref.store(true, Ordering::SeqCst);
            },
        );

        let (lock, cv) = &*state;
        let mut guard = lock.lock().expect("wait lock");
        while guard.calls < 1 {
            guard = cv.wait(guard).expect("wait cv");
        }
        drop(guard);

        op.cancel();
        dispatch_completion(&mut store);
        assert!(op.cancelled());
        assert!(!called.load(Ordering::SeqCst));
    }

    #[test]
    fn fallback_backend_uses_encrypted_file_when_primary_unavailable() {
        assert!(initialize_security_primitives());
        let dir = tempfile::tempdir().expect("tempdir");
        let key = SecureKey::generate().expect("key");
        let file_backend = EncryptedFileSecretBackend::new(dir.path().join("secrets.enc"), key);

        let (primary, primary_state) = FakeBackend::new();
        primary_state.0.lock().expect("primary lock").forced = Some((
            SecretStoreStatus::Unavailable,
            SecretStoreErrorCategory::ProviderUnavailable,
        ));
        let fallback = FallbackSecretStoreBackend::new(Box::new(primary), Some(file_backend));
        let mut store = SecretStore::with_backend(Box::new(fallback));

        let id = SecretId {
            scope: "storage".to_owned(),
            owner: "encrypted-state".to_owned(),
            name: "master-key".to_owned(),
        };
        let done = Arc::new(AtomicUsize::new(0));
        let dref = Arc::clone(&done);
        store.store(
            &id,
            SecureBuffer::from_bytes(&[42u8; 32]),
            "Master",
            move |status| {
                assert_eq!(status, SecretStoreStatus::Success);
                dref.fetch_add(1, Ordering::SeqCst);
            },
        );
        dispatch_completion(&mut store);

        let dref = Arc::clone(&done);
        store.lookup(&id, move |status, buf| {
            assert_eq!(status, SecretStoreStatus::Success);
            assert_eq!(buf.bytes(), &[42u8; 32]);
            dref.fetch_add(1, Ordering::SeqCst);
        });
        dispatch_completion(&mut store);
        assert_eq!(done.load(Ordering::SeqCst), 2);
    }
}
