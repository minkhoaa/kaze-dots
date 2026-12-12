use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kaze_wayland::shell_wl::clipboard_service::ClipboardEntry;
use serde::{Deserialize, Serialize};

pub const DEFAULT_ARCHIVE_FILENAME: &str = "clipboard-archive.jsonl";
const MAX_ARCHIVE_LINE_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardArchiveRecord {
    pub ts: u64,
    pub mime: String,
    pub text: String,
}

pub fn resolve_archive_path(state_dir: &Path, configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        state_dir.join(DEFAULT_ARCHIVE_FILENAME)
    } else {
        kaze_config::expand_config_path(trimmed)
    }
}

fn ensure_private_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(parent)?;
        }
    }
    Ok(())
}

fn open_archive_append(path: &Path) -> io::Result<File> {
    ensure_private_parent(path)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "clipboard archive path is not a regular file",
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn serialize_record(captured_at: SystemTime, mime: &str, text: &str) -> io::Result<Option<String>> {
    if text.is_empty() || text.as_bytes().contains(&0) {
        return Ok(None);
    }
    let ts = captured_at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let record = ClipboardArchiveRecord {
        ts,
        mime: mime.to_owned(),
        text: text.to_owned(),
    };
    let mut line = serde_json::to_string(&record)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    line.push('\n');
    Ok(Some(line))
}

pub fn append_entry(
    path: &Path,
    captured_at: SystemTime,
    mime: &str,
    text: &str,
) -> io::Result<bool> {
    let Some(line) = serialize_record(captured_at, mime, text)? else {
        return Ok(false);
    };
    let mut file = open_archive_append(path)?;
    file.write_all(line.as_bytes())?;
    Ok(true)
}

pub fn seed_from_entries_if_missing(
    path: &Path,
    entries: &VecDeque<ClipboardEntry>,
) -> io::Result<usize> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "clipboard archive path cannot be a symlink",
            ));
        }
        if meta.len() > 0 {
            return Ok(0);
        }
    }
    let mut payload = String::new();
    let mut last_text: Option<String> = None;
    let mut count = 0usize;
    for entry in entries.iter().rev() {
        let Some(text) = entry.plain_text() else {
            continue;
        };
        if last_text.as_deref() == Some(text.as_str()) {
            continue;
        }
        if let Some(line) = serialize_record(entry.captured_at, &entry.mime_type, &text)? {
            payload.push_str(&line);
            last_text = Some(text);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(0);
    }
    let mut file = open_archive_append(path)?;
    file.write_all(payload.as_bytes())?;
    Ok(count)
}

pub fn search_archive(
    path: &Path,
    query: &str,
    limit: usize,
) -> io::Result<Vec<ClipboardArchiveRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "clipboard archive path is not a regular file",
        ));
    }
    let needle = query.trim().to_ascii_lowercase();
    let mut reader = BufReader::new(file);
    let mut raw = Vec::new();
    let mut matches: VecDeque<ClipboardArchiveRecord> = VecDeque::with_capacity(limit.min(256));
    loop {
        raw.clear();
        let read = reader.read_until(b'\n', &mut raw)?;
        if read == 0 {
            break;
        }
        if raw.len() > MAX_ARCHIVE_LINE_BYTES {
            continue;
        }
        let Ok(line) = std::str::from_utf8(&raw) else {
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<ClipboardArchiveRecord>(trimmed) else {
            continue;
        };
        if !needle.is_empty() && !record.text.to_ascii_lowercase().contains(&needle) {
            continue;
        }
        if let Some(pos) = matches.iter().position(|item| item.text == record.text) {
            matches.remove(pos);
        }
        matches.push_back(record);
        if matches.len() > limit {
            matches.pop_front();
        }
    }
    Ok(matches.into_iter().rev().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    fn make_text_entry(text: &str, secs: u64) -> ClipboardEntry {
        ClipboardEntry {
            mime_type: "text/plain;charset=utf-8".to_owned(),
            mime_types: vec!["text/plain;charset=utf-8".to_owned()],
            data: Arc::from(text.as_bytes().to_vec()),
            captured_at: UNIX_EPOCH + Duration::from_secs(secs),
            pinned: false,
        }
    }

    #[test]
    fn append_seed_and_search_archive_enforce_permissions_and_dedup_newest_first() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested").join(DEFAULT_ARCHIVE_FILENAME);

        let mut initial = VecDeque::new();
        initial.push_front(make_text_entry("first line\nsecond line", 10));
        initial.push_front(make_text_entry("alpha token", 20));
        assert_eq!(seed_from_entries_if_missing(&path, &initial)?, 2);
        assert_eq!(seed_from_entries_if_missing(&path, &initial)?, 0);

        let mode = fs::metadata(&path)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        assert!(append_entry(
            &path,
            UNIX_EPOCH + Duration::from_secs(30),
            "text/plain;charset=utf-8",
            "beta value"
        )?);
        assert!(append_entry(
            &path,
            UNIX_EPOCH + Duration::from_secs(40),
            "text/plain;charset=utf-8",
            "alpha token"
        )?);
        assert!(!append_entry(
            &path,
            UNIX_EPOCH + Duration::from_secs(41),
            "text/plain;charset=utf-8",
            ""
        )?);

        let all = search_archive(&path, "", 10)?;
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].text, "alpha token");
        assert_eq!(all[0].ts, 40);
        assert_eq!(all[1].text, "beta value");
        assert_eq!(all[2].text, "first line\nsecond line");

        let filtered = search_archive(&path, "SECOND", 10)?;
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].text, "first line\nsecond line");

        let limited = search_archive(&path, "", 2)?;
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].text, "alpha token");
        assert_eq!(limited[1].text, "beta value");
        Ok(())
    }

    #[test]
    fn archive_refuses_symlinks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("real.txt");
        fs::write(&target, "untouched")?;
        let link = dir.path().join("link.jsonl");
        std::os::unix::fs::symlink(&target, &link)?;

        assert!(append_entry(
            &link,
            UNIX_EPOCH + Duration::from_secs(1),
            "text/plain",
            "nope"
        )
        .is_err());
        assert!(search_archive(&link, "", 5).is_err());
        assert_eq!(fs::read_to_string(&target)?, "untouched");
        Ok(())
    }
}
