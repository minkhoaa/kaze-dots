use crate::{
    plugin_git,
    plugin_id::plugin_subdir_from_id,
    plugin_source_locks::source_lock,
    plugin_source_paths::{confined_file, remove_tree_under, valid_relative_file, PluginPaths},
    script_io_pool::ScriptIoPool,
    script_worker_pool::PoolError,
};
use kaze_config::config_types::{PluginSourceConfig, PluginSourceKind};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
};

static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

type Miss = (String, String, String, String);
pub type FileResolution = mpsc::Receiver<Result<Option<PathBuf>, String>>;

#[derive(Clone)]
pub struct PluginFileCache {
    paths: PluginPaths,
    missing: Arc<Mutex<BTreeSet<Miss>>>,
}

impl PluginFileCache {
    pub fn new(paths: PluginPaths) -> Self {
        Self {
            paths,
            missing: Arc::default(),
        }
    }
    pub fn invalidate_source(&self, source: &PluginSourceConfig) -> Result<(), String> {
        let lock = source_lock(&source.name);
        let _guard = lock.lock().map_err(|e| e.to_string())?;
        self.missing
            .lock()
            .map_err(|e| e.to_string())?
            .retain(|(name, ..)| name != &source.name);
        if self.paths.registry_root(source).is_none() || self.paths.state.as_os_str().is_empty() {
            return Err("invalid source".into());
        }
        let root = self.paths.state.join("plugin-cache");
        let path = root.join(&source.name);
        if path.is_dir() {
            remove_tree_under(&path, &root).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn resolve_async(
        &self,
        io: &ScriptIoPool,
        source: PluginSourceConfig,
        revision: String,
        id: String,
        filename: String,
    ) -> Result<FileResolution, PoolError> {
        let cache = self.clone();
        io.submit(move || cache.resolve(&source, &revision, &id, &filename))
    }
    pub fn resolve(
        &self,
        source: &PluginSourceConfig,
        revision: &str,
        id: &str,
        filename: &str,
    ) -> Result<Option<PathBuf>, String> {
        let subdir = plugin_subdir_from_id(id).ok_or("invalid plugin id")?;
        if !valid_relative_file(filename) {
            return Err("invalid plugin filename".into());
        }
        let root = self
            .paths
            .registry_root(source)
            .ok_or("invalid source root")?;
        let relative = format!("{subdir}/{filename}");
        if source.kind == PluginSourceKind::Path {
            return Ok(confined_file(&root, Path::new(&relative)).ok());
        }
        if !plugin_git::is_commit_sha(revision) {
            return Err("invalid source revision".into());
        }
        let lock = source_lock(&source.name);
        let _guard = lock.lock().map_err(|e| e.to_string())?;
        let cache = self
            .paths
            .state
            .join("plugin-cache")
            .join(&source.name)
            .join(revision);
        if let Ok(path) = confined_file(&cache, Path::new(&relative)) {
            return Ok(Some(path));
        }
        let key = (
            source.name.clone(),
            revision.to_owned(),
            id.to_owned(),
            filename.to_owned(),
        );
        if self
            .missing
            .lock()
            .map_err(|e| e.to_string())?
            .contains(&key)
        {
            return Ok(None);
        }
        let repo = self
            .paths
            .git_repo_root(&source.name)
            .ok_or("missing repository path")?;
        let bytes = match plugin_git::show_file(&repo, &relative, revision, false) {
            Ok(bytes) => bytes,
            Err(_) if !plugin_git::has_path(&repo, &relative, revision) => {
                self.missing.lock().map_err(|e| e.to_string())?.insert(key);
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let path = cache.join(relative);
        write_cache_file(&path, &bytes).map_err(|e| e.to_string())?;
        Ok(Some(path))
    }
}

fn write_cache_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "cache file has no parent"))?;
    fs::create_dir_all(parent)?;
    let (temp, mut file) = loop {
        let temp = parent.join(format!(
            ".plugin-cache-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_CLOEXEC)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(bytes).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
