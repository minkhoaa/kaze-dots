use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::ptr::{null, null_mut, NonNull};
use std::sync::{Arc, LazyLock};

use crate::native::{native_api, Library};
use crate::secret_store::{
    SecretStoreAttributes, SecretStoreBackend, SecretStoreBackendResult, SecretStoreCancellation,
    SecretStoreCollectionState, SecretStoreErrorCategory, SecretStoreStatus,
    SECRET_STORE_SCHEMA_NAME,
};
use crate::secure_buffer::SecureBuffer;

type Handle = *mut c_void;
type Destroy<T> = unsafe extern "C" fn(*mut T);
type ErrorOut = *mut *mut GError;
type Hash = unsafe extern "C" fn(*const c_void) -> c_uint;
type Equal = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;

const OPEN_SESSION: c_int = 1 << 1;
const LOAD_COLLECTIONS: c_int = 1 << 2;
const SEARCH_ALL: c_int = 1 << 1;
const SEARCH_UNLOCK: c_int = 1 << 2;
const DEFAULT_COLLECTION: &CStr = c"default";
const IO_PERMISSION_DENIED: c_int = 14;
const IO_CANCELLED: c_int = 19;
const DBUS_SERVICE_UNKNOWN: c_int = 2;
const DBUS_NAME_HAS_NO_OWNER: c_int = 3;
const DBUS_ACCESS_DENIED: c_int = 9;
const DBUS_SPAWN_SERVICE_NOT_FOUND: c_int = 31;
const SECRET_IS_LOCKED: c_int = 2;

#[repr(C)]
struct GError {
    domain: c_uint,
    code: c_int,
    message: *mut c_char,
}

#[repr(C)]
struct GList {
    data: Handle,
    next: *mut Self,
    prev: *mut Self,
}

native_api!(Api {
    g_cancellable_new: unsafe extern "C" fn() -> Handle,
    g_cancellable_cancel: unsafe extern "C" fn(Handle),
    g_object_unref: Destroy<c_void>,
    g_error_free: Destroy<GError>,
    g_free: Destroy<c_void>,
    g_list_prepend: unsafe extern "C" fn(*mut GList, Handle) -> *mut GList,
    g_list_free: Destroy<GList>,
    g_list_free_full: unsafe extern "C" fn(*mut GList, Destroy<c_void>),
    g_hash_table_new: unsafe extern "C" fn(Hash, Equal) -> Handle,
    g_hash_table_insert: unsafe extern "C" fn(Handle, *const c_void, *const c_void) -> c_int,
    g_hash_table_unref: Destroy<c_void>,
    g_str_hash: Hash,
    g_str_equal: Equal,
    g_io_error_quark: unsafe extern "C" fn() -> c_uint,
    g_dbus_error_quark: unsafe extern "C" fn() -> c_uint,
    g_dbus_error_get_remote_error: unsafe extern "C" fn(*const GError) -> *mut c_char,
    secret_error_get_quark: unsafe extern "C" fn() -> c_uint,
    secret_schema_new: unsafe extern "C" fn(*const c_char, c_int, ...) -> Handle,
    secret_schema_unref: Destroy<c_void>,
    secret_service_get_sync: unsafe extern "C" fn(c_int, Handle, ErrorOut) -> Handle,
    secret_service_search_sync: unsafe extern "C" fn(Handle, Handle, Handle, c_int, Handle, ErrorOut) -> *mut GList,
    secret_service_unlock_sync: unsafe extern "C" fn(Handle, *mut GList, Handle, *mut *mut GList, ErrorOut) -> c_int,
    secret_collection_for_alias_sync: unsafe extern "C" fn(Handle, *const c_char, c_int, Handle, ErrorOut) -> Handle,
    secret_collection_get_locked: unsafe extern "C" fn(Handle) -> c_int,
    secret_item_load_secret_sync: unsafe extern "C" fn(Handle, Handle, ErrorOut) -> c_int,
    secret_item_get_secret: unsafe extern "C" fn(Handle) -> Handle,
    secret_value_new: unsafe extern "C" fn(*const c_char, isize, *const c_char) -> Handle,
    secret_value_get: unsafe extern "C" fn(Handle, *mut usize) -> *const c_char,
    secret_value_unref: Destroy<c_void>,
    secret_password_storev_binary_sync: unsafe extern "C" fn(Handle, Handle, *const c_char, *const c_char, Handle, Handle, ErrorOut) -> c_int,
    secret_password_clearv_sync: unsafe extern "C" fn(Handle, Handle, Handle, ErrorOut) -> c_int,
});

