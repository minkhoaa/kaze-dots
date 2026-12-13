use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kaze_core::util::file_utils::{read_regular_file_bounded, state_dir};
use serde_json::Value;
use toml::{Table, Value as Toml};

use crate::builtin_templates::AvailableTemplate;
use crate::checksum::{sha256, sha256_file};

pub const CATALOG_URL: &str = "https://api.kaze-shell.dev/templates";
const MANIFEST: &str = "template.toml";
const METADATA: &str = ".kaze-cache.json";

pub type DeferredTask = Box<dyn FnOnce() + Send>;
pub type Dispatch = Arc<dyn Fn(DeferredTask) + Send + Sync>;
pub type DownloadCallback = Box<dyn FnOnce(io::Result<Vec<u8>>) + Send>;

pub trait CommunityDownloads: Send + Sync {
    fn download(&self, url: String, complete: DownloadCallback);
}

#[derive(Clone)]
pub struct CommunityTemplateService {
    inner: Arc<Inner>,
}

struct Inner {
    cache_dir: PathBuf,
    downloads: Arc<dyn CommunityDownloads>,
    dispatch: Dispatch,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    generation: u64,
    ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Default)]
struct Info {
    id: String,
    display_name: String,
    category: String,
    files: Vec<CatalogFile>,
    entries: Vec<(String, Table)>,
}

#[derive(Clone)]
struct CatalogFile {
    name: String,
    digest: String,
    mode: Option<u32>,
}

#[derive(Default)]
struct Metadata {
    sha256: BTreeMap<String, String>,
    md5: BTreeMap<String, String>,
}

struct Job {
    dir: PathBuf,
    file: CatalogFile,
    url: String,
    sync_mode: bool,
    expected_previous: Option<String>,
}

pub fn community_templates_cache_dir() -> PathBuf {
    let dir = state_dir();
    if dir.as_os_str().is_empty() {
        PathBuf::from("/tmp/kaze-shell/community-templates")
    } else {
        dir.join("community-templates")
    }
}

pub fn community_template_dir(id: &str) -> PathBuf {
    community_templates_cache_dir().join(id)
}

pub fn community_template_config_path(id: &str) -> PathBuf {
    community_template_dir(id).join(MANIFEST)
}

pub fn is_safe_community_template_id(id: &str) -> bool {
    !matches!(id, "" | "." | "..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn safe_relative_path(path: &str) -> bool {
    path.split('/')
        .all(|part| !matches!(part, "" | "." | "..") && !part.contains('\0'))
}

fn regular_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

fn safe_destination(dir: &Path, path: &str) -> bool {
    if !safe_relative_path(path) || !regular_dir(dir) {
        return false;
    }
    let mut current = dir.to_path_buf();
    let mut components = path.split('/').peekable();
    while let Some(component) = components.next() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if components.peek().is_some() && !metadata.is_dir() => return false,
            Ok(metadata) if components.peek().is_none() && !metadata.is_file() => return false,
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
            Err(_) => return false,
        }
    }
    true
}

impl CommunityTemplateService {
    pub fn new(downloads: Arc<dyn CommunityDownloads>, dispatch: Dispatch) -> Self {
        Self::with_cache_dir(community_templates_cache_dir(), downloads, dispatch)
    }

