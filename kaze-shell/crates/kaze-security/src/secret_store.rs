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
const SECRET_SERVICE_NAME: &str = "org.freedesktop.secrets";
const SECRET_SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SECRET_SERVICE_INTERFACE: &str = "org.freedesktop.Secret.Service";
const SECRET_COLLECTION_INTERFACE: &str = "org.freedesktop.Secret.Collection";
const SECRET_SESSION_INTERFACE: &str = "org.freedesktop.Secret.Session";
const DBUS_PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
const PASSIVE_GUARD_TIMEOUT: Duration = Duration::from_secs(2);
const SESSION_CLOSE_TIMEOUT: Duration = Duration::from_millis(500);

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
        passive_default_collection_guard(cancellation)
    }
}

fn is_no_reply_disconnect(detail: Option<&str>) -> bool {
    detail.is_none_or(|msg| msg.to_ascii_lowercase().contains("disconnected"))
}

fn is_bus_service_unavailable(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, detail, _) => match name.as_str() {
            "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.Spawn.ServiceNotFound"
            | "org.freedesktop.DBus.Error.Disconnected" => true,
            "org.freedesktop.DBus.Error.NoReply" => is_no_reply_disconnect(detail.as_deref()),
            _ => false,
        },
        zbus::Error::FDO(fdo) => match fdo.as_ref() {
            zbus::fdo::Error::NameHasNoOwner(_)
            | zbus::fdo::Error::ServiceUnknown(_)
            | zbus::fdo::Error::Disconnected(_) => true,
            zbus::fdo::Error::NoReply(msg) => is_no_reply_disconnect(Some(msg.as_str())),
            _ => false,
        },
        zbus::Error::InputOutput(_) | zbus::Error::Address(_) => true,
        _ => false,
    }
}