struct Owned<T>(NonNull<T>, Destroy<T>);

impl<T> Owned<T> {
    fn new(raw: *mut T, destroy: Destroy<T>) -> Option<Self> {
        NonNull::new(raw).map(|raw| Self(raw, destroy))
    }

    fn ptr(&self) -> *mut T {
        self.0.as_ptr()
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        unsafe { (self.1)(self.ptr()) };
    }
}

struct Cancellable(Owned<c_void>);

unsafe impl Send for Cancellable {}
unsafe impl Sync for Cancellable {}

struct Items<'a> {
    api: &'a Api,
    head: *mut GList,
}

impl Drop for Items<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.g_list_free_full)(self.head, self.api.g_object_unref) };
    }
}

fn failure(
    status: SecretStoreStatus,
    category: SecretStoreErrorCategory,
) -> SecretStoreBackendResult {
    SecretStoreBackendResult {
        status,
        error_category: category,
        ..SecretStoreBackendResult::default()
    }
}

fn locked() -> SecretStoreBackendResult {
    failure(
        SecretStoreStatus::DeniedOrLocked,
        SecretStoreErrorCategory::Locked,
    )
}

fn protocol_error() -> SecretStoreBackendResult {
    failure(
        SecretStoreStatus::BackendError,
        SecretStoreErrorCategory::Protocol,
    )
}

