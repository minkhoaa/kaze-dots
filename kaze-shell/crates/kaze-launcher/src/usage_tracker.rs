use kaze_core::util::file_utils::{
    create_private_directories, private_file_mode, read_regular_file_bounded, state_dir,
};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_RECENT: usize = 20;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;

pub struct UsageTracker {
    directory: PathBuf,
    counts: BTreeMap<String, BTreeMap<String, u32>>,
    recent: BTreeMap<String, Vec<String>>,
}

impl Default for UsageTracker {
    fn default() -> Self {
        Self::load(state_dir())
    }
}

impl UsageTracker {
    pub fn load(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        Self {
            counts: load(&directory.join("usage_counts.json")),
            recent: load(&directory.join("recently_used.json")),
            directory,
        }
    }

    pub fn record(&mut self, provider: &str, id: &str) -> io::Result<()> {
        let count = self
            .counts
            .entry(provider.into())
            .or_default()
            .entry(id.into())
            .or_default();
        *count = count.saturating_add(1);
        let recent = self.recent.entry(provider.into()).or_default();
        recent.retain(|item| item != id);
        recent.insert(0, id.into());
        recent.truncate(MAX_RECENT);
        self.save()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.counts.clear();
        self.recent.clear();
        self.save()
    }

    pub fn count(&self, provider: &str, id: &str) -> u32 {
        self.counts
            .get(provider)
            .and_then(|counts| counts.get(id))
            .copied()
            .unwrap_or(0)
    }

    pub fn recent_count(&self, provider: &str) -> usize {
        self.recent.get(provider).map_or(0, Vec::len)
    }

    pub fn recent_index(&self, provider: &str, id: &str) -> usize {
        self.recent
            .get(provider)
            .and_then(|items| {
                items
                    .iter()
                    .position(|item| item == id)
                    .map(|i| items.len() - i)
            })
            .unwrap_or(0)
    }

    pub fn annotate(
        &self,
        results: &mut [crate::launcher_provider::LauncherResult],
        typed: bool,
        sort_by_usage: bool,
    ) {
        for result in results {
            let id = &result.id;
            let provider = &result.provider_id;
            result.recently_used_index = self.recent_index(provider, id);
            if sort_by_usage && (!typed || result.score > crate::fuzzy_match::NO_MATCH_SCORE) {
                let boost = f64::from(self.count(provider, id)) * 0.1;
                result.score += if typed { boost.min(0.5) } else { boost };
            }
        }
    }

    pub fn save(&self) -> io::Result<()> {
        create_private_directories(&self.directory)?;
        save(&self.directory.join("usage_counts.json"), &self.counts)?;
        save(&self.directory.join("recently_used.json"), &self.recent)
    }
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    read_regular_file_bounded(path, MAX_STATE_BYTES, false)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to overwrite symlinked usage tracker state",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent directory"))?;
    let pid = std::process::id();
    let (temporary, mut file) = loop {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".kaze-usage-{pid}-{id}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(private_file_mode())
            .custom_flags(libc::O_CLOEXEC)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        serde_json::to_writer_pretty(&mut file, value)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_and_persists_recency() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut usage = UsageTracker::load(dir.path());
        for i in 0..25 {
            usage.record("apps", &i.to_string())?;
        }
        usage.record("apps", "2")?;
        let loaded = UsageTracker::load(dir.path());
        assert_eq!(loaded.recent_count("apps"), 20);
        assert_eq!(loaded.recent_index("apps", "2"), 20);
        assert_eq!(loaded.recent_index("apps", "0"), 0);
        assert_eq!(loaded.count("apps", "2"), 2);
        Ok(())
    }

    #[test]
    fn saves_despite_stale_temp_file_and_recovers_from_fifo_load() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("usage_counts.json.new"), b"stale")?;
        let mut usage = UsageTracker::load(dir.path());
        usage.record("apps", "firefox")?;
        assert_eq!(UsageTracker::load(dir.path()).count("apps", "firefox"), 1);

        let fifo_dir = tempfile::tempdir()?;
        let fifo = fifo_dir.path().join("usage_counts.json");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("cstr");
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let recovered = UsageTracker::load(fifo_dir.path());
        assert_eq!(recovered.count("apps", "firefox"), 0);
        Ok(())
    }
}