    pub fn with_cache_dir(
        cache_dir: PathBuf,
        downloads: Arc<dyn CommunityDownloads>,
        dispatch: Dispatch,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                cache_dir,
                downloads,
                dispatch,
                state: Mutex::default(),
            }),
        }
    }

    pub fn set_ready_callback(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut state) = self.inner.state.lock() {
            state.ready = Some(callback);
        }
    }

    pub fn sync(&self, enabled: bool, ids: &[String]) {
        let Ok(mut state) = self.inner.state.lock() else {
            return;
        };
        state.generation += 1;
        let generation = state.generation;
        if !enabled {
            return;
        }
        if let Err(error) = fs::create_dir_all(&self.inner.cache_dir) {
            eprintln!("failed to create community template cache: {error}");
        }
        let cached = read_catalog(&self.inner.cache_dir);
        let jobs = self.prepare_jobs(&cached, ids, true);
        drop(state);
        let weak = Arc::downgrade(&self.inner);
        let ids = ids.to_vec();
        self.run_jobs(
            generation,
            jobs,
            Box::new(move || {
                if let Some(inner) = weak.upgrade() {
                    Self { inner }.refresh_catalog(generation, ids);
                }
            }),
        );
    }

    pub fn available_templates(&self) -> Vec<AvailableTemplate> {
        available_templates_from(&self.inner.cache_dir)
    }

    fn refresh_catalog(&self, generation: u64, ids: Vec<String>) {
        let weak = Arc::downgrade(&self.inner);
        self.inner.downloads.download(
            CATALOG_URL.to_owned(),
            Box::new(move |result| {
                let Some(inner) = weak.upgrade() else { return };
                let service = Self { inner };
                let Ok(state) = service.inner.state.lock() else {
                    return;
                };
                if state.generation != generation {
                    return;
                }
                let result = result.and_then(|bytes| {
                    let catalog = parse_catalog(&bytes)?;
                    atomic_write(&service.inner.cache_dir.join("catalog.json"), &bytes)?;
                    Ok(catalog)
                });
                let catalog = match result {
                    Ok(catalog) => catalog,
                    Err(error) => {
                        eprintln!("failed to refresh community template catalog: {error}");
                        drop(state);
                        service.notify_ready(generation);
                        return;
                    }
                };
                let selected = (!ids.is_empty() && !catalog.is_empty())
                    .then(|| service.prepare_jobs(&catalog, &ids, true));
                let manifests = service.prepare_jobs(&catalog, &ids, false);
                drop(state);
                if let Some(jobs) = selected {
                    service.start_ready_batch(generation, jobs);
                }
                service.start_ready_batch(generation, manifests);
            }),
        );
    }

    fn start_ready_batch(&self, generation: u64, jobs: Vec<Job>) {
        let weak = Arc::downgrade(&self.inner);
        self.run_jobs(
            generation,
            jobs,
            Box::new(move || {
                if let Some(inner) = weak.upgrade() {
                    Self { inner }.notify_ready(generation);
                }
            }),
        );
    }

    fn run_jobs(&self, generation: u64, jobs: Vec<Job>, finished: DeferredTask) {
        if jobs.is_empty() {
            finished();
            return;
        }
        let batch = Arc::new(Mutex::new((jobs.len(), Some(finished))));
        for job in jobs {
            let weak = Arc::downgrade(&self.inner);
            let batch = Arc::clone(&batch);
            self.inner.downloads.download(
                job.url.clone(),
                Box::new(move |result| {
                    let Some(inner) = weak.upgrade() else { return };
                    if let Ok(state) = inner.state.lock() {
                        if state.generation != generation {
                            return;
                        }
                        if let Err(error) = result.and_then(|bytes| finish_job(&job, &bytes)) {
                            eprintln!(
                                "community template file {}: {error}",
                                job.dir.join(&job.file.name).display()
                            );
                        }
                    }
                    let callback = batch.lock().ok().and_then(|mut batch| {
                        batch.0 -= 1;
                        if batch.0 == 0 {
                            batch.1.take()
                        } else {
                            None
                        }
                    });
                    if let Some(callback) = callback {
                        callback();
                    }
                }),
            );
        }
    }

    fn notify_ready(&self, generation: u64) {
        let weak = Arc::downgrade(&self.inner);
        (self.inner.dispatch)(Box::new(move || {
            let Some(inner) = weak.upgrade() else { return };
            let ready = inner.state.lock().ok().and_then(|state| {
                if state.generation == generation {
                    state.ready.clone()
                } else {
                    None
                }
            });
            if let Some(ready) = ready {
                ready();
            }
        }));
    }

    fn prepare_jobs(&self, catalog: &[Info], ids: &[String], selected: bool) -> Vec<Job> {
        let mut jobs = Vec::new();
        let mut seen = HashSet::new();
        if selected {
            for id in ids {
                if !is_safe_community_template_id(id) || !seen.insert(id.as_str()) {
                    continue;
                }
                if let Some(info) = catalog.iter().find(|entry| &entry.id == id) {
                    self.prepare_info(info, true, &mut jobs);
                } else if !catalog.is_empty() {
                    eprintln!("selected community template '{id}' is not in the cached catalog");
                }
            }
        } else {
            let disabled: HashSet<_> = ids.iter().map(String::as_str).collect();
            for info in catalog {
                if !disabled.contains(info.id.as_str()) && seen.insert(info.id.as_str()) {
                    self.prepare_info(info, false, &mut jobs);
                }
            }
        }
        jobs
    }

    fn prepare_info(&self, info: &Info, selected: bool, jobs: &mut Vec<Job>) {
        let manifest = info.files.iter().find(|file| file.name == MANIFEST);
        if !selected && manifest.is_none() {
            return;
        }
        let dir = self.inner.cache_dir.join(&info.id);
        if fs::create_dir(&dir).is_err() && !regular_dir(&dir) {
            return;
        }
        let mut metadata = read_metadata(&dir);
        if selected && !info.entries.is_empty() && safe_destination(&dir, MANIFEST) {
            if let Err(error) = sync_manifest(info, &dir, &mut metadata) {
                eprintln!("community template '{}' metadata: {error}", info.id);
            }
        }
        let files = if selected {
            info.files.as_slice()
        } else {
            manifest.map_or(&[][..], std::slice::from_ref)
        };
        let mut seen = HashSet::new();
        for file in files {
            if file.name == METADATA
                || !safe_destination(&dir, &file.name)
                || !seen.insert(&file.name)
            {
                continue;
            }
            let dest = dir.join(&file.name);
            if selected {
                sync_mode(&dest, file.mode);
            }
            if let Some(expected_previous) = download_needed(&dest, file, &mut metadata) {
                let url = format!(
                    "{CATALOG_URL}/{}/{}",
                    encode_path(&info.id),
                    encode_path(&file.name)
                );
                jobs.push(Job {
                    dir: dir.clone(),
                    file: file.clone(),
                    url,
                    sync_mode: selected,
                    expected_previous,
                });
            }
        }
        write_metadata(&dir, &metadata);
    }
}