async fn dbus_call_no_autostart<B, R>(
    connection: &zbus::Connection,
    destination: &str,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let proxy: zbus::Proxy<'_> = zbus::proxy::Builder::new(connection)
        .destination(destination)?
        .path(path)?
        .interface(interface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    proxy
        .call_with_flags(method, zbus::proxy::MethodFlags::NoAutoStart.into(), body)
        .await?
        .ok_or_else(|| zbus::Error::Failure("D-Bus reply missing".into()))
}

async fn probe_default_collection_unlocked(address: &str) -> Result<(), SecretStoreBackendResult> {
    let deadline = tokio::time::Instant::now() + PASSIVE_GUARD_TIMEOUT;
    let builder = zbus::connection::Builder::address(address)
        .map_err(|_| SecretStoreBackendResult::unavailable())?;
    let connection = tokio::time::timeout_at(deadline, builder.build())
        .await
        .map_err(|_| SecretStoreBackendResult::unavailable())?
        .map_err(|_| SecretStoreBackendResult::unavailable())?;

    let result = async {
        let owner = tokio::time::timeout_at(deadline, async {
            let dbus = zbus::fdo::DBusProxy::new(&connection)
                .await
                .map_err(|_| SecretStoreBackendResult::unavailable())?;
            let service_name: zbus::names::BusName<'_> = SECRET_SERVICE_NAME
                .try_into()
                .map_err(|_| SecretStoreBackendResult::unavailable())?;
            let has_owner = dbus
                .name_has_owner(service_name.clone())
                .await
                .map_err(|_| SecretStoreBackendResult::unavailable())?;
            if !has_owner {
                return Err(SecretStoreBackendResult::unavailable());
            }
            dbus.get_name_owner(service_name)
                .await
                .map_err(|_| SecretStoreBackendResult::unavailable())
        })
        .await
        .map_err(|_| SecretStoreBackendResult::unavailable())??;

        let barrier = tokio::time::timeout_at(
            deadline,
            dbus_call_no_autostart::<
                _,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            >(
                &connection,
                owner.as_str(),
                SECRET_SERVICE_PATH,
                DBUS_PROPERTIES_INTERFACE,
                "GetAll",
                &(SECRET_SERVICE_INTERFACE,),
            ),
        )
        .await;
        match barrier {
            Ok(Ok(_)) => {}
            Ok(Err(err)) if is_bus_service_unavailable(&err) => {
                return Err(SecretStoreBackendResult::unavailable());
            }
            Ok(Err(_)) => {}
            Err(_) => {
                return Err(SecretStoreBackendResult {
                    status: SecretStoreStatus::DeniedOrLocked,
                    error_category: SecretStoreErrorCategory::Locked,
                    default_collection_state: SecretStoreCollectionState::Locked,
                    value: SecureBuffer::default(),
                });
            }
        }

        let (_, session): (zbus::zvariant::OwnedValue, zbus::zvariant::OwnedObjectPath) =
            tokio::time::timeout_at(
                deadline,
                dbus_call_no_autostart(
                    &connection,
                    owner.as_str(),
                    SECRET_SERVICE_PATH,
                    SECRET_SERVICE_INTERFACE,
                    "OpenSession",
                    &("plain", zbus::zvariant::Value::from("")),
                ),
            )
            .await
            .map_err(|_| SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Locked,
                value: SecureBuffer::default(),
            })?
            .map_err(|err| {
                if is_bus_service_unavailable(&err) {
                    SecretStoreBackendResult::unavailable()
                } else {
                    SecretStoreBackendResult {
                        status: SecretStoreStatus::DeniedOrLocked,
                        error_category: SecretStoreErrorCategory::Locked,
                        default_collection_state: SecretStoreCollectionState::Unknown,
                        value: SecureBuffer::default(),
                    }
                }
            })?;

        if session.as_str().is_empty() || session.as_str() == "/" {
            return Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Unknown,
                value: SecureBuffer::default(),
            });
        }

        let check = tokio::time::timeout_at(deadline, async {
            let collection_path: zbus::zvariant::OwnedObjectPath = dbus_call_no_autostart(
                &connection,
                owner.as_str(),
                SECRET_SERVICE_PATH,
                SECRET_SERVICE_INTERFACE,
                "ReadAlias",
                &("default",),
            )
            .await
            .map_err(|err| {
                if is_bus_service_unavailable(&err) {
                    SecretStoreBackendResult::unavailable()
                } else {
                    SecretStoreBackendResult {
                        status: SecretStoreStatus::DeniedOrLocked,
                        error_category: SecretStoreErrorCategory::Locked,
                        default_collection_state: SecretStoreCollectionState::Missing,
                        value: SecureBuffer::default(),
                    }
                }
            })?;

            if collection_path.as_str().is_empty() || collection_path.as_str() == "/" {
                return Err(SecretStoreBackendResult {
                    status: SecretStoreStatus::DeniedOrLocked,
                    error_category: SecretStoreErrorCategory::Locked,
                    default_collection_state: SecretStoreCollectionState::Missing,
                    value: SecureBuffer::default(),
                });
            }

            let locked_value: zbus::zvariant::OwnedValue = dbus_call_no_autostart(
                &connection,
                owner.as_str(),
                collection_path.as_str(),
                DBUS_PROPERTIES_INTERFACE,
                "Get",
                &(SECRET_COLLECTION_INTERFACE, "Locked"),
            )
            .await
            .map_err(|err| {
                if is_bus_service_unavailable(&err) {
                    SecretStoreBackendResult::unavailable()
                } else {
                    SecretStoreBackendResult {
                        status: SecretStoreStatus::DeniedOrLocked,
                        error_category: SecretStoreErrorCategory::Locked,
                        default_collection_state: SecretStoreCollectionState::Locked,
                        value: SecureBuffer::default(),
                    }
                }
            })?;

            let locked = bool::try_from(locked_value).unwrap_or(true);
            if locked {
                return Err(SecretStoreBackendResult {
                    status: SecretStoreStatus::DeniedOrLocked,
                    error_category: SecretStoreErrorCategory::Locked,
                    default_collection_state: SecretStoreCollectionState::Locked,
                    value: SecureBuffer::default(),
                });
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|_| {
            Err(SecretStoreBackendResult {
                status: SecretStoreStatus::DeniedOrLocked,
                error_category: SecretStoreErrorCategory::Locked,
                default_collection_state: SecretStoreCollectionState::Locked,
                value: SecureBuffer::default(),
            })
        });

        let _ = tokio::time::timeout(
            SESSION_CLOSE_TIMEOUT,
            dbus_call_no_autostart::<_, ()>(
                &connection,
                owner.as_str(),
                session.as_str(),
                SECRET_SESSION_INTERFACE,
                "Close",
                &(),
            ),
        )
        .await;

        check
    }
    .await;

    let _ = tokio::time::timeout(SESSION_CLOSE_TIMEOUT, connection.close()).await;
    result
}

