use kaze_core::util::file_utils::{create_private_directories, private_file_mode, state_dir};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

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
    File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader(file.take(MAX_STATE_BYTES)).ok())
        .unwrap_or_default()
}

fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let temporary = path.with_extension("json.new");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(private_file_mode())
        .open(&temporary)?;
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
}