pub fn available_templates() -> Vec<AvailableTemplate> {
    available_templates_from(&community_templates_cache_dir())
}

pub fn available_templates_from(dir: &Path) -> Vec<AvailableTemplate> {
    let catalog = read_catalog(dir);
    let mut output = Vec::with_capacity(catalog.len());
    for info in catalog {
        let config = dir.join(&info.id);
        let mut item = available(
            info.id,
            info.display_name,
            info.category,
            info.files.iter().any(|file| file.name == "README.md"),
        );
        if safe_destination(&config, MANIFEST) {
            if let Some(root) = read_table(&config.join(MANIFEST)) {
                append_outputs(&mut item, &root);
            }
        }
        output.push(item);
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let id = entry.file_name();
            let Some(id) = id.to_str().filter(|id| is_safe_community_template_id(id)) else {
                continue;
            };
            let path = entry.path();
            if output.iter().any(|item| item.id == id) || !safe_destination(&path, MANIFEST) {
                continue;
            }
            let Some(root) = read_table(&path.join(MANIFEST)) else {
                continue;
            };
            let Some(catalog) = root
                .get("catalog")
                .and_then(Toml::as_table)
                .filter(|table| !table.is_empty())
            else {
                continue;
            };
            let entry = catalog.get(id).and_then(Toml::as_table);
            let field = |key| {
                entry
                    .and_then(|table| table.get(key))
                    .and_then(Toml::as_str)
            };
            let mut item = available(
                id.to_owned(),
                field("name").map_or(id, |s| s).to_owned(),
                field("category").map_or("", |s| s).to_owned(),
                path.join("README.md").is_file(),
            );
            append_outputs(&mut item, &root);
            output.push(item);
        }
    }
    output.sort_by(|a, b| {
        (&a.category, &a.display_name, &a.id).cmp(&(&b.category, &b.display_name, &b.id))
    });
    output
}

fn available(
    id: String,
    display_name: String,
    category: String,
    readme: bool,
) -> AvailableTemplate {
    let documentation_url = if readme {
        format!("https://github.com/kaze-shell/community-templates/blob/main/{id}/README.md")
    } else {
        String::new()
    };
    AvailableTemplate {
        id,
        display_name,
        category,
        documentation_url,
        output_paths: Vec::new(),
        output_dynamic: false,
    }
}