impl Api {
    fn get() -> Option<&'static Self> {
        static API: LazyLock<Option<Api>> =
            LazyLock::new(|| Library::open(c"libsecret-1.so.0").and_then(Api::load));
        API.as_ref()
    }

    fn result_from_error(&self, error: &Owned<GError>) -> SecretStoreBackendResult {
        let error = unsafe { error.0.as_ref() };
        let io = unsafe { (self.g_io_error_quark)() };
        let dbus = unsafe { (self.g_dbus_error_quark)() };
        let secret = unsafe { (self.secret_error_get_quark)() };
        if error.domain == io && error.code == IO_CANCELLED {
            return SecretStoreBackendResult::cancelled();
        }
        let remote = Owned::new(
            unsafe { (self.g_dbus_error_get_remote_error)(error) }.cast(),
            self.g_free,
        );
        let remote_name = remote
            .as_ref()
            .map(|name| unsafe { CStr::from_ptr(name.ptr().cast()) });
        if (error.domain == secret && error.code == SECRET_IS_LOCKED)
            || remote_name == Some(c"org.freedesktop.Secret.Error.IsLocked")
        {
            return locked();
        }
        if (error.domain == io && error.code == IO_PERMISSION_DENIED)
            || (error.domain == dbus && error.code == DBUS_ACCESS_DENIED)
            || remote_name == Some(c"org.freedesktop.DBus.Error.AccessDenied")
        {
            return failure(
                SecretStoreStatus::DeniedOrLocked,
                SecretStoreErrorCategory::PermissionDenied,
            );
        }
        if (error.domain == dbus
            && matches!(
                error.code,
                DBUS_SERVICE_UNKNOWN | DBUS_NAME_HAS_NO_OWNER | DBUS_SPAWN_SERVICE_NOT_FOUND
            ))
            || remote_name.is_some_and(|name| {
                name == c"org.freedesktop.DBus.Error.ServiceUnknown"
                    || name == c"org.freedesktop.DBus.Error.NameHasNoOwner"
                    || name == c"org.freedesktop.DBus.Error.Spawn.ServiceNotFound"
            })
        {
            return SecretStoreBackendResult::unavailable();
        }
        if error.domain == secret {
            return protocol_error();
        }
        SecretStoreBackendResult::default()
    }

    fn service(
        &self,
        flags: c_int,
        cancel: Handle,
    ) -> Result<Owned<c_void>, SecretStoreBackendResult> {
        let mut error = null_mut();
        let service = unsafe { (self.secret_service_get_sync)(flags, cancel, &mut error) };
        let error = Owned::new(error, self.g_error_free);
        Owned::new(service, self.g_object_unref).ok_or_else(|| {
            error
                .as_ref()
                .map_or_else(SecretStoreBackendResult::default, |err| {
                    self.result_from_error(err)
                })
        })
    }

    fn default_collection(
        &self,
        service: Handle,
        cancel: Handle,
    ) -> Result<Option<Owned<c_void>>, SecretStoreBackendResult> {
        let mut error = null_mut();
        let collection = unsafe {
            (self.secret_collection_for_alias_sync)(
                service,
                DEFAULT_COLLECTION.as_ptr(),
                0,
                cancel,
                &mut error,
            )
        };
        if let Some(error) = Owned::new(error, self.g_error_free) {
            return Err(self.result_from_error(&error));
        }
        Ok(Owned::new(collection, self.g_object_unref))
    }

    fn inspect_default_collection(&self, cancel: Handle) -> SecretStoreCollectionState {
        let Ok(service) = self.service(OPEN_SESSION | LOAD_COLLECTIONS, cancel) else {
            return SecretStoreCollectionState::Unknown;
        };
        match self.default_collection(service.ptr(), cancel) {
            Ok(Some(collection)) => {
                if unsafe { (self.secret_collection_get_locked)(collection.ptr()) } != 0 {
                    SecretStoreCollectionState::Locked
                } else {
                    SecretStoreCollectionState::Unlocked
                }
            }
            Ok(None) => SecretStoreCollectionState::Missing,
            Err(_) => SecretStoreCollectionState::Unknown,
        }
    }

    fn with_collection_state(
        &self,
        mut result: SecretStoreBackendResult,
        cancel: Handle,
    ) -> SecretStoreBackendResult {
        result.default_collection_state = self.inspect_default_collection(cancel);
        result
    }

    fn unlock_default_collection(&self, cancel: Handle) -> Result<(), SecretStoreBackendResult> {
        let service = self.service(OPEN_SESSION | LOAD_COLLECTIONS, cancel)?;
        let collection = self
            .default_collection(service.ptr(), cancel)?
            .ok_or_else(locked)?;
        let mut unlocked = null_mut();
        let mut error = null_mut();
        let Some(objects) = Owned::new(
            unsafe { (self.g_list_prepend)(null_mut(), collection.ptr()) },
            self.g_list_free,
        ) else {
            return Err(SecretStoreBackendResult::default());
        };
        let count = unsafe {
            (self.secret_service_unlock_sync)(
                service.ptr(),
                objects.ptr(),
                cancel,
                &mut unlocked,
                &mut error,
            )
        };
        let _unlocked = Items {
            api: self,
            head: unlocked,
        };
        let error = Owned::new(error, self.g_error_free);
        match count {
            0 => Err(locked()),
            ..=-1 => Err(error
                .as_ref()
                .map_or_else(SecretStoreBackendResult::default, |err| {
                    self.result_from_error(err)
                })),
            _ => Ok(()),
        }
    }

    fn search(
        &self,
        service: Handle,
        schema: Handle,
        table: Handle,
        flags: c_int,
        cancel: Handle,
    ) -> Result<Items<'_>, SecretStoreBackendResult> {
        let mut error = null_mut();
        let head = unsafe {
            (self.secret_service_search_sync)(service, schema, table, flags, cancel, &mut error)
        };
        let items = Items { api: self, head };
        if let Some(error) = Owned::new(error, self.g_error_free) {
            return Err(self.result_from_error(&error));
        }
        Ok(items)
    }

    fn load_secret(
        &self,
        item: Handle,
        cancel: Handle,
    ) -> Result<Option<SecureBuffer>, SecretStoreBackendResult> {
        let mut error = null_mut();
        let loaded = unsafe { (self.secret_item_load_secret_sync)(item, cancel, &mut error) } != 0;
        let error = Owned::new(error, self.g_error_free);
        if !loaded {
            let result = error
                .as_ref()
                .map_or_else(protocol_error, |err| self.result_from_error(err));
            if result.error_category == SecretStoreErrorCategory::Locked {
                return Ok(None);
            }
            return Err(result);
        }
        let value = Owned::new(
            unsafe { (self.secret_item_get_secret)(item) },
            self.secret_value_unref,
        )
        .ok_or_else(protocol_error)?;
        let mut length = 0;
        let bytes = unsafe { (self.secret_value_get)(value.ptr(), &mut length) };
        if bytes.is_null() || length > isize::MAX as usize {
            return Err(protocol_error());
        }
        if length == 0 {
            return Ok(None);
        }
        Ok(Some(SecureBuffer::from_bytes(unsafe {
            std::slice::from_raw_parts(bytes.cast(), length)
        })))
    }

    fn first_unlocked(
        &self,
        items: &Items<'_>,
        cancel: Handle,
    ) -> Result<Option<SecureBuffer>, SecretStoreBackendResult> {
        let mut node = items.head;
        while let Some(entry) = unsafe { node.as_ref() } {
            if !entry.data.is_null() {
                if let Some(value) = self.load_secret(entry.data, cancel)? {
                    return Ok(Some(value));
                }
            }
            node = entry.next;
        }
        Ok(None)
    }

    fn with_attributes(
        &self,
        attrs: &SecretStoreAttributes,
        run: impl FnOnce(Handle, Handle) -> SecretStoreBackendResult,
    ) -> SecretStoreBackendResult {
        let Ok(values) = [
            attrs.application.as_str(),
            attrs.scope.as_str(),
            attrs.owner.as_str(),
            attrs.name.as_str(),
            attrs.version.as_str(),
        ]
        .map(CString::new)
        .into_iter()
        .collect::<Result<Vec<_>, _>>() else {
            return SecretStoreBackendResult::invalid_request();
        };
        let keys = [c"application", c"scope", c"owner", c"name", c"version"];
        let Ok(name) = CString::new(SECRET_STORE_SCHEMA_NAME) else {
            return SecretStoreBackendResult::invalid_request();
        };
        let Some(schema) = Owned::new(
            unsafe {
                (self.secret_schema_new)(
                    name.as_ptr(),
                    0,
                    keys[0].as_ptr(),
                    0,
                    keys[1].as_ptr(),
                    0,
                    keys[2].as_ptr(),
                    0,
                    keys[3].as_ptr(),
                    0,
                    keys[4].as_ptr(),
                    0,
                    null::<c_char>(),
                )
            },
            self.secret_schema_unref,
        ) else {
            return SecretStoreBackendResult::default();
        };
        let Some(table) = Owned::new(
            unsafe { (self.g_hash_table_new)(self.g_str_hash, self.g_str_equal) },
            self.g_hash_table_unref,
        ) else {
            return SecretStoreBackendResult::default();
        };
        for (key, value) in keys.into_iter().zip(&values) {
            unsafe {
                (self.g_hash_table_insert)(table.ptr(), key.as_ptr().cast(), value.as_ptr().cast())
            };
        }
        run(schema.ptr(), table.ptr())
    }

    fn lookup(&self, schema: Handle, table: Handle, cancel: Handle) -> SecretStoreBackendResult {
        let service = match self.service(OPEN_SESSION, cancel) {
            Ok(service) => service,
            Err(err) => return self.with_collection_state(err, cancel),
        };
        let items = match self.search(service.ptr(), schema, table, SEARCH_ALL, cancel) {
            Ok(items) => items,
            Err(err) => return self.with_collection_state(err, cancel),
        };
        match self.first_unlocked(&items, cancel) {
            Ok(Some(value)) => return SecretStoreBackendResult::success_with_value(value),
            Err(err) => return err,
            Ok(None) => {}
        }
        if items.head.is_null() {
            let collection = self.inspect_default_collection(cancel);
            if collection != SecretStoreCollectionState::Locked {
                return SecretStoreBackendResult {
                    default_collection_state: collection,
                    ..SecretStoreBackendResult::not_found()
                };
            }
            if let Err(err) = self.unlock_default_collection(cancel) {
                if err.status == SecretStoreStatus::Cancelled {
                    return err;
                }
                return self.with_collection_state(err, cancel);
            }
        }
        drop(items);
        let result = match self.search(
            service.ptr(),
            schema,
            table,
            SEARCH_ALL | SEARCH_UNLOCK,
            cancel,
        ) {
            Ok(items) => match self.first_unlocked(&items, cancel) {
                Ok(Some(value)) => return SecretStoreBackendResult::success_with_value(value),
                Err(err) => return err,
                Ok(None) if items.head.is_null() => SecretStoreBackendResult::not_found(),
                Ok(None) => locked(),
            },
            Err(err) if err.status == SecretStoreStatus::Cancelled => locked(),
            Err(err) => err,
        };
        self.with_collection_state(result, cancel)
    }
}

