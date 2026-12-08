use crate::{
    notification_image::NotificationImageData,
    notifications::{HistoryEntry, MAX_HISTORY_ENTRIES},
};
use kaze_security::{
    read_encrypted_file, write_encrypted_file, EncryptedReadStatus, EncryptionContext, SecureKey,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistorySnapshot {
    #[serde(default = "legacy_version")]
    version: u8,
    #[serde(default = "first_id")]
    pub next_id: u32,
    #[serde(default)]
    pub change_serial: u64,
    pub entries: VecDeque<HistoryEntry>,
}

fn legacy_version() -> u8 {
    2
}
fn first_id() -> u32 {
    1
}

impl Default for HistorySnapshot {
    fn default() -> Self {
        Self {
            version: 3,
            next_id: 1,
            change_serial: 0,
            entries: VecDeque::new(),
        }
    }
}

fn context() -> EncryptionContext {
    EncryptionContext {
        purpose: "notification-history-v1".into(),
        object_id: "history".into(),
    }
}
fn image_context(name: &str) -> EncryptionContext {
    EncryptionContext {
        purpose: "notification-image-v1".into(),
        object_id: name.into(),
    }
}

pub struct HistoryStore(PathBuf);

impl HistoryStore {
    pub fn new(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        if path.extension().is_none_or(|ext| ext != "enc") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected encrypted history path",
            ));
        }
        Ok(Self(path))
    }

    fn assets(&self) -> PathBuf {
        self.0.with_file_name("notification_history_assets")
    }

    pub fn load(&self, key: &SecureKey) -> io::Result<HistorySnapshot> {
        let data = read_encrypted_file(&self.0, key, &context(), MAX_BYTES);
        let legacy_path = self.0.with_extension("json");
        let is_legacy = data.status == EncryptedReadStatus::NotFound;
        let content = if is_legacy {
            match read_legacy(&legacy_path) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    return Ok(HistorySnapshot::default())
                }
                Err(err) => return Err(err),
            }
        } else if data.succeeded() {
            data.plaintext
        } else {
            return Err(io::Error::other(format!(
                "history read failed: {:?}",
                data.status
            )));
        };
        let mut snapshot: HistorySnapshot = serde_json::from_slice(&content)?;
        if !(if is_legacy {
            matches!(snapshot.version, 1 | 2)
        } else {
            snapshot.version == 3
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported history version",
            ));
        }
        while snapshot.entries.len() > MAX_HISTORY_ENTRIES {
            snapshot.entries.pop_front();
        }
        for entry in &mut snapshot.entries {
            let image = entry.notification.data.image_data.take();
            if let Some(mut image) = image {
                entry.notification.data.image_data = image.image_file.take().and_then(|name| {
                    let mut bytes = if is_legacy {
                        if !valid_legacy_asset(&name) {
                            return None;
                        }
                        read_legacy(&self.assets().join(&name)).ok()?
                    } else {
                        if !valid_asset(&name) {
                            return None;
                        }
                        let blob = read_encrypted_file(
                            &self.assets().join(&name),
                            key,
                            &image_context(&name),
                            MAX_BYTES,
                        );
                        if !blob.succeeded() {
                            return None;
                        }
                        blob.plaintext
                    };
                    if name.ends_with(".webp") || name.ends_with(".webp.enc") {
                        return NotificationImageData::decode(&bytes, 96);
                    }
                    image.data = std::mem::take(&mut bytes);
                    image.shrink(96).then_some(image)
                });
            }
            entry.active = false;
            entry.notification.data.actions.clear();
            snapshot.next_id = snapshot
                .next_id
                .max(entry.notification.id.saturating_add(1));
            snapshot.change_serial = snapshot.change_serial.max(entry.event_serial);
        }
        if is_legacy {
            snapshot.version = 3;
            self.save(&snapshot, key)?;
            let check = read_encrypted_file(&self.0, key, &context(), MAX_BYTES);
            if !check.succeeded() {
                return Err(io::Error::other(
                    "could not verify migrated notification history",
                ));
            }
            remove_if_present(&legacy_path)?;
            remove_if_present(&legacy_path.with_extension("json.tmp"))?;
            if let Ok(files) = fs::read_dir(self.assets()) {
                for file in files {
                    let file = file?;
                    if file.file_name().to_str().is_some_and(valid_legacy_asset)
                        && file.file_type()?.is_file()
                    {
                        fs::remove_file(file.path())?;
                    }
                }
            }
        }
        Ok(snapshot)
    }

    pub fn save(&self, snapshot: &HistorySnapshot, key: &SecureKey) -> io::Result<()> {
        let mut snapshot = snapshot.clone();
        let mut referenced = HashSet::new();
        let assets = self.assets();
        while snapshot.entries.len() > MAX_HISTORY_ENTRIES {
            snapshot.entries.pop_front();
        }
        for entry in &mut snapshot.entries {
            let Some(mut image) = entry.notification.data.image_data.take() else {
                continue;
            };
            if !image.shrink(96) {
                continue;
            }
            let Some(rgba) = image.pack_rgba() else {
                continue;
            };
            let mut encoded = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
                .encode(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(io::Error::other)?;
            let name = asset_name(&encoded);
            if referenced.insert(name.clone())
                && !write_encrypted_file(&assets.join(&name), &encoded, key, &image_context(&name))
            {
                return Err(io::Error::other("history image write failed"));
            }
            image = NotificationImageData::from_rgba(rgba);
            image.image_file = Some(name);
            entry.notification.data.image_data = Some(image);
        }
        let data = serde_json::to_vec(&snapshot)?;
        if data.len() > MAX_BYTES || !write_encrypted_file(&self.0, &data, key, &context()) {
            return Err(io::Error::other("history write failed"));
        }
        prune(&assets, &referenced)
    }
}

fn read_legacy(path: &Path) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid legacy history file",
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "legacy history file too large",
        ));
    }
    Ok(bytes)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn valid_legacy_asset(name: &str) -> bool {
    (name.ends_with(".webp") || name.ends_with(".rgba")) && valid_asset(&format!("{name}.enc"))
}

fn valid_asset(name: &str) -> bool {
    let Some((stem, extension)) = name.split_once('.') else {
        return false;
    };
    let Some((prefix, hash)) = stem.split_once('_') else {
        return false;
    };
    matches!(extension, "webp.enc" | "rgba.enc")
        && match prefix {
            "i" => hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "n" => !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_digit() || b == b'_'),
            _ => false,
        }
}

fn asset_name(data: &[u8]) -> String {
    let mut a = 14695981039346656037u64;
    let mut b = 13166748625691186689u64;
    for (i, byte) in data.iter().enumerate() {
        a = (a ^ u64::from(*byte)).wrapping_mul(1099511628211);
        b = (b ^ (u64::from(*byte) << (i % 8 * 8))).wrapping_mul(11400714819323198485);
    }
    a ^= data.len() as u64;
    b ^= (data.len() as u64).wrapping_mul(0x9e3779b97f4a7c15);
    format!("i_{a:016x}{b:016x}.webp.enc")
}

fn prune(path: &Path, keep: &HashSet<String>) -> io::Result<()> {
    let files = match fs::read_dir(path) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for file in files {
        let file = file?;
        if let Some(name) = file.file_name().to_str() {
            if valid_asset(name) && !keep.contains(name) && file.file_type()?.is_file() {
                fs::remove_file(file.path())?;
            }
        }
    }
    Ok(())
}