fn read_table(path: &Path) -> Option<Table> {
    let bytes = read_regular_file_bounded(path, 4 * 1024 * 1024, false).ok()?;
    String::from_utf8(bytes).ok()?.parse().ok()
}

fn append_outputs(item: &mut AvailableTemplate, root: &Table) {
    if let Some(templates) = root.get("templates").and_then(Toml::as_table) {
        for table in templates.values().filter_map(Toml::as_table) {
            item.output_dynamic |= table.get("output_path_dynamic").is_some_and(Toml::is_str);
            match table.get("output_path") {
                Some(Toml::String(path)) => item.output_paths.push(path.clone()),
                Some(Toml::Array(paths)) => item
                    .output_paths
                    .extend(paths.iter().filter_map(Toml::as_str).map(str::to_owned)),
                _ => (),
            }
        }
    }
}

fn string<'a>(root: &'a Value, snake: &str, camel: &str) -> &'a str {
    root.get(snake)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| root.get(camel).and_then(Value::as_str))
        .map_or("", |s| s)
}

fn json_paths(value: Option<&Value>) -> Vec<Toml> {
    match value {
        Some(Value::String(path)) => vec![Toml::String(path.clone())],
        Some(Value::Array(paths)) => paths
            .iter()
            .filter_map(Value::as_str)
            .map(|path| Toml::String(path.to_owned()))
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_entry(fallback: &str, root: &Value) -> Option<(String, Table)> {
    let mut id = string(root, "id", "name");
    if id.is_empty() {
        id = fallback;
    }
    let input = string(root, "input_path", "inputPath");
    if id.is_empty() || input.is_empty() {
        return None;
    }
    let mut table = Table::new();
    table.insert("input_path".into(), Toml::String(input.to_owned()));
    let mut paths = json_paths(root.get("output_path"));
    if paths.is_empty() {
        paths = json_paths(root.get("outputPath"));
    }
    if paths.len() == 1 {
        table.insert("output_path".into(), paths.remove(0));
    } else if !paths.is_empty() {
        table.insert("output_path".into(), Toml::Array(paths));
    }
    for (snake, camel) in [
        ("pre_hook", "preHook"),
        ("post_hook", "postHook"),
        ("undo_hook", "undoHook"),
        ("post_action", "postAction"),
    ] {
        let value = string(root, snake, camel);
        if !value.is_empty() {
            table.insert(snake.into(), Toml::String(value.to_owned()));
        }
    }
    if let Some(index) = root
        .get("index")
        .and_then(Value::as_i64)
        .filter(|value| i32::try_from(*value).is_ok())
    {
        table.insert("index".into(), Toml::Integer(index));
    }
    Some((id.to_owned(), table))
}

fn parse_info(root: &Value) -> Option<Info> {
    let id = string(root, "name", "id");
    if !is_safe_community_template_id(id) {
        return None;
    }
    let name = string(root, "display_name", "displayName");
    let entries = match root.get("templates") {
        Some(Value::Array(array)) => array
            .iter()
            .filter_map(|item| parse_entry("", item))
            .collect(),
        Some(Value::Object(entries)) => entries
            .iter()
            .filter_map(|(id, item)| parse_entry(id, item))
            .collect(),
        _ => Vec::new(),
    };
    let files = root
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let name = string(item, "name", "");
            if name.is_empty() {
                return None;
            }
            let mode = string(item, "mode", "");
            let parsed = (mode.len() == 4 && mode.starts_with('0'))
                .then(|| u32::from_str_radix(mode, 8).ok())
                .flatten();
            if parsed.is_none() && !mode.is_empty() {
                eprintln!("community template '{id}' file '{name}' has invalid mode '{mode}'");
            }
            Some(CatalogFile {
                name: name.to_owned(),
                digest: string(item, "sha256", "md5").to_ascii_lowercase(),
                mode: parsed,
            })
        })
        .collect();
    Some(Info {
        id: id.to_owned(),
        display_name: if name.is_empty() { id } else { name }.to_owned(),
        category: string(root, "category", "").to_owned(),
        files,
        entries,
    })
}