fn passive_default_collection_guard_blocking(
    address: &str,
    cancellation: &SecretStoreCancellation,
) -> Result<(), SecretStoreBackendResult> {
    if cancellation.cancelled() {
        return Err(SecretStoreBackendResult::cancelled());
    }
    if address.is_empty() {
        return Err(SecretStoreBackendResult::unavailable());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| SecretStoreBackendResult::unavailable())?;
    let notify = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&notify);
    cancellation.set_cancel_callback(move || {
        signal.notify_one();
    });
    let result = runtime.block_on(async {
        if cancellation.cancelled() {
            return Err(SecretStoreBackendResult::cancelled());
        }
        tokio::select! {
            biased;
            _ = notify.notified() => Err(SecretStoreBackendResult::cancelled()),
            res = probe_default_collection_unlocked(address) => res,
        }
    });
    cancellation.clear_cancel_callback();
    if cancellation.cancelled() {
        return Err(SecretStoreBackendResult::cancelled());
    }
    result
}

pub(crate) fn passive_default_collection_guard_at(
    address: &str,
    cancellation: &SecretStoreCancellation,
) -> Result<(), SecretStoreBackendResult> {
    if cancellation.cancelled() {
        return Err(SecretStoreBackendResult::cancelled());
    }
    if address.is_empty() {
        return Err(SecretStoreBackendResult::unavailable());
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        thread::scope(|scope| {
            scope
                .spawn(|| passive_default_collection_guard_blocking(address, cancellation))
                .join()
                .unwrap_or_else(|_| Err(SecretStoreBackendResult::default()))
        })
    } else {
        passive_default_collection_guard_blocking(address, cancellation)
    }
}

