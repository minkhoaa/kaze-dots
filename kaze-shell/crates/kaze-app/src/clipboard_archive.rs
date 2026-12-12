use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kaze_wayland::shell_wl::clipboard_service::{ClipboardEntry, MAX_CLIPBOARD_TEXT_BYTES};
use serde::{Deserialize, Serialize};

pub const DEFAULT_ARCHIVE_FILENAME: &str = "clipboard-archive.jsonl";
const MAX_ARCHIVE_RECORD_BYTES: usize = 6 * MAX_CLIPBOARD_TEXT_BYTES + 1024;
pub const MAX_SEARCH_RESPONSE_BYTES: usize = 1024 * 1024;
const OPEN_FLAGS: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
const RESERVED: &[&str] = &[
    "storage.key",
    "clipboard-history.enc",
    "notification-history.enc",
    "calendar-cache.enc",
    "clipboard.json",
    "notification-history.json",
    "settings.toml",
    "state.toml",
    "config.toml",
    "layout-state.toml",
    ".setup-complete",
];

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

fn unsafe_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "unsafe clipboard archive destination",
    )
}

fn resolved(path: &Path) -> io::Result<PathBuf> {
    let mut target = std::path::absolute(path)?;
    for _ in 0..40 {
        let Some(name) = target.file_name() else {
            return Ok(target);
        };
        let parent = match target.parent().ok_or_else(unsafe_path)?.canonicalize() {
            Ok(parent) => parent,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(target),
            Err(err) => return Err(err),
        };
        let candidate = parent.join(name);
        match fs::read_link(&candidate) {
            Ok(link) => target = parent.join(link),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) =>
            {
                return Ok(candidate)
            }
            Err(err) => return Err(err),
        }
    }
    Err(unsafe_path())
}

fn verify_file(meta: &fs::Metadata) -> io::Result<()> {
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != unsafe { libc::geteuid() } {
        return Err(unsafe_path());
    }
    Ok(())
}

pub struct ClipboardArchive {
    pub path: PathBuf,
    pub reserved: Vec<PathBuf>,
}