fn parse_catalog(bytes: &[u8]) -> io::Result<Vec<Info>> {
    let root: Value = serde_json::from_slice(bytes)?;
    let entries = root.get("templates").map_or(&root, |value| value);
    let array = entries.as_array().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog does not contain a template array",
        )
    })?;
    Ok(array.iter().filter_map(parse_info).collect())
}

fn read_catalog(dir: &Path) -> Vec<Info> {
    match read_regular_file_bounded(dir.join("catalog.json"), 8 * 1024 * 1024, false)
        .and_then(|bytes| parse_catalog(&bytes))
    {
        Ok(catalog) => catalog,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            eprintln!("failed to read community template catalog: {error}");
            Vec::new()
        }
    }
}

fn encode_path(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn read_metadata(dir: &Path) -> Metadata {
    let mut metadata = Metadata::default();
    let bytes = match read_regular_file_bounded(dir.join(METADATA), 4 * 1024 * 1024, false) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return metadata,
        Err(error) => {
            eprintln!("failed to read community template cache metadata: {error}");
            return metadata;
        }
    };
    let root: Value = match serde_json::from_slice(&bytes) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("failed to parse community template cache metadata: {error}");
            return metadata;
        }
    };
    if let Some(files) = root.get("files").and_then(Value::as_object) {
        for (name, value) in files {
            for (digest, map) in [
                (string(value, "sha256", ""), &mut metadata.sha256),
                (
                    value
                        .as_str()
                        .map_or_else(|| string(value, "md5", ""), |s| s),
                    &mut metadata.md5,
                ),
            ] {
                if !name.is_empty() && !digest.trim().is_empty() {
                    map.insert(name.clone(), digest.trim().to_ascii_lowercase());
                }
            }
        }
    }
    metadata
}

fn write_metadata(dir: &Path, metadata: &Metadata) {
    let mut files = serde_json::Map::new();
    files.extend(
        metadata
            .md5
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone()))),
    );
    files.extend(
        metadata
            .sha256
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::json!({"sha256": v}))),
    );
    let result = serde_json::to_vec_pretty(&serde_json::json!({"version": 2, "files": files}))
        .map_err(io::Error::from)
        .and_then(|mut bytes| {
            bytes.push(b'\n');
            atomic_write(&dir.join(METADATA), &bytes)
        });
    if let Err(error) = result {
        eprintln!("failed to write community template cache metadata: {error}");
    }
}