pub(crate) fn passive_default_collection_guard(
    cancellation: &SecretStoreCancellation,
) -> Result<(), SecretStoreBackendResult> {
    if cancellation.cancelled() {
        return Err(SecretStoreBackendResult::cancelled());
    }
    let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else {
        return Err(SecretStoreBackendResult::unavailable());
    };
    if address.is_empty() {
        return Err(SecretStoreBackendResult::unavailable());
    }
    passive_default_collection_guard_at(&address, cancellation)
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

    struct TestPrivateBus {
        daemon: std::process::Child,
        _dir: tempfile::TempDir,
        address: String,
    }

    impl TestPrivateBus {
        fn start(servicedir: &std::path::Path) -> Self {
            use std::io::{BufRead, BufReader};
            let dir = tempfile::tempdir().expect("tempdir");
            let sock = dir.path().join("bus");
            let conf = dir.path().join("dbus.conf");
            std::fs::write(
                &conf,
                format!(
                    "<busconfig><type>session</type><listen>unix:path={}</listen><servicedir>{}</servicedir><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/><allow receive_sender='*' eavesdrop='true'/><allow own='*'/></policy></busconfig>",
                    sock.display(),
                    servicedir.display()
                ),
            )
            .expect("write dbus.conf");
            let mut daemon = Command::new("dbus-daemon")
                .args([
                    "--nofork",
                    "--nopidfile",
                    "--print-address=1",
                    "--config-file",
                ])
                .arg(&conf)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn dbus-daemon");
            let stdout = daemon.stdout.take().expect("dbus-daemon stdout");
            let mut address = String::new();
            BufReader::new(stdout)
                .read_line(&mut address)
                .expect("read bus address");
            let address = address.trim().to_owned();
            assert!(address.starts_with("unix:path="));
            Self {
                daemon,
                _dir: dir,
                address,
            }
        }
    }

    impl Drop for TestPrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    #[derive(Default)]
    struct GuardMockState {
        default_alias: String,
        locked: bool,
        stall_open_session: bool,
        reject_service_get_all: bool,
        drop_on_read_alias: bool,
        warmed_senders: std::collections::HashSet<String>,
        active_sessions: std::collections::HashMap<String, String>,
        opened_sessions: usize,
        closed_sessions: usize,
        next_session_id: usize,
        collection_locked_gets: usize,
        violations: Vec<String>,
    }

    impl GuardMockState {
        fn has_session(&self, sender: &str) -> bool {
            self.active_sessions.values().any(|owner| owner == sender)
        }
    }

    fn spawn_guard_mock_server(
        conn: zbus::Connection,
        state: Arc<Mutex<GuardMockState>>,
        stall_release: Arc<tokio::sync::Notify>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            use std::future::poll_fn;
            use zbus::export::futures_core::Stream;
            let mut stream = std::pin::pin!(zbus::MessageStream::from(&conn));
            while let Some(Ok(msg)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                if msg.message_type() != zbus::message::Type::MethodCall {
                    continue;
                }
                let err_name: zbus::names::ErrorName<'static> =
                    zbus::names::ErrorName::from_static_str("org.freedesktop.DBus.Error.Failed")
                        .expect("error name");
                let header = msg.header();
                let sender = header
                    .sender()
                    .map(|s| s.as_str().to_owned())
                    .unwrap_or_default();
                let path = header
                    .path()
                    .map(|p| p.as_str().to_owned())
                    .unwrap_or_default();
                let iface = header
                    .interface()
                    .map(|i| i.as_str().to_owned())
                    .unwrap_or_default();
                let member = header
                    .member()
                    .map(|m| m.as_str().to_owned())
                    .unwrap_or_default();

                match (path.as_str(), iface.as_str(), member.as_str()) {
                    ("/org/freedesktop/secrets", "org.freedesktop.DBus.Properties", "GetAll") => {
                        let iface_arg: String = match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                        let reject = {
                            let mut guard = state.lock().expect("mock lock");
                            if iface_arg == "org.freedesktop.Secret.Service" {
                                guard.warmed_senders.insert(sender);
                            }
                            guard.reject_service_get_all
                        };
                        if reject {
                            let unknown: zbus::names::ErrorName<'static> =
                                zbus::names::ErrorName::from_static_str(
                                    "org.freedesktop.DBus.Error.UnknownMethod",
                                )
                                .expect("unknown method error name");
                            let _ = conn
                                .reply_error(&header, unknown, &"GetAll unsupported")
                                .await;
                        } else {
                            let props = std::collections::HashMap::<
                                String,
                                zbus::zvariant::OwnedValue,
                            >::new();
                            let _ = conn.reply(&header, &(props,)).await;
                        }
                    }
                    (
                        "/org/freedesktop/secrets",
                        "org.freedesktop.Secret.Service",
                        "OpenSession",
                    ) => {
                        let stall = state.lock().expect("mock lock").stall_open_session;
                        if stall {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(5),
                                stall_release.notified(),
                            )
                            .await;
                            continue;
                        }
                        let outcome: Result<String, String> = {
                            let mut guard = state.lock().expect("mock lock");
                            if !guard.warmed_senders.contains(&sender) {
                                let v = format!(
                                    "OpenSession before Service GetAll barrier from {sender}"
                                );
                                guard.violations.push(v.clone());
                                Err(v)
                            } else {
                                guard.next_session_id += 1;
                                let sp = format!(
                                    "/org/freedesktop/secrets/session/s{}",
                                    guard.next_session_id
                                );
                                guard.active_sessions.insert(sp.clone(), sender);
                                guard.opened_sessions += 1;
                                Ok(sp)
                            }
                        };
                        match outcome {
                            Ok(sp) => {
                                let op = zbus::zvariant::OwnedObjectPath::try_from(sp)
                                    .expect("session path");
                                let _ = conn
                                    .reply(&header, &(zbus::zvariant::Value::from(""), op))
                                    .await;
                            }
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e).await;
                            }
                        }
                    }
                    ("/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "ReadAlias") => {
                        if state.lock().expect("mock lock").drop_on_read_alias {
                            let _ = conn.close().await;
                            return;
                        }
                        let alias: String = match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                        let outcome: Result<String, String> = {
                            let mut guard = state.lock().expect("mock lock");
                            if !guard.has_session(&sender) {
                                let v = format!("ReadAlias without OpenSession from {sender}");
                                guard.violations.push(v.clone());
                                Err(v)
                            } else if alias == "default" {
                                Ok(guard.default_alias.clone())
                            } else {
                                Ok("/".to_owned())
                            }
                        };
                        match outcome {
                            Ok(target) => {
                                let op = zbus::zvariant::OwnedObjectPath::try_from(target)
                                    .expect("alias path");
                                let _ = conn.reply(&header, &(op,)).await;
                            }
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e).await;
                            }
                        }
                    }
                    (
                        "/org/freedesktop/secrets/collection/login",
                        "org.freedesktop.DBus.Properties",
                        "Get",
                    ) => {
                        let (iface_arg, prop): (String, String) = match msg.body().deserialize() {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e.to_string()).await;
                                continue;
                            }
                        };
                        let outcome: Result<bool, String> = {
                            let mut guard = state.lock().expect("mock lock");
                            if !guard.has_session(&sender) {
                                let v = format!(
                                    "Collection.Properties.Get without OpenSession from {sender}"
                                );
                                guard.violations.push(v.clone());
                                Err(v)
                            } else if iface_arg == "org.freedesktop.Secret.Collection"
                                && prop == "Locked"
                            {
                                guard.collection_locked_gets += 1;
                                Ok(guard.locked)
                            } else {
                                Err(format!("unknown property {iface_arg}.{prop}"))
                            }
                        };
                        match outcome {
                            Ok(locked) => {
                                let _ = conn
                                    .reply(&header, &(zbus::zvariant::Value::from(locked),))
                                    .await;
                            }
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e).await;
                            }
                        }
                    }
                    (p, "org.freedesktop.Secret.Session", "Close")
                        if p.starts_with("/org/freedesktop/secrets/session/") =>
                    {
                        let outcome: Result<(), String> = {
                            let mut guard = state.lock().expect("mock lock");
                            if guard.active_sessions.get(p) != Some(&sender) {
                                let v = format!("Session.Close wrong sender {sender} for {p}");
                                guard.violations.push(v.clone());
                                Err(v)
                            } else {
                                guard.active_sessions.remove(p);
                                guard.closed_sessions += 1;
                                Ok(())
                            }
                        };
                        match outcome {
                            Ok(()) => {
                                let _ = conn.reply(&header, &()).await;
                            }
                            Err(e) => {
                                let _ = conn.reply_error(&header, err_name, &e).await;
                            }
                        }
                    }
                    _ => {
                        let _ = conn
                            .reply_error(
                                &header,
                                err_name,
                                &format!("unhandled {path} {iface}.{member}"),
                            )
                            .await;
                    }
                }
            }
        })
    }

    #[test]
    fn passive_collection_guard_enforces_session_protocol_and_handles_all_states() {
        use std::os::unix::fs::PermissionsExt;

        let service_dir = tempfile::tempdir().expect("servicedir");
        let canary_marker = service_dir.path().join("activated.marker");
        let canary_script = service_dir.path().join("activate-canary.sh");
        std::fs::write(
            &canary_script,
            format!("#!/bin/sh\ntouch '{}'\n", canary_marker.display()),
        )
        .expect("write canary");
        std::fs::set_permissions(&canary_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod canary");
        std::fs::write(
            service_dir.path().join("org.freedesktop.secrets.service"),
            format!(
                "[D-BUS Service]\nName=org.freedesktop.secrets\nExec={}\n",
                canary_script.display()
            ),
        )
        .expect("write service file");

        let bus = TestPrivateBus::start(service_dir.path());

        let cancel = SecretStoreCancellation::new();
        let empty = passive_default_collection_guard_at("", &cancel)
            .expect_err("empty address must be unavailable");
        assert_eq!(empty.status, SecretStoreStatus::Unavailable);

        let absent = passive_default_collection_guard_at(&bus.address, &cancel)
            .expect_err("absent service must be unavailable");
        assert_eq!(absent.status, SecretStoreStatus::Unavailable);
        thread::sleep(Duration::from_millis(100));
        assert!(
            !canary_marker.exists(),
            "passive guard must never activate org.freedesktop.secrets"
        );

        let pre_cancelled = SecretStoreCancellation::new();
        pre_cancelled.cancel();
        let cancelled = passive_default_collection_guard_at(&bus.address, &pre_cancelled)
            .expect_err("pre-cancelled guard must return Cancelled");
        assert_eq!(cancelled.status, SecretStoreStatus::Cancelled);

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test runtime");

        let state = Arc::new(Mutex::new(GuardMockState {
            default_alias: "/org/freedesktop/secrets/collection/login".to_owned(),
            locked: false,
            ..GuardMockState::default()
        }));

        let stall_release = Arc::new(tokio::sync::Notify::new());
        let (server_conn, server_task) = rt.block_on(async {
            let conn = zbus::connection::Builder::address(bus.address.as_str())
                .expect("builder")
                .name("org.freedesktop.secrets")
                .expect("name")
                .build()
                .await
                .expect("connect");
            let task = spawn_guard_mock_server(
                conn.clone(),
                Arc::clone(&state),
                Arc::clone(&stall_release),
            );
            (conn, task)
        });

        assert!(passive_default_collection_guard_at(&bus.address, &cancel).is_ok());
        {
            let guard = state.lock().expect("mock lock");
            assert!(guard.violations.is_empty(), "{:?}", guard.violations);
            assert_eq!(guard.opened_sessions, 1);
            assert_eq!(guard.closed_sessions, 1);
            assert!(guard.active_sessions.is_empty());
            assert_eq!(guard.collection_locked_gets, 1);
        }

        rt.block_on(async {
            assert!(passive_default_collection_guard_at(&bus.address, &cancel).is_ok());
        });
        {
            let guard = state.lock().expect("mock lock");
            assert!(guard.violations.is_empty(), "{:?}", guard.violations);
            assert_eq!(guard.opened_sessions, 2);
            assert_eq!(guard.closed_sessions, 2);
            assert!(guard.active_sessions.is_empty());
        }

        state.lock().expect("mock lock").locked = true;
        let locked_err = passive_default_collection_guard_at(&bus.address, &cancel)
            .expect_err("locked collection must fail guard");
        assert_eq!(locked_err.status, SecretStoreStatus::DeniedOrLocked);
        assert_eq!(locked_err.error_category, SecretStoreErrorCategory::Locked);
        assert_eq!(
            locked_err.default_collection_state,
            SecretStoreCollectionState::Locked
        );
        {
            let guard = state.lock().expect("mock lock");
            assert!(guard.violations.is_empty(), "{:?}", guard.violations);
            assert_eq!(guard.opened_sessions, 3);
            assert_eq!(guard.closed_sessions, 3);
            assert!(guard.active_sessions.is_empty());
        }

        let gets_before_missing = {
            let mut guard = state.lock().expect("mock lock");
            guard.locked = false;
            guard.default_alias = "/".to_owned();
            guard.collection_locked_gets
        };
        let missing_err = passive_default_collection_guard_at(&bus.address, &cancel)
            .expect_err("missing default alias must fail guard");
        assert_eq!(missing_err.status, SecretStoreStatus::DeniedOrLocked);
        assert_eq!(missing_err.error_category, SecretStoreErrorCategory::Locked);
        assert_eq!(
            missing_err.default_collection_state,
            SecretStoreCollectionState::Missing
        );
        {
            let guard = state.lock().expect("mock lock");
            assert!(guard.violations.is_empty(), "{:?}", guard.violations);
            assert_eq!(guard.opened_sessions, 4);
            assert_eq!(guard.closed_sessions, 4);
            assert!(guard.active_sessions.is_empty());
            assert_eq!(guard.collection_locked_gets, gets_before_missing);
        }

        {
            let mut guard = state.lock().expect("mock lock");
            guard.default_alias = "/org/freedesktop/secrets/collection/login".to_owned();
            guard.stall_open_session = true;
        }
        let inflight_cancel = Arc::new(SecretStoreCancellation::new());
        let cancel_trigger = Arc::clone(&inflight_cancel);
        let killer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            cancel_trigger.cancel();
        });
        let started = Instant::now();
        let cancelled_inflight =
            passive_default_collection_guard_at(&bus.address, &inflight_cancel)
                .expect_err("stalled guard must cancel cleanly");
        killer.join().expect("join cancel thread");
        assert_eq!(cancelled_inflight.status, SecretStoreStatus::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(1));

        state.lock().expect("mock lock").stall_open_session = false;
        stall_release.notify_waiters();

        {
            let mut guard = state.lock().expect("mock lock");
            guard.default_alias = "/org/freedesktop/secrets/collection/login".to_owned();
            guard.locked = false;
            guard.reject_service_get_all = true;
        }
        assert!(passive_default_collection_guard_at(&bus.address, &cancel).is_ok());
        {
            let mut guard = state.lock().expect("mock lock");
            assert!(guard.violations.is_empty(), "{:?}", guard.violations);
            assert_eq!(guard.opened_sessions, 5);
            assert_eq!(guard.closed_sessions, 5);
            assert!(guard.active_sessions.is_empty());
            guard.reject_service_get_all = false;
        }

        rt.block_on(async {
            let rogue = zbus::connection::Builder::address(bus.address.as_str())
                .expect("builder")
                .build()
                .await
                .expect("rogue connect");
            let err = dbus_call_no_autostart::<_, zbus::zvariant::OwnedValue>(
                &rogue,
                SECRET_SERVICE_NAME,
                "/org/freedesktop/secrets/collection/login",
                DBUS_PROPERTIES_INTERFACE,
                "Get",
                &(SECRET_COLLECTION_INTERFACE, "Locked"),
            )
            .await;
            assert!(err.is_err());
            let _ = rogue.close().await;
        });
        assert!(
            !state.lock().expect("mock lock").violations.is_empty(),
            "strict mock must catch Properties.Get before OpenSession"
        );

        state.lock().expect("mock lock").drop_on_read_alias = true;
        let mid_drop = passive_default_collection_guard_at(&bus.address, &cancel)
            .expect_err("mid-call disconnect must fail guard");
        assert_eq!(mid_drop.status, SecretStoreStatus::Unavailable);
        assert_eq!(
            mid_drop.error_category,
            SecretStoreErrorCategory::ProviderUnavailable
        );

        server_task.abort();
        rt.block_on(async {
            let _ = server_conn.close().await;
        });

        let hung_dir = tempfile::tempdir().expect("hung bus tempdir");
        let hung_sock = hung_dir.path().join("hung-bus");
        let listener = std::os::unix::net::UnixListener::bind(&hung_sock).expect("bind hung sock");
        let acceptor = thread::spawn(move || {
            if let Ok((_stream, _)) = listener.accept() {
                thread::sleep(Duration::from_secs(3));
            }
        });
        let hung_addr = format!("unix:path={}", hung_sock.display());
        let hung_err = passive_default_collection_guard_at(&hung_addr, &cancel)
            .expect_err("hung bus socket must time out as unavailable");
        assert_eq!(hung_err.status, SecretStoreStatus::Unavailable);
        assert_eq!(
            hung_err.error_category,
            SecretStoreErrorCategory::ProviderUnavailable
        );
        let _ = acceptor.join();
    }
}