impl ClipboardArchive {
    fn open(&self, append: bool) -> io::Result<File> {
        let path = &self.path;
        let name = path.file_name().ok_or_else(unsafe_path)?;
        let parent = path.parent().ok_or_else(unsafe_path)?;
        if !path.is_absolute()
            || path.components().any(|c| c == Component::ParentDir)
            || RESERVED.iter().any(|reserved| name == *reserved)
            || self.reserved.iter().any(|reserved| path == reserved)
        {
            return Err(unsafe_path());
        }
        if append {
            let ancestor = parent
                .ancestors()
                .find(|dir| dir.exists())
                .ok_or_else(unsafe_path)?;
            if ancestor.canonicalize()? != ancestor {
                return Err(unsafe_path());
            }
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_FLAGS | libc::O_DIRECTORY)
            .open(parent)?;
        let info = dir.metadata()?;
        if info.uid() != unsafe { libc::geteuid() }
            || info.mode() & 0o022 != 0
            || parent.canonicalize()? != parent
        {
            return Err(unsafe_path());
        }
        let existing = match fs::symlink_metadata(path) {
            Ok(meta) => {
                verify_file(&meta)?;
                Some(meta)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        for reserved in &self.reserved {
            if resolved(reserved)? == *path
                || existing.as_ref().is_some_and(|meta| {
                    fs::metadata(reserved)
                        .is_ok_and(|other| (meta.dev(), meta.ino()) == (other.dev(), other.ino()))
                })
            {
                return Err(unsafe_path());
            }
        }
        let flags = if append {
            libc::O_RDWR
                | libc::O_APPEND
                | if existing.is_none() {
                    libc::O_CREAT | libc::O_EXCL
                } else {
                    0
                }
        } else {
            libc::O_RDONLY
        };
        let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| unsafe_path())?;
        let fd =
            unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | OPEN_FLAGS, 0o600u32) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        let meta = file.metadata()?;
        verify_file(&meta)?;
        if existing.is_some_and(|old| (old.dev(), old.ino()) != (meta.dev(), meta.ino())) {
            return Err(unsafe_path());
        }
        if append {
            if meta.len() != 0 {
                let mut end = [0];
                file.read_exact_at(&mut end, meta.len() - 1)?;
                let mut first = Vec::new();
                if end[0] != b'\n'
                    || read_record(&mut BufReader::new(&file), &mut first)?
                        > MAX_ARCHIVE_RECORD_BYTES
                    || parse_record(&first).is_none()
                {
                    return Err(unsafe_path());
                }
            }
            if meta.mode() & 0o7777 != 0o600 {
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
        }
        Ok(file)
    }

    pub fn append_entry(
        &self,
        captured_at: SystemTime,
        mime: &str,
        text: &str,
    ) -> io::Result<bool> {
        let Some(line) = serialize_record(captured_at, mime, text)? else {
            return Ok(false);
        };
        self.open(true)?.write_all(&line)?;
        Ok(true)
    }

    pub fn seed_from_entries_if_missing(
        &self,
        entries: &VecDeque<ClipboardEntry>,
    ) -> io::Result<usize> {
        let mut file = None;
        let mut last_text = None;
        let mut count = 0;
        for entry in entries.iter().rev() {
            let Some(text) = entry.plain_text() else {
                continue;
            };
            if last_text.as_ref() == Some(&text) {
                continue;
            }
            let Some(line) = serialize_record(entry.captured_at, &entry.mime_type, &text)? else {
                continue;
            };
            let file = match &mut file {
                Some(file) => file,
                None => {
                    let opened = self.open(true)?;
                    if opened.metadata()?.len() != 0 {
                        return Ok(0);
                    }
                    file.insert(opened)
                }
            };
            file.write_all(&line)?;
            last_text = Some(text);
            count += 1;
        }
        Ok(count)
    }

    pub fn search_archive(
        &self,
        query: &str,
        limit: usize,
    ) -> io::Result<Vec<ClipboardArchiveRecord>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let file = match self.open(false) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let needle = query.trim().to_ascii_lowercase();
        let len = file.metadata()?.len();
        let mut reader = BufReader::new(file.take(len));
        let mut raw = Vec::new();
        let mut matches: VecDeque<ClipboardArchiveRecord> = VecDeque::new();
        let mut retained = 0;
        loop {
            let len = read_record(&mut reader, &mut raw)?;
            if len == 0 {
                break;
            }
            if len > MAX_ARCHIVE_RECORD_BYTES {
                if raw.last() != Some(&b'\n') {
                    reader.skip_until(b'\n')?;
                }
                continue;
            }
            let Some(record) = parse_record(&raw) else {
                continue;
            };
            if !needle.is_empty() && !record.text.to_ascii_lowercase().contains(&needle) {
                continue;
            }
            if let Some(pos) = matches.iter().position(|item| item.text == record.text) {
                matches.remove(pos);
            } else {
                retained += record.text.len();
            }
            matches.push_back(record);
            while matches.len() > limit
                || retained > MAX_CLIPBOARD_TEXT_BYTES + MAX_SEARCH_RESPONSE_BYTES
            {
                if let Some(old) = matches.pop_front() {
                    retained -= old.text.len();
                }
            }
        }
        Ok(matches.into_iter().rev().collect())
    }
}

fn valid_record(mime: &str, text: &str) -> bool {
    matches!(
        mime,
        "text/plain" | "text/plain;charset=utf-8" | "UTF8_STRING"
    ) && !text.is_empty()
        && text.len() <= MAX_CLIPBOARD_TEXT_BYTES
        && !text.as_bytes().contains(&0)
}

fn serialize_record(
    captured_at: SystemTime,
    mime: &str,
    text: &str,
) -> io::Result<Option<Vec<u8>>> {
    if !valid_record(mime, text) {
        return Ok(None);
    }
    let ts = captured_at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut line = serde_json::to_vec(&ClipboardArchiveRecord {
        ts,
        mime: mime.to_owned(),
        text: text.to_owned(),
    })?;
    line.push(b'\n');
    if line.len() > MAX_ARCHIVE_RECORD_BYTES {
        return Err(io::Error::other("archive record too large"));
    }
    Ok(Some(line))
}

fn read_record(reader: &mut impl BufRead, raw: &mut Vec<u8>) -> io::Result<usize> {
    raw.clear();
    reader
        .take((MAX_ARCHIVE_RECORD_BYTES + 1) as u64)
        .read_until(b'\n', raw)
}