fn sync_manifest(info: &Info, dir: &Path, metadata: &mut Metadata) -> io::Result<()> {
    let path = dir.join(MANIFEST);
    let mut listing = Table::new();
    listing.insert("name".into(), Toml::String(info.display_name.clone()));
    if !info.category.is_empty() {
        listing.insert("category".into(), Toml::String(info.category.clone()));
    }
    let mut catalog = Table::new();
    catalog.insert(info.id.clone(), Toml::Table(listing));
    let mut root = Table::new();
    root.insert("catalog".into(), Toml::Table(catalog));
    root.insert(
        "templates".into(),
        Toml::Table(
            info.entries
                .iter()
                .map(|(id, table)| (id.clone(), Toml::Table(table.clone())))
                .collect(),
        ),
    );
    let desired = toml::to_string(&root).map_err(io::Error::other)?;
    match read_regular_file_bounded(&path, 4 * 1024 * 1024, false) {
        Ok(current) => {
            if current == desired.as_bytes() {
                metadata.sha256.insert(MANIFEST.into(), sha256(&current));
                return Ok(());
            }
            if !metadata
                .sha256
                .get(MANIFEST)
                .is_some_and(|old| sha256(&current) == *old)
                && !metadata
                    .md5
                    .get(MANIFEST)
                    .is_some_and(|old| legacy_md5(&current) == *old)
            {
                eprintln!("community template '{}' metadata has local edits or is untracked; preserving it", info.id);
                return Ok(());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    atomic_write(&path, desired.as_bytes())?;
    metadata
        .sha256
        .insert(MANIFEST.into(), sha256(desired.as_bytes()));
    Ok(())
}

fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".md5");
    name.into()
}

fn matches_digest(bytes: &[u8], sha: &str, digest: &str) -> bool {
    match digest.len() {
        32 => legacy_md5(bytes) == digest,
        64 => sha == digest,
        _ => false,
    }
}

fn download_needed(
    path: &Path,
    file: &CatalogFile,
    metadata: &mut Metadata,
) -> Option<Option<String>> {
    let current = match sha256_file(path) {
        Ok(digest) => digest,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _ = fs::remove_file(sidecar(path));
            return Some(None);
        }
        Err(error) => {
            eprintln!(
                "failed to checksum {}; preserving it: {error}",
                path.display()
            );
            return None;
        }
    };
    let legacy_path = sidecar(path);
    let bytes = (file.digest.len() == 32 || !metadata.sha256.contains_key(&file.name))
        .then(|| read_regular_file_bounded(path, 8 * 1024 * 1024, false).ok())
        .flatten();
    let matches_current = |digest: &str| {
        current == digest
            || bytes
                .as_ref()
                .is_some_and(|bytes| matches_digest(bytes, &current, digest))
    };
    let mut tracked = metadata
        .sha256
        .get(&file.name)
        .or_else(|| metadata.md5.get(&file.name))
        .map(String::as_str);
    let legacy = if tracked.is_none() {
        read_regular_file_bounded(&legacy_path, 4096, false)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    } else {
        None
    };
    let _ = fs::remove_file(legacy_path);
    let sidecar = legacy
        .as_deref()
        .and_then(|text| text.lines().next())
        .map(|line| line.trim().to_ascii_lowercase())
        .filter(|line| !line.is_empty());
    if let Some(digest) = sidecar.as_deref() {
        if !matches_current(digest) {
            eprintln!(
                "community template file {} has local edits; preserving it",
                path.display()
            );
            return None;
        }
        tracked = Some(digest);
    }
    let upstream_equal = !file.digest.is_empty() && matches_current(&file.digest);
    let was_tracked = tracked.is_some();
    let unchanged = tracked.is_some_and(matches_current);
    if unchanged || upstream_equal {
        metadata.sha256.insert(file.name.clone(), current.clone());
    }
    if unchanged && !upstream_equal && !file.digest.is_empty() {
        return Some(Some(current));
    }
    if !upstream_equal && !unchanged && (was_tracked || !file.digest.is_empty()) {
        eprintln!(
            "community template file {} has local edits or is untracked; preserving it",
            path.display()
        );
    }
    None
}

fn finish_job(job: &Job, bytes: &[u8]) -> io::Result<()> {
    let dir = &job.dir;
    let file = &job.file;
    let dest = dir.join(&file.name);
    if !safe_destination(dir, &file.name) {
        return Ok(());
    }
    let previous = match sha256_file(&dest) {
        Ok(digest) => Some(digest),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if previous != job.expected_previous {
        return Ok(());
    }
    let digest = sha256(bytes);
    if !file.digest.is_empty() && !matches_digest(bytes, &digest, &file.digest) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "download failed checksum validation",
        ));
    }
    atomic_write(&dest, bytes)?;
    if job.sync_mode {
        sync_mode(&dest, file.mode);
    }
    let _ = fs::remove_file(sidecar(&dest));
    let mut metadata = read_metadata(dir);
    metadata.sha256.insert(file.name.clone(), digest);
    write_metadata(dir, &metadata);
    Ok(())
}

fn sync_mode(path: &Path, mode: Option<u32>) {
    let Some(mode) = mode else { return };
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_file() && metadata.permissions().mode() & 0o7777 != mode {
        if let Err(error) = fs::set_permissions(path, fs::Permissions::from_mode(mode)) {
            eprintln!("failed to set mode for {}: {error}", path.display());
        }
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing cache parent"))?;
    fs::create_dir_all(parent)?;
    loop {
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".kaze-template-{}-{nonce}.tmp", std::process::id()));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?,
        };
        let result = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
}

