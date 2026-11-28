use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use kaze_core::theme::write_atomic_bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::hook::Hook;

pub(crate) const MAX_TEMPLATE_BYTES: u64 = 512 * 1024;
const MAX_JOURNAL_BYTES: u64 = 4 * MAX_TEMPLATE_BYTES + 64 * 1024;

pub(crate) fn read_text(path: &Path) -> Result<String, String> {
    let snapshot = Snapshot::read(path, MAX_TEMPLATE_BYTES)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    String::from_utf8(snapshot.contents).map_err(|err| format!("{}: {err}", path.display()))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct Snapshot {
    contents: Vec<u8>,
    pub(crate) mode: u32,
}

impl Snapshot {
    fn read(path: &Path, limit: u64) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > limit {
            return Err(io::Error::other(
                "expected a regular file within the size limit",
            ));
        }
        let mode = metadata.permissions().mode() & 0o777;
        let mut contents = Vec::new();
        file.take(limit + 1).read_to_end(&mut contents)?;
        if contents.len() as u64 > limit {
            return Err(io::Error::other("file exceeds size limit"));
        }
        Ok(Self { contents, mode })
    }

    pub(crate) fn read_output(path: &Path) -> Result<Option<Self>, String> {
        match Self::read(path, MAX_TEMPLATE_BYTES) {
            Ok(output) => Ok(Some(output)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("{}: {err}", path.display())),
        }
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        digest(&self.contents)
    }

    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        write_atomic_bytes(path, &self.contents, Some(self.mode))
    }
}

pub(crate) fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct AppliedTemplate {
    pub(crate) path: PathBuf,
    pub(crate) allow_outside: bool,
    pub(crate) original: Option<Snapshot>,
    pub(crate) generated: Option<[u8; 32]>,
    pub(crate) pending: Option<[u8; 32]>,
    pub(crate) mode: String,
    pub(crate) theme: String,
    pub(crate) directory: PathBuf,
    pub(crate) undo_hook: Option<Hook>,
}

impl AppliedTemplate {
    pub(crate) fn read(path: &Path) -> Result<Option<Self>, String> {
        match Snapshot::read(path, MAX_JOURNAL_BYTES) {
            Ok(data) => serde_json::from_slice(&data.contents)
                .map(Some)
                .map_err(|err| format!("{}: {err}", path.display())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("{}: {err}", path.display())),
        }
    }

    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|err| err.to_string())?;
        write_atomic_bytes(path, &data, Some(0o600))
    }

    pub(crate) fn current_is_generated(&self, current: Option<[u8; 32]>) -> bool {
        current.is_some() && (current == self.generated || current == self.pending)
    }

    pub(crate) fn current_is_original(&self, current: Option<[u8; 32]>) -> bool {
        current == self.original.as_ref().map(Snapshot::digest)
    }
}

/// Resolve symlinks even for a destination whose last components do not exist yet.
pub(crate) fn resolve_existing_prefix(path: &Path) -> io::Result<PathBuf> {
    let mut current = path;
    let mut missing = Vec::<OsString>::new();
    loop {
        match current.canonicalize() {
            Ok(mut base) => {
                for name in missing.iter().rev() {
                    base.push(name);
                }
                return Ok(base);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // A dangling symlink is an existing component and cannot be
                // treated as the ordinary output directory we intend to create.
                if fs::symlink_metadata(current)
                    .is_ok_and(|metadata| metadata.file_type().is_symlink())
                {
                    return Err(err);
                }
                let name = current
                    .file_name()
                    .ok_or_else(|| io::Error::other("no existing root"))?;
                missing.push(name.to_os_string());
                current = current
                    .parent()
                    .ok_or_else(|| io::Error::other("no parent directory"))?;
            }
            Err(err) => return Err(err),
        }
    }
}

pub(crate) fn validate_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path
            .components()
            .any(|component| component == Component::ParentDir)
    {
        return Err(format!("invalid output path {}", path.display()));
    }
    Ok(())
}

pub(crate) fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}