fn parse_record(raw: &[u8]) -> Option<ClipboardArchiveRecord> {
    let record: ClipboardArchiveRecord = serde_json::from_slice(raw).ok()?;
    valid_record(&record.mime, &record.text).then_some(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::Duration;

    fn archive(path: PathBuf) -> ClipboardArchive {
        ClipboardArchive {
            path,
            reserved: Vec::new(),
        }
    }

    fn make_text_entry(text: &str, secs: u64) -> ClipboardEntry {
        ClipboardEntry {
            mime_type: "text/plain;charset=utf-8".to_owned(),
            mime_types: vec!["text/plain;charset=utf-8".to_owned()],
            data: text.as_bytes().into(),
            captured_at: UNIX_EPOCH + Duration::from_secs(secs),
            pinned: false,
        }
    }

    #[test]
    fn append_seed_and_search_archive_enforce_permissions_and_dedup_newest_first() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let archive = archive(dir.path().join("nested").join(DEFAULT_ARCHIVE_FILENAME));
        let initial = VecDeque::from([
            make_text_entry("alpha token", 20),
            make_text_entry("first line\nsecond line", 10),
        ]);
        assert_eq!(archive.seed_from_entries_if_missing(&initial)?, 2);
        assert_eq!(archive.seed_from_entries_if_missing(&initial)?, 0);
        assert_eq!(fs::metadata(&archive.path)?.mode() & 0o777, 0o600);
        for (secs, text) in [(30, "beta value"), (40, "alpha token")] {
            assert!(archive.append_entry(
                UNIX_EPOCH + Duration::from_secs(secs),
                "text/plain",
                text
            )?);
        }
        assert!(!archive.append_entry(UNIX_EPOCH, "text/plain", "")?);
        let all = archive.search_archive("", 10)?;
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].text, "alpha token");
        assert_eq!(all[0].ts, 40);
        assert_eq!(all[1].text, "beta value");
        assert_eq!(all[2].text, "first line\nsecond line");
        assert_eq!(archive.search_archive("SECOND", 10)?, all[2..]);
        assert_eq!(archive.search_archive("", 2)?, all[..2]);
        Ok(())
    }

    #[test]
    fn reserved_paths_aliases_and_unrelated_files_are_never_modified() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let reject = |archive: ClipboardArchive| {
            assert!(archive
                .append_entry(UNIX_EPOCH, "text/plain", "nope")
                .is_err());
        };
        for name in RESERVED {
            let path = dir.path().join(name);
            reject(archive(path.clone()));
            assert!(!path.exists());
        }
        let target = dir.path().join("custom-key");
        let key = dir.path().join("key");
        symlink("intermediate", &key)?;
        symlink("custom-key", dir.path().join("intermediate"))?;
        reject(ClipboardArchive {
            path: target.clone(),
            reserved: vec![key],
        });
        assert!(!target.exists());
        fs::write(&target, b"")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
        let alias = dir.path().join("alias");
        symlink(dir.path(), &alias)?;
        for key in [target.clone(), alias.join("custom-key")] {
            reject(ClipboardArchive {
                path: target.clone(),
                reserved: vec![key],
            });
        }
        reject(archive(alias.join("custom-key")));
        let link = dir.path().join("link");
        symlink(&target, &link)?;
        reject(archive(link.clone()));
        assert!(archive(link.clone()).search_archive("", 1).is_err());
        reject(ClipboardArchive {
            path: target.clone(),
            reserved: vec![link],
        });
        let hard = dir.path().join("hardlink");
        fs::hard_link(&target, &hard)?;
        reject(archive(hard.clone()));
        fs::remove_file(hard)?;
        assert_eq!(fs::metadata(&target)?.len(), 0);
        for data in ["unrelated\n", "{\"text\":\"unrelated\"}\n", "binary\0"] {
            fs::write(&target, data)?;
            reject(archive(target.clone()));
            assert_eq!(fs::read_to_string(&target)?, data);
            assert_eq!(fs::metadata(&target)?.mode() & 0o777, 0o644);
        }
        Ok(())
    }

    #[test]
    fn fifo_and_socket_are_rejected_without_waiting_for_peers() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let fifo = dir.path().join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes())?;
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let socket = dir.path().join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&socket)?;
        for path in [fifo, socket, dir.path().to_owned()] {
            let archive = archive(path);
            assert!(archive.search_archive("", 1).is_err());
            assert!(archive
                .append_entry(UNIX_EPOCH, "text/plain", "nope")
                .is_err());
        }
        Ok(())
    }

    #[test]
    fn escaped_maximum_round_trips_and_oversized_lines_are_skipped() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let archive = archive(dir.path().join(DEFAULT_ARCHIVE_FILENAME));
        let text = "\x01".repeat(MAX_CLIPBOARD_TEXT_BYTES);
        assert!(archive.append_entry(UNIX_EPOCH, "text/plain", &text)?);
        let mut file = OpenOptions::new().append(true).open(&archive.path)?;
        io::copy(
            &mut io::repeat(b'x').take((MAX_ARCHIVE_RECORD_BYTES + 9999) as u64),
            &mut file,
        )?;
        file.write_all(b"\n{\"ts\":2,\"mime\":\"text/plain\",\"text\":\"after\"}\n")?;
        let rows = archive.search_archive("", 3)?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "after");
        assert_eq!(rows[1].text, text);
        Ok(())
    }
}