pub(crate) fn legacy_md5(bytes: &[u8]) -> String {
    const SHIFT: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut hash: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let (chunks, remainder) = bytes.as_chunks::<64>();
    let mut tail = [0u8; 128];
    tail[..remainder.len()].copy_from_slice(remainder);
    tail[remainder.len()] = 0x80;
    let end = if remainder.len() < 56 { 64 } else { 128 };
    tail[end - 8..end].copy_from_slice(&(bytes.len() as u64).wrapping_mul(8).to_le_bytes());
    for block in chunks.iter().chain(tail[..end].as_chunks::<64>().0) {
        let mut words = [0; 16];
        for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        let [mut a, mut b, mut c, mut d] = hash;
        for (i, constant) in K.into_iter().enumerate() {
            let (f, j) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let next = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(constant)
                    .wrapping_add(words[j])
                    .rotate_left(SHIFT[i / 16][i % 4]),
            );
            [a, b, c, d] = [d, next, b, c];
        }
        for (h, v) in hash.iter_mut().zip([a, b, c, d]) {
            *h = h.wrapping_add(v);
        }
    }
    hex::encode(hash.map(u32::to_le_bytes).as_flattened())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn legacy_digests_cover_empty_and_multiple_blocks() {
        assert_eq!(legacy_md5(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            legacy_md5(
                b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"
            ),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    struct DownloadMock {
        requests: Mutex<Vec<(String, DownloadCallback)>>,
    }

    impl CommunityDownloads for DownloadMock {
        fn download(&self, url: String, complete: DownloadCallback) {
            self.requests
                .lock()
                .expect("download queue")
                .push((url, complete));
        }
    }

    impl DownloadMock {
        fn complete(&self, suffix: &str, value: Vec<u8>) {
            let mut queue = self.requests.lock().expect("download queue");
            let index = queue
                .iter()
                .position(|(url, _)| url.ends_with(suffix))
                .expect("matching download");
            let (_, complete) = queue.remove(index);
            drop(queue);
            complete(Ok(value));
        }
    }

    #[test]
    fn sync_validates_downloads_preserves_edits_and_reads_listing() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let downloads = Arc::new(DownloadMock {
            requests: Mutex::default(),
        });
        let service = CommunityTemplateService::with_cache_dir(
            dir.path().to_owned(),
            downloads.clone(),
            Arc::new(|task| task()),
        );
        let ready = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&ready);
        service.set_ready_callback(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        let catalog = |digest: &str| {
            serde_json::to_vec(&serde_json::json!({"templates": [{
            "name": "example", "displayName": "Example", "category": "App",
            "files": [{"name": "nested/my template", "md5": digest, "mode": "0750"}],
            "templates": {"render": {"inputPath": "nested/my template", "outputPath": ["one", 2, "two"]}}
        }]})).expect("catalog")
        };
        service.sync(true, &["example".into()]);
        downloads.complete("/templates", catalog(&legacy_md5(b"template")));
        downloads.complete("nested/my%20template", b"template".to_vec());
        assert_eq!(ready.load(Ordering::Relaxed), 2);
        let file = dir.path().join("example/nested/my template");
        assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o750);
        assert_eq!(
            service.available_templates()[0].output_paths,
            ["one", "two"]
        );
        service.sync(true, &["example".into()]);
        downloads.complete("/templates", catalog(&legacy_md5(b"update")));
        downloads.complete("nested/my%20template", b"bad body".to_vec());
        assert_eq!(fs::read(&file)?, b"template");
        fs::write(&file, b"local edit")?;
        service.sync(true, &["example".into()]);
        downloads.complete("/templates", catalog(&legacy_md5(b"update")));
        assert!(downloads.requests.lock().expect("queue").is_empty());
        assert_eq!(fs::read(file)?, b"local edit");
        Ok(())
    }

    #[test]
    fn stale_catalog_cannot_publish_after_disable() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let downloads = Arc::new(DownloadMock {
            requests: Mutex::default(),
        });
        let service = CommunityTemplateService::with_cache_dir(
            dir.path().to_owned(),
            downloads.clone(),
            Arc::new(|task| task()),
        );
        service.sync(true, &[]);
        service.sync(false, &[]);
        downloads.complete("/templates", br#"[{"name":"example"}]"#.to_vec());
        assert!(!dir.path().join("catalog.json").exists());
        assert!(!is_safe_community_template_id(".."));
        assert!(!safe_relative_path("nested/../outside"));
        Ok(())
    }
}
