use super::*;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

#[derive(serde::Deserialize)]
struct Manifest {
    entries: Vec<Record>,
}

#[derive(serde::Deserialize)]
struct Record {
    id: String,
    mime_types: Vec<String>,
    data_mime_type: String,
    byte_size: usize,
    #[serde(default)]
    captured_at_ms: u64,
    #[serde(default)]
    pinned: bool,
}

fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut data)?;
    if data.is_empty() || data.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

pub(super) fn migrate(path: &Path, legacy: &Path, key: &SecureKey) -> io::Result<()> {
    let raw = read(legacy, MAX_CLIPBOARD_PERSIST_BYTES)?;
    let mut payloads = Vec::new();
    let mut entries: Vec<ClipboardEntry> =
        if raw.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
            serde_json::from_slice(&raw)?
        } else {
            let manifest: Manifest = serde_json::from_slice(&raw)?;
            let dir = legacy.with_file_name("entries");
            if !manifest.entries.is_empty() && !dir.symlink_metadata()?.is_dir() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut ids = std::collections::HashSet::new();
            let mut total = 0usize;
            let mut entries = Vec::new();
            for item in manifest.entries {
                total = total.saturating_add(item.byte_size);
                if total > MAX_CLIPBOARD_PERSIST_BYTES
                    || item.byte_size > 32 * 1024 * 1024
                    || !(1..=128).contains(&item.id.len())
                    || !item
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || !ids.insert(item.id.clone())
                {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let file = dir.join(format!("{}.bin", item.id));
                let data = read(&file, item.byte_size)?;
                if data.len() != item.byte_size {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                entries.push(ClipboardEntry {
                    mime_type: item.data_mime_type,
                    mime_types: item.mime_types,
                    data: data.into(),
                    pinned: item.pinned,
                    captured_at: UNIX_EPOCH
                        .checked_add(Duration::from_millis(item.captured_at_ms))
                        .ok_or(io::ErrorKind::InvalidData)?,
                });
                payloads.push(file);
            }
            entries
        };
    if !entries.iter().all(ClipboardEntry::valid_for_history) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    entries.sort_by_key(|entry| !entry.pinned);
    let data = zeroize::Zeroizing::new(serde_json::to_vec(&entries)?);
    let context = EncryptedClipboardPersistence::context();
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let stage = path.with_extension(format!("migration-{}", std::process::id()));
    if data.len() > MAX_CLIPBOARD_PERSIST_BYTES
        || stage.try_exists()?
        || stage.is_symlink()
        || !write_encrypted_file(&stage, &data, key, &context)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let result = fs::hard_link(&stage, path);
    fs::remove_file(stage)?;
    result?;
    File::open(parent)?.sync_all()?;
    let check = read_encrypted_file(path, key, &context, MAX_CLIPBOARD_PERSIST_BYTES);
    if !check.succeeded() || check.plaintext != data {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for file in payloads {
        fs::remove_file(file)?;
    }
    fs::remove_file(legacy)
}
