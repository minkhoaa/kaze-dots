#![deny(clippy::unwrap_used)]

pub mod encrypted_file_store;
pub mod secret_store;
pub mod secure_buffer;
pub mod storage_key_provider;

mod libsecret_backend;
mod native;

pub use encrypted_file_store::{
    read_encrypted_file, write_encrypted_file, EncryptedReadResult, EncryptedReadStatus,
    EncryptionContext, ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305, ENCRYPTED_FILE_FORMAT_VERSION,
    ENCRYPTED_FILE_HEADER_SIZE, ENCRYPTED_FILE_MAGIC, ENCRYPTED_FILE_NONCE_SIZE,
    ENCRYPTED_FILE_TAG_SIZE,
};
pub use secret_store::{
    is_valid_secret_id, secret_store_attributes, EncryptedFileSecretBackend,
    FallbackSecretStoreBackend, SecretId, SecretStore, SecretStoreAttributes, SecretStoreBackend,
    SecretStoreBackendResult, SecretStoreCancellation, SecretStoreCollectionState,
    SecretStoreErrorCategory, SecretStoreOperation, SecretStorePollSource, SecretStoreStatus,
    SecretToolBackend, SECRET_STORE_SCHEMA_NAME,
};
pub use secure_buffer::{
    constant_time_eq, fill_random, initialize_security_primitives, security_primitives_ready,
    SecureBuffer, SecureKey,
};
pub use storage_key_provider::{
    derive_subkey, lookup_master_key_sync, validate_key_file, write_key_file, StorageKeyProvider,
    StorageKeyPurpose, StorageKeySource, StorageKeyState,
};
