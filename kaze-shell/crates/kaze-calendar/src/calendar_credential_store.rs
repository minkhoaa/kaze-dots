use crate::sync_failure::SyncFailure;
use kaze_security::{
    EncryptedFileSecretBackend, SecretId, SecretStore, SecretStoreOperation, SecretStoreStatus,
    SecureBuffer, SecureKey,
};
use std::{
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    Password,
    RefreshToken,
}

impl CredentialKind {
    pub fn id(self, account: &str) -> SecretId {
        SecretId {
            scope: "calendar".into(),
            owner: account.into(),
            name: match self {
                Self::Password => "password",
                Self::RefreshToken => "refresh-token",
            }
            .into(),
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Password => "Kaze Shell calendar password",
            Self::RefreshToken => "Kaze Shell calendar refresh token",
        }
    }
}

#[derive(Clone)]
pub struct CalendarCredentialStore(Arc<SecretStore>);

impl CalendarCredentialStore {
    pub fn new(store: Arc<SecretStore>) -> Self {
        Self(store)
    }
    pub fn encrypted(path: PathBuf, key: SecureKey) -> Self {
        Self(Arc::new(SecretStore::with_backend(Box::new(
            EncryptedFileSecretBackend::new(path, key),
        ))))
    }
    pub fn secret_store(&self) -> &Arc<SecretStore> {
        &self.0
    }

    pub fn lookup(
        &self,
        kind: CredentialKind,
        account: &str,
        cb: impl FnOnce(Result<SecureBuffer, SyncFailure>) + Send + 'static,
    ) -> SecretStoreOperation {
        self.0.lookup(&kind.id(account), move |status, secret| {
            cb(to_result(status).and_then(|()| {
                if secret.is_empty() {
                    Err(SyncFailure::Credentials)
                } else {
                    Ok(secret)
                }
            }))
        })
    }
    pub fn store(
        &self,
        kind: CredentialKind,
        account: &str,
        secret: SecureBuffer,
        cb: impl FnOnce(Result<(), SyncFailure>) + Send + 'static,
    ) -> SecretStoreOperation {
        self.0
            .store(&kind.id(account), secret, kind.label(), move |status| {
                cb(to_result(status))
            })
    }
    pub fn erase(
        &self,
        kind: CredentialKind,
        account: &str,
        cb: impl FnOnce(Result<(), SyncFailure>) + Send + 'static,
    ) -> SecretStoreOperation {
        self.0.erase(&kind.id(account), move |status| {
            cb(if status == SecretStoreStatus::NotFound {
                Ok(())
            } else {
                to_result(status)
            })
        })
    }
}

fn to_result(status: SecretStoreStatus) -> Result<(), SyncFailure> {
    match status {
        SecretStoreStatus::Success => Ok(()),
        SecretStoreStatus::NotFound => Err(SyncFailure::Credentials),
        SecretStoreStatus::Cancelled => Err(SyncFailure::Cancelled),
        SecretStoreStatus::DeniedOrLocked => Err(SyncFailure::CredentialsLocked),
        SecretStoreStatus::Unavailable | SecretStoreStatus::BackendError => {
            Err(SyncFailure::Credentials)
        }
    }
}

pub fn read_credential_file(path: &Path) -> io::Result<SecureBuffer> {
    const MAX: usize = 64 * 1024;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "credential path is not a regular file",
        ));
    }
    if meta.len() == 0 || meta.len() > MAX as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "credential file has invalid size",
        ));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "credential file is not private",
        ));
    }
    let count = meta.len() as usize;
    let mut data = SecureBuffer::new(count);
    let mut file = file.take(count as u64);
    file.read_exact(data.bytes_mut())?;
    let bytes = &data.bytes()[..count];
    let mut end = bytes.len();
    if bytes.last() == Some(&b'\n') {
        end -= 1;
        if end > 0 && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    if end == 0 || bytes[..end].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty credential file",
        ));
    }
    Ok(SecureBuffer::from_bytes(&bytes[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn credential_file_checks_descriptor_metadata_and_contents() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let valid_path = directory.path().join("valid");
        std::fs::write(&valid_path, b"secret\r\n").expect("write credential");
        std::fs::set_permissions(&valid_path, std::fs::Permissions::from_mode(0o600))
            .expect("set private mode");
        let valid = read_credential_file(&valid_path).expect("read credential");
        assert_eq!(valid.bytes(), b"secret");

        let empty_path = directory.path().join("empty");
        std::fs::write(&empty_path, b"").expect("write empty credential");
        std::fs::set_permissions(&empty_path, std::fs::Permissions::from_mode(0o600))
            .expect("set private mode");
        assert_eq!(
            read_credential_file(&empty_path)
                .expect_err("empty file must fail")
                .kind(),
            io::ErrorKind::InvalidData
        );

        let open_path = directory.path().join("open");
        std::fs::write(&open_path, b"secret").expect("write open credential");
        std::fs::set_permissions(&open_path, std::fs::Permissions::from_mode(0o644))
            .expect("set exposed mode");
        assert_eq!(
            read_credential_file(&open_path)
                .expect_err("readable mode must fail")
                .kind(),
            io::ErrorKind::PermissionDenied
        );

        let large_path = directory.path().join("large");
        std::fs::write(&large_path, vec![b'x'; 64 * 1024 + 1]).expect("write oversized credential");
        std::fs::set_permissions(&large_path, std::fs::Permissions::from_mode(0o600))
            .expect("set private mode");
        assert_eq!(
            read_credential_file(&large_path)
                .expect_err("oversized file must fail")
                .kind(),
            io::ErrorKind::InvalidData
        );

        assert!(read_credential_file(directory.path()).is_err());
        let symlink_path = directory.path().join("symlink");
        std::os::unix::fs::symlink(&valid_path, &symlink_path).expect("create credential symlink");
        assert!(read_credential_file(&symlink_path).is_err());

        let nul_path = directory.path().join("nul");
        std::fs::write(&nul_path, b"a\0b").expect("write nul credential");
        std::fs::set_permissions(&nul_path, std::fs::Permissions::from_mode(0o600))
            .expect("set private mode");
        assert_eq!(
            read_credential_file(&nul_path)
                .expect_err("NUL must fail")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