pub(crate) struct LibsecretBackend;

impl LibsecretBackend {
    fn with_cancellation(
        cancellation: &SecretStoreCancellation,
        run: impl FnOnce(&Api, Handle) -> SecretStoreBackendResult,
    ) -> SecretStoreBackendResult {
        if cancellation.cancelled() {
            return SecretStoreBackendResult::cancelled();
        }
        if let Err(err) = crate::secret_store::passive_default_collection_guard(cancellation) {
            return err;
        }
        let Some(api) = Api::get() else {
            return SecretStoreBackendResult::unavailable();
        };
        let Some(cancellable) =
            Owned::new(unsafe { (api.g_cancellable_new)() }, api.g_object_unref)
        else {
            return SecretStoreBackendResult::default();
        };
        let native = Arc::new(Cancellable(cancellable));
        let handle = native.0.ptr();
        let signal = Arc::clone(&native);
        cancellation.set_cancel_callback(move || {
            signal.cancel(api);
        });
        let result = run(api, handle);
        cancellation.clear_cancel_callback();
        result
    }
}

impl Cancellable {
    fn cancel(&self, api: &Api) {
        unsafe { (api.g_cancellable_cancel)(self.0.ptr()) };
    }
}

impl SecretStoreBackend for LibsecretBackend {
    fn probe(&self, cancellation: &SecretStoreCancellation) -> SecretStoreBackendResult {
        Self::with_cancellation(cancellation, |api, cancel| {
            match api.service(OPEN_SESSION, cancel) {
                Ok(_) => SecretStoreBackendResult::success(),
                Err(err) => err,
            }
        })
    }

    fn lookup(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        Self::with_cancellation(cancellation, |api, cancel| {
            api.with_attributes(attributes, |schema, table| {
                api.lookup(schema, table, cancel)
            })
        })
    }

    fn store(
        &self,
        attributes: &SecretStoreAttributes,
        value: &[u8],
        label: &str,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        if value.is_empty() || value.len() > isize::MAX as usize {
            return SecretStoreBackendResult::invalid_request();
        }
        let Ok(label) = CString::new(label) else {
            return SecretStoreBackendResult::invalid_request();
        };
        Self::with_cancellation(cancellation, |api, cancel| {
            api.with_attributes(attributes, |schema, table| {
                let Some(value) = Owned::new(
                    unsafe {
                        (api.secret_value_new)(
                            value.as_ptr().cast(),
                            value.len() as isize,
                            c"application/octet-stream".as_ptr(),
                        )
                    },
                    api.secret_value_unref,
                ) else {
                    return SecretStoreBackendResult::default();
                };
                let mut error = null_mut();
                let stored = unsafe {
                    (api.secret_password_storev_binary_sync)(
                        schema,
                        table,
                        DEFAULT_COLLECTION.as_ptr(),
                        label.as_ptr(),
                        value.ptr(),
                        cancel,
                        &mut error,
                    )
                } != 0;
                let error = Owned::new(error, api.g_error_free);
                if stored {
                    SecretStoreBackendResult::success()
                } else if let Some(error) = error {
                    api.with_collection_state(api.result_from_error(&error), cancel)
                } else {
                    SecretStoreBackendResult::cancelled()
                }
            })
        })
    }

    fn erase(
        &self,
        attributes: &SecretStoreAttributes,
        cancellation: &SecretStoreCancellation,
    ) -> SecretStoreBackendResult {
        Self::with_cancellation(cancellation, |api, cancel| {
            api.with_attributes(attributes, |schema, table| {
                let mut error = null_mut();
                let erased =
                    unsafe { (api.secret_password_clearv_sync)(schema, table, cancel, &mut error) }
                        != 0;
                let error = Owned::new(error, api.g_error_free);
                if erased {
                    SecretStoreBackendResult::success()
                } else if let Some(error) = error {
                    api.result_from_error(&error)
                } else {
                    SecretStoreBackendResult::not_found()
                }
            })
        })
    }
}
