use crate::freedesktop_key_file::parse_key_file;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const SVG_EXTENSION: &str = ".svg";
const PNG_EXTENSION: &str = ".png";
const CACHE_SVG_FLAG: u16 = 1 << 1;
const CACHE_PNG_FLAG: u16 = 1 << 2;
const CACHE_FILE_NAME: &str = "icon-theme.cache";
const CACHE_MAJOR_VERSION: u16 = 1;
const CACHE_MINOR_VERSION: u16 = 0;
const CACHE_NO_ENTRY: u32 = 0xFFFF_FFFF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconSearchDir {
    pub path: String,
    pub size: i32,
    pub scalable: bool,
    pub theme: String,
    pub min_size: i32,
    pub max_size: i32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IconThemeWatchPaths {
    pub base_dirs: Vec<String>,
    pub theme_roots: Vec<String>,
    pub icon_dirs: Vec<String>,
    pub settings_files: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResolvedIcon {
    pub path: String,
    pub symbolic: bool,
}

#[derive(Debug, Clone)]
pub struct IconThemeCache {
    data: Vec<u8>,
    mtime: SystemTime,
    directories: Vec<String>,
}

impl IconThemeCache {
    pub fn from_bytes(data: Vec<u8>, mtime: SystemTime) -> Option<Self> {
        let mut cache = Self {
            data,
            mtime,
            directories: Vec::new(),
        };
        if cache.read16(0)? != CACHE_MAJOR_VERSION || cache.read16(2)? != CACHE_MINOR_VERSION {
            return None;
        }
        if !cache.read_directories() {
            return None;
        }
        Some(cache)
    }

    pub fn load(theme_root: &Path) -> Option<Arc<Self>> {
        let cache_path = fs::canonicalize(theme_root.join(CACHE_FILE_NAME)).ok()?;
        let root = fs::canonicalize(theme_root).ok()?;
        if cache_path.parent()? != root.as_path() {
            return None;
        }
        let mtime = fs::metadata(&cache_path).ok()?.modified().ok()?;
        let data = fs::read(&cache_path).ok()?;
        Self::from_bytes(data, mtime).map(Arc::new)
    }

    pub fn mtime(&self) -> SystemTime {
        self.mtime
    }

    pub fn directory_index(&self, subdir: &str) -> Option<u16> {
        self.directories
            .iter()
            .position(|dir| dir == subdir)
            .and_then(|idx| u16::try_from(idx).ok())
    }

    pub fn has_image(&self, icon_name: &str, directory: u16, format_flag: u16) -> bool {
        let Some(table) = self.read32(4).map(|v| v as usize) else {
            return false;
        };
        let Some(buckets) = self.read32(table) else {
            return false;
        };
        if buckets == 0 {
            return false;
        }
        let bucket = (Self::name_hash(icon_name) % buckets) as usize;
        let mut entry = self.read32(table + 4 * (1 + bucket));
        let mut steps = 0usize;
        while let Some(offset) = entry {
            if offset == CACHE_NO_ENTRY || steps >= self.data.len() {
                break;
            }
            let pos = offset as usize;
            if let Some(name_offset) = self.read32(pos + 4) {
                if self.string_at(name_offset as usize) == Some(icon_name) {
                    return (self.image_flags(pos, directory).unwrap_or(0) & format_flag) != 0;
                }
            }
            entry = self.read32(pos);
            steps += 1;
        }
        false
    }

    fn name_hash(name: &str) -> u32 {
        let mut hash: u32 = 0;
        for &byte in name.as_bytes() {
            let signed = byte as i8 as i32 as u32;
            hash = hash.wrapping_shl(5).wrapping_sub(hash).wrapping_add(signed);
        }
        hash
    }

    fn read_directories(&mut self) -> bool {
        let Some(list) = self.read32(8).map(|v| v as usize) else {
            return false;
        };
        let Some(count) = self.read32(list) else {
            return false;
        };
        if count as usize > usize::from(u16::MAX) + 1 {
            return false;
        }
        let mut dirs = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let Some(name_offset) = self.read32(list + 4 * (i + 1)) else {
                return false;
            };
            let Some(name) = self.string_at(name_offset as usize) else {
                return false;
            };
            dirs.push(name.to_string());
        }
        self.directories = dirs;
        true
    }

    fn image_flags(&self, entry: usize, directory: u16) -> Option<u16> {
        let images = self.read32(entry + 8)? as usize;
        let count = self.read32(images)? as usize;
        for i in 0..count {
            let image = images + 4 + 8 * i;
            let image_dir = self.read16(image)?;
            if image_dir == directory {
                return self.read16(image + 2);
            }
        }
        None
    }

    fn read16(&self, offset: usize) -> Option<u16> {
        let bytes = self.data.get(offset..offset.checked_add(2)?)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn read32(&self, offset: usize) -> Option<u32> {
        let bytes = self.data.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn string_at(&self, offset: usize) -> Option<&str> {
        let slice = self.data.get(offset..)?;
        let nul = slice.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&slice[..nul]).ok()
    }
}

struct IconDirIndex {
    cache: Option<Arc<IconThemeCache>>,
    cache_directory: u16,
    entry_hashes: Vec<u64>,
}

struct IconThemeRoot {
    cache: Option<Arc<IconThemeCache>>,
    entry_hashes: Vec<u64>,
}

#[derive(Debug, Default, Clone)]
struct IconThemePlan {
    base_dirs: Vec<String>,
    theme_roots: Vec<String>,
    search_dirs: Vec<IconSearchDir>,
    pixmap_dirs: Vec<String>,
    active_theme: String,
    follows_color_scheme: bool,
    plan_signature: String,
    content_signature: String,
}

struct IconThemeState {
    initialized: bool,
    generation: u64,
    plan: Arc<IconThemePlan>,
    dir_indexes: Vec<Option<Arc<IconDirIndex>>>,
    theme_roots: HashMap<String, Arc<IconThemeRoot>>,
    index_epoch: u64,
}

impl Default for IconThemeState {
    fn default() -> Self {
        Self {
            initialized: false,
            generation: 1,
            plan: Arc::new(IconThemePlan::default()),
            dir_indexes: Vec::new(),
            theme_roots: HashMap::new(),
            index_epoch: 0,
        }
    }
}

fn icon_theme_state() -> &'static Mutex<IconThemeState> {
    static STATE: OnceLock<Mutex<IconThemeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(IconThemeState::default()))
}

fn hash_name(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

fn trim_and_unquote(value: &str) -> String {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !value.is_empty() && !values.contains(&value) {
        values.push(value);
    }
}

fn push_unique_dir(dirs: &mut Vec<IconSearchDir>, dir: IconSearchDir) {
    if !dir.path.is_empty() && !dirs.iter().any(|existing| existing.path == dir.path) {
        dirs.push(dir);
    }
}

fn size_from_dir_name(dir_name: &str) -> i32 {
    if dir_name.contains("scalable") {
        return 0;
    }
    let mut size = 0i32;
    for ch in dir_name.chars() {
        if let Some(digit) = ch.to_digit(10) {
            size = size * 10 + digit as i32;
        } else if size > 0 {
            break;
        }
    }
    size
}

fn is_symbolic_icon_name(mut name: &str) -> bool {
    if let Some(idx) = name.rfind('/') {
        name = &name[idx + 1..];
    }
    name.ends_with("-symbolic")
        || name.ends_with("-symbolic.svg")
        || name.ends_with("-symbolic.SVG")
        || name.ends_with("-symbolic.png")
        || name.ends_with("-symbolic.PNG")
}

fn split_list(value: &str, separator: char) -> Vec<String> {
    value
        .split(separator)
        .map(trim_and_unquote)
        .filter(|part| !part.is_empty())
        .collect()
}

fn xdg_data_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|path| !path.is_empty())
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|home| !home.is_empty())
                .map(|home| format!("{home}/.local/share"))
        });
    if let Some(path) = data_home {
        push_unique(&mut dirs, path);
    }
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        if !data_dirs.is_empty() {
            for dir in split_list(&data_dirs, ':') {
                push_unique(&mut dirs, dir);
            }
            return dirs;
        }
    }
    push_unique(&mut dirs, "/usr/local/share".to_string());
    push_unique(&mut dirs, "/usr/share".to_string());
    dirs
}

fn icon_base_dirs(data_dirs: &[String], home: Option<&str>) -> Vec<String> {
    let mut roots = Vec::new();
    if let Some(first) = data_dirs.first() {
        push_unique(&mut roots, format!("{first}/icons"));
    }
    if let Some(home) = home {
        if !home.is_empty() {
            push_unique(&mut roots, format!("{home}/.icons"));
        }
    }
    for data_dir in data_dirs.iter().skip(usize::from(!data_dirs.is_empty())) {
        push_unique(&mut roots, format!("{data_dir}/icons"));
    }
    roots
}

fn pixmap_dirs(data_dirs: &[String]) -> Vec<String> {
    let mut roots = Vec::new();
    for data_dir in data_dirs {
        push_unique(&mut roots, format!("{data_dir}/pixmaps"));
    }
    roots
}

fn read_gtk_theme_candidates(home: Option<&str>) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(theme) = std::env::var("KAZE_SHELL_ICON_THEME") {
        let trimmed = trim_and_unquote(&theme);
        if !trimmed.is_empty() {
            candidates.push(trimmed);
        }
    }
    if let Some(home) = home {
        for suffix in [
            "/.config/gtk-3.0/settings.ini",
            "/.config/gtk-4.0/settings.ini",
        ] {
            let path = PathBuf::from(format!("{home}{suffix}"));
            if let Ok(parsed) = parse_key_file(&path) {
                if let Some(value) = parsed.file.value("Settings", "gtk-icon-theme-name") {
                    let theme = trim_and_unquote(value);
                    if !theme.is_empty() {
                        candidates.push(theme);
                    }
                }
            }
        }
    }
    candidates
}

fn theme_follows_color_scheme(base_dirs: &[String], theme_name: &str) -> bool {
    for base in base_dirs {
        let path = Path::new(base).join(theme_name).join("index.theme");
        if let Ok(parsed) = parse_key_file(&path) {
            return parsed.file.value("Icon Theme", "FollowsColorScheme") == Some("true");
        }
    }
    false
}

fn parse_index_theme(theme_root: &str) -> (Vec<IconSearchDir>, Vec<String>) {
    let index_path = Path::new(theme_root).join("index.theme");
    let Ok(parsed) = parse_key_file(&index_path) else {
        return (Vec::new(), Vec::new());
    };

    #[derive(Clone)]
    struct DirEntry {
        size: i32,
        max_size: i32,
        min_size: i32,
        threshold: i32,
        kind: String,
        scalable: bool,
    }

    let mut dir_names = Vec::new();
    let mut inherits = Vec::new();
    let mut dir_map: HashMap<String, DirEntry> = HashMap::new();

    if let Some(directories) = parsed.file.value("Icon Theme", "Directories") {
        for name in split_list(directories, ',') {
            dir_names.push(name.clone());
            dir_map.insert(
                name,
                DirEntry {
                    size: 0,
                    max_size: 0,
                    min_size: 0,
                    threshold: 2,
                    kind: "Threshold".to_string(),
                    scalable: false,
                },
            );
        }
    }
    if let Some(inherited) = parsed.file.value("Icon Theme", "Inherits") {
        inherits = split_list(inherited, ',');
    }

    for name in &dir_names {
        let Some(section) = parsed.file.section(name) else {
            continue;
        };
        let Some(entry) = dir_map.get_mut(name) else {
            continue;
        };
        if let Some(v) = section.get("Size").and_then(|s| s.parse::<i32>().ok()) {
            entry.size = v;
        }
        if let Some(v) = section.get("Type") {
            entry.kind = v.clone();
            entry.scalable = entry.kind == "Scalable" || entry.kind == "Threshold";
        }
        if let Some(v) = section.get("MaxSize").and_then(|s| s.parse::<i32>().ok()) {
            entry.max_size = v;
        }
        entry.min_size = entry.size;
        if let Some(v) = section.get("MinSize").and_then(|s| s.parse::<i32>().ok()) {
            entry.min_size = v;
        }
        if let Some(v) = section.get("Threshold").and_then(|s| s.parse::<i32>().ok()) {
            entry.threshold = v.max(0);
        }
    }

    dir_names.sort_by(|a, b| {
        let da = &dir_map[a];
        let db = &dir_map[b];
        db.scalable
            .cmp(&da.scalable)
            .then_with(|| db.max_size.cmp(&da.max_size))
            .then_with(|| db.size.cmp(&da.size))
    });

    let mut sorted = Vec::with_capacity(dir_names.len());
    for name in dir_names {
        let entry = &dir_map[&name];
        let (min_size, max_size) = if entry.kind == "Threshold" {
            (
                (entry.size - entry.threshold).max(1),
                entry.size + entry.threshold,
            )
        } else if entry.kind == "Scalable" {
            (
                entry.min_size,
                if entry.max_size > 0 {
                    entry.max_size
                } else {
                    entry.size
                },
            )
        } else {
            (entry.size, entry.size)
        };
        sorted.push(IconSearchDir {
            path: name,
            size: entry.size,
            scalable: entry.scalable,
            theme: String::new(),
            min_size,
            max_size: max_size.max(min_size),
        });
    }

    (sorted, inherits)
}

fn build_theme_search_paths(
    theme_name: &str,
    base_dirs: &[String],
    visited: &mut BTreeSet<String>,
    theme_roots: &mut Vec<String>,
    search_dirs: &mut Vec<IconSearchDir>,
) {
    if !visited.insert(theme_name.to_string()) {
        return;
    }

    let mut roots = Vec::new();
    let mut dirs = Vec::new();
    let mut parents = Vec::new();
    for base in base_dirs {
        let theme_root = format!("{base}/{theme_name}");
        if !Path::new(&theme_root).is_dir() {
            continue;
        }
        push_unique(theme_roots, theme_root.clone());
        roots.push(theme_root.clone());
        if dirs.is_empty() {
            let (parsed_dirs, inherits) = parse_index_theme(&theme_root);
            if !parsed_dirs.is_empty() {
                dirs = parsed_dirs;
                parents = inherits;
            } else {
                for parent in inherits {
                    push_unique(&mut parents, parent);
                }
            }
        }
    }

    for theme_root in &roots {
        if dirs.is_empty() {
            for suffix in [
                "/scalable/apps/",
                "/512x512/apps/",
                "/256x256/apps/",
                "/128x128/apps/",
                "/64x64/apps/",
                "/48x48/apps/",
                "/32x32/apps/",
                "/",
            ] {
                let sz = size_from_dir_name(suffix);
                push_unique_dir(
                    search_dirs,
                    IconSearchDir {
                        path: format!("{theme_root}{suffix}"),
                        size: sz,
                        scalable: suffix.contains("scalable"),
                        theme: theme_name.to_string(),
                        min_size: sz,
                        max_size: sz,
                    },
                );
            }
        } else {
            for dir in &dirs {
                push_unique_dir(
                    search_dirs,
                    IconSearchDir {
                        path: format!("{theme_root}/{}/", dir.path),
                        size: dir.size,
                        scalable: dir.scalable,
                        theme: theme_name.to_string(),
                        min_size: dir.min_size,
                        max_size: dir.max_size,
                    },
                );
            }
        }
    }

    for parent in parents {
        build_theme_search_paths(&parent, base_dirs, visited, theme_roots, search_dirs);
    }
}

fn append_path_identity(signature: &mut String, kind: &str, path: &str) {
    signature.push_str(kind);
    signature.push_str(path);
    signature.push(':');
    match fs::canonicalize(path) {
        Ok(canonical) => signature.push_str(&canonical.to_string_lossy()),
        Err(_) => signature.push_str("missing"),
    }
    signature.push('\n');
}

fn plan_signature_for(plan: &IconThemePlan) -> String {
    let mut signature = plan.active_theme.clone();
    signature.push_str(if plan.follows_color_scheme {
        "\nfollows-color-scheme\n"
    } else {
        "\n"
    });
    for root in &plan.base_dirs {
        append_path_identity(&mut signature, "base:", root);
    }
    for root in &plan.theme_roots {
        append_path_identity(&mut signature, "theme:", root);
    }
    for dir in &plan.search_dirs {
        signature.push_str(&format!(
            "search:{}:{}:{}:{}:{}:{}\n",
            dir.path,
            dir.size,
            if dir.scalable { "scalable" } else { "fixed" },
            dir.theme,
            dir.min_size,
            dir.max_size
        ));
    }
    for dir in &plan.pixmap_dirs {
        append_path_identity(&mut signature, "pixmap:", dir);
    }
    signature
}

fn content_signature_for(plan: &IconThemePlan) -> String {
    let mut signature = String::new();
    let mut append_dir = |path: &str| {
        signature.push_str(path);
        signature.push(':');
        match fs::metadata(path).and_then(|m| m.modified()) {
            Ok(modified) => {
                let nanos = modified
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                signature.push_str(&nanos.to_string());
            }
            Err(_) => signature.push_str("missing"),
        }
        signature.push('\n');
    };
    for dir in &plan.search_dirs {
        append_dir(&dir.path);
    }
    for dir in &plan.base_dirs {
        append_dir(dir);
    }
    for dir in &plan.pixmap_dirs {
        append_dir(dir);
    }
    signature
}

fn build_theme_plan_from(
    base_dirs: Vec<String>,
    pixmap_dirs: Vec<String>,
    candidates: &[String],
) -> IconThemePlan {
    let mut plan = IconThemePlan {
        base_dirs,
        pixmap_dirs,
        ..IconThemePlan::default()
    };
    let mut visited = BTreeSet::new();
    for candidate in candidates {
        let exists = plan
            .base_dirs
            .iter()
            .any(|base| Path::new(base).join(candidate).is_dir());
        if exists {
            plan.active_theme = candidate.clone();
            plan.follows_color_scheme = theme_follows_color_scheme(&plan.base_dirs, candidate);
            build_theme_search_paths(
                candidate,
                &plan.base_dirs,
                &mut visited,
                &mut plan.theme_roots,
                &mut plan.search_dirs,
            );
            break;
        }
    }
    build_theme_search_paths(
        "hicolor",
        &plan.base_dirs,
        &mut visited,
        &mut plan.theme_roots,
        &mut plan.search_dirs,
    );
    plan.plan_signature = plan_signature_for(&plan);
    plan.content_signature = content_signature_for(&plan);
    plan
}

fn build_theme_plan() -> IconThemePlan {
    let data_dirs = xdg_data_dirs();
    let home = std::env::var("HOME").ok();
    let base_dirs = icon_base_dirs(&data_dirs, home.as_deref());
    let pixmaps = pixmap_dirs(&data_dirs);
    let candidates = read_gtk_theme_candidates(home.as_deref());
    build_theme_plan_from(base_dirs, pixmaps, &candidates)
}

fn start_generation_locked(state: &mut IconThemeState) {
    state.generation += 1;
    state.dir_indexes.clear();
    state.theme_roots.clear();
}

fn ensure_theme_state_locked(state: &mut IconThemeState) {
    if !state.initialized {
        state.plan = Arc::new(build_theme_plan());
        state.initialized = true;
    }
}

fn update_theme_state_locked(state: &mut IconThemeState, include_content_changes: bool) -> bool {
    let next = Arc::new(build_theme_plan());
    if !state.initialized {
        state.plan = next;
        state.initialized = true;
        return false;
    }
    let changed = next.plan_signature != state.plan.plan_signature
        || (include_content_changes && next.content_signature != state.plan.content_signature);
    state.plan = next;
    if changed {
        start_generation_locked(state);
    }
    changed
}

fn list_entry_hashes(path: &str) -> Vec<u64> {
    let mut hashes = Vec::new();
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                hashes.push(hash_name(name));
            }
        }
        hashes.sort_unstable();
    }
    hashes
}

fn build_dir_index_for_plan(
    dir: &IconSearchDir,
    base_dirs: &[String],
    root_cache: Option<(&Mutex<IconThemeState>, u64)>,
) -> Arc<IconDirIndex> {
    if let Some(base) = base_dirs
        .iter()
        .find(|base_dir| dir.path.starts_with(&format!("{base_dir}/{}/", dir.theme)))
    {
        let theme_root = format!("{base}/{}", dir.theme);
        let root = match root_cache {
            Some((state_mutex, generation)) => {
                shared_theme_root(state_mutex, generation, &theme_root)
            }
            None => Arc::new(IconThemeRoot {
                cache: IconThemeCache::load(Path::new(&theme_root)),
                entry_hashes: list_entry_hashes(&theme_root),
            }),
        };
        let mut subdir = &dir.path[theme_root.len() + 1..];
        if let Some(stripped) = subdir.strip_suffix('/') {
            subdir = stripped;
        }
        if subdir.is_empty() {
            return Arc::new(IconDirIndex {
                cache: None,
                cache_directory: 0,
                entry_hashes: root.entry_hashes.clone(),
            });
        }
        let top_level = subdir.split('/').next().unwrap_or("");
        if !top_level.is_empty()
            && root
                .entry_hashes
                .binary_search(&hash_name(top_level))
                .is_err()
        {
            return Arc::new(IconDirIndex {
                cache: None,
                cache_directory: 0,
                entry_hashes: Vec::new(),
            });
        }
        if let Some(cache) = root.cache.as_ref() {
            let Ok(dir_time) = fs::metadata(&dir.path).and_then(|m| m.modified()) else {
                return Arc::new(IconDirIndex {
                    cache: None,
                    cache_directory: 0,
                    entry_hashes: Vec::new(),
                });
            };
            if dir_time <= cache.mtime() {
                if let Some(cache_directory) = cache.directory_index(subdir) {
                    return Arc::new(IconDirIndex {
                        cache: Some(Arc::clone(cache)),
                        cache_directory,
                        entry_hashes: Vec::new(),
                    });
                }
                return Arc::new(IconDirIndex {
                    cache: None,
                    cache_directory: 0,
                    entry_hashes: Vec::new(),
                });
            }
        }
    }
    Arc::new(IconDirIndex {
        cache: None,
        cache_directory: 0,
        entry_hashes: list_entry_hashes(&dir.path),
    })
}

fn shared_theme_root(
    state_mutex: &Mutex<IconThemeState>,
    generation: u64,
    theme_root: &str,
) -> Arc<IconThemeRoot> {
    let epoch = {
        let state = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = state.theme_roots.get(theme_root) {
            return Arc::clone(existing);
        }
        state.index_epoch
    };
    let root = Arc::new(IconThemeRoot {
        cache: IconThemeCache::load(Path::new(theme_root)),
        entry_hashes: list_entry_hashes(theme_root),
    });
    let mut state = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
    if state.generation != generation || state.index_epoch != epoch {
        return root;
    }
    Arc::clone(
        state
            .theme_roots
            .entry(theme_root.to_string())
            .or_insert(root),
    )
}

fn is_status_vector_path(path: &str) -> bool {
    path.ends_with(".svg") && (path.contains("/status/") || path.contains("/panel/"))
}

pub struct IconResolver {
    cache: HashMap<String, String>,
    symbolic_preferred_cache: HashMap<String, ResolvedIcon>,
    missing_cache: HashSet<String>,
    dir_indexes: Vec<Option<Arc<IconDirIndex>>>,
    plan: Arc<IconThemePlan>,
    generation: u64,
    cache_missing: bool,
    isolated: bool,
}

impl Default for IconResolver {
    fn default() -> Self {
        Self::new(false)
    }
}

impl IconResolver {
    pub fn new(cache_missing: bool) -> Self {
        let mut resolver = Self {
            cache: HashMap::new(),
            symbolic_preferred_cache: HashMap::new(),
            missing_cache: HashSet::new(),
            dir_indexes: Vec::new(),
            plan: Arc::new(IconThemePlan::default()),
            generation: 0,
            cache_missing,
            isolated: false,
        };
        resolver.rebuild();
        resolver
    }

    pub fn with_sources(
        base_dirs: Vec<String>,
        pixmap_dirs: Vec<String>,
        theme_candidates: &[String],
        cache_missing: bool,
    ) -> Self {
        let plan = Arc::new(build_theme_plan_from(
            base_dirs,
            pixmap_dirs,
            theme_candidates,
        ));
        let dir_count = plan.search_dirs.len();
        Self {
            cache: HashMap::new(),
            symbolic_preferred_cache: HashMap::new(),
            missing_cache: HashSet::new(),
            dir_indexes: vec![None; dir_count],
            plan,
            generation: 1,
            cache_missing,
            isolated: true,
        }
    }

    pub fn check_theme_changed() -> bool {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        update_theme_state_locked(&mut state, true)
    }

    pub fn check_theme_plan_changed() -> bool {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        update_theme_state_locked(&mut state, false)
    }

    pub fn invalidate_theme_content() {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        state.plan = Arc::new(build_theme_plan());
        state.initialized = true;
        start_generation_locked(&mut state);
    }

    pub fn theme_watch_paths() -> IconThemeWatchPaths {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        ensure_theme_state_locked(&mut state);
        let mut icon_dirs = state.plan.pixmap_dirs.clone();
        for dir in &state.plan.search_dirs {
            push_unique(&mut icon_dirs, dir.path.clone());
        }
        let mut settings_files = Vec::new();
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                settings_files.push(format!("{home}/.config/gtk-3.0/settings.ini"));
                settings_files.push(format!("{home}/.config/gtk-4.0/settings.ini"));
            }
        }
        IconThemeWatchPaths {
            base_dirs: state.plan.base_dirs.clone(),
            theme_roots: state.plan.theme_roots.clone(),
            icon_dirs,
            settings_files,
        }
    }

    pub fn theme_generation() -> u64 {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        ensure_theme_state_locked(&mut state);
        state.generation
    }

    pub fn active_theme_name() -> String {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        ensure_theme_state_locked(&mut state);
        state.plan.active_theme.clone()
    }

    pub fn color_scheme_theme_roots() -> Vec<String> {
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        ensure_theme_state_locked(&mut state);
        if state.plan.follows_color_scheme {
            state.plan.theme_roots.clone()
        } else {
            Vec::new()
        }
    }

    pub fn active_theme(&self) -> &str {
        &self.plan.active_theme
    }

    pub fn follows_color_scheme(&self) -> bool {
        self.plan.follows_color_scheme
    }

    fn rebuild(&mut self) {
        if self.isolated {
            return;
        }
        let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
        ensure_theme_state_locked(&mut state);
        self.plan = Arc::clone(&state.plan);
        self.cache.clear();
        self.symbolic_preferred_cache.clear();
        self.missing_cache.clear();
        self.dir_indexes = vec![None; self.plan.search_dirs.len()];
        self.generation = state.generation;
    }

    fn ensure_fresh(&mut self) {
        if !self.isolated && self.generation != Self::theme_generation() {
            self.rebuild();
        }
    }

    pub fn resolve(&mut self, icon_name: &str, target_size: i32) -> String {
        if icon_name.is_empty() {
            return String::new();
        }
        self.ensure_fresh();
        let key = format!("{icon_name}\x1f{}", target_size.max(0));
        if let Some(cached) = self.cache.get(&key) {
            if !icon_name.starts_with('/') || Path::new(cached).exists() {
                return cached.clone();
            }
            self.cache.remove(&key);
        }
        let can_cache_missing = self.cache_missing && !icon_name.starts_with('/');
        if can_cache_missing && self.missing_cache.contains(&key) {
            return String::new();
        }
        let icon = self.find_icon(icon_name, target_size);
        if icon.is_empty() {
            if can_cache_missing {
                self.missing_cache.insert(key);
            }
            return String::new();
        }
        self.cache.insert(key, icon.clone());
        icon
    }

    pub fn resolve_symbolic_preferred(
        &mut self,
        icon_name: &str,
        target_size: i32,
    ) -> ResolvedIcon {
        if icon_name.is_empty() {
            return ResolvedIcon::default();
        }
        self.ensure_fresh();
        let normalized_size = target_size.max(0);
        let cacheable = !icon_name.starts_with('/');
        let key = format!("{icon_name}\x1f{normalized_size}");
        if cacheable {
            if let Some(cached) = self.symbolic_preferred_cache.get(&key) {
                return cached.clone();
            }
        }

        let mut result = ResolvedIcon::default();
        let explicit_symbolic = is_symbolic_icon_name(icon_name);
        if !explicit_symbolic && cacheable {
            let symbolic_name = format!("{icon_name}-symbolic");
            let symbolic = self.resolve(&symbolic_name, normalized_size);
            if !symbolic.is_empty() {
                result = ResolvedIcon {
                    path: symbolic,
                    symbolic: true,
                };
            }
        }

        if result.path.is_empty() {
            let resolved = self.resolve(icon_name, normalized_size);
            if !resolved.is_empty() {
                result = ResolvedIcon {
                    path: resolved,
                    symbolic: explicit_symbolic,
                };
            } else if explicit_symbolic && cacheable {
                if let Some(regular_name) = icon_name.strip_suffix("-symbolic") {
                    let regular = self.resolve(regular_name, normalized_size);
                    if !regular.is_empty() {
                        result = ResolvedIcon {
                            path: regular,
                            symbolic: false,
                        };
                    }
                }
            }
        }

        if cacheable && !result.path.is_empty() {
            self.symbolic_preferred_cache.insert(key, result.clone());
        }
        result
    }

    pub fn resolve_status_vector(&mut self, icon_name: &str, target_size: i32) -> String {
        if icon_name.is_empty() {
            return String::new();
        }
        let target_size = target_size.max(1);
        let normal = self.resolve(icon_name, target_size);
        if !is_status_vector_path(&normal) {
            return String::new();
        }
        if icon_name.starts_with('/') {
            return normal;
        }
        let Some(owner) = self
            .plan
            .search_dirs
            .iter()
            .find(|dir| format!("{}{icon_name}.svg", dir.path) == normal)
        else {
            return normal;
        };
        let owner_theme = owner.theme.clone();
        let mut best = normal;
        let mut best_distance = i32::MAX;
        let mut best_nominal_distance = i32::MAX;

        for dir in &self.plan.search_dirs {
            if dir.theme != owner_theme {
                continue;
            }
            let path = format!("{}{icon_name}.svg", dir.path);
            if !is_status_vector_path(&path) || !Path::new(&path).exists() {
                continue;
            }
            let distance = if dir.size > 0 {
                0.max(dir.min_size - target_size)
                    .max(target_size - dir.max_size)
            } else {
                i32::MAX
            };
            let nominal_distance = if dir.size > 0 {
                (dir.size - target_size).abs()
            } else {
                i32::MAX
            };
            if distance < best_distance
                || (distance == best_distance && nominal_distance < best_nominal_distance)
            {
                best = path;
                best_distance = distance;
                best_nominal_distance = nominal_distance;
            }
        }
        best
    }

    pub fn invalidate_missing_cache(&mut self) {
        self.missing_cache.clear();
        self.symbolic_preferred_cache.clear();
        self.dir_indexes = vec![None; self.plan.search_dirs.len()];
        if !self.isolated {
            let mut state = icon_theme_state().lock().unwrap_or_else(|e| e.into_inner());
            if state.generation == self.generation {
                state.dir_indexes.clear();
                state.theme_roots.clear();
                state.index_epoch += 1;
            }
        }
    }

    fn dir_index(&mut self, search_dir: usize) -> Arc<IconDirIndex> {
        if let Some(existing) = self.dir_indexes[search_dir].as_ref() {
            return Arc::clone(existing);
        }
        if self.isolated {
            let index = build_dir_index_for_plan(
                &self.plan.search_dirs[search_dir],
                &self.plan.base_dirs,
                None,
            );
            self.dir_indexes[search_dir] = Some(Arc::clone(&index));
            return index;
        }
        let state_mutex = icon_theme_state();
        let epoch = {
            let state = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
            if state.generation == self.generation {
                if let Some(Some(existing)) = state.dir_indexes.get(search_dir) {
                    let cloned = Arc::clone(existing);
                    self.dir_indexes[search_dir] = Some(Arc::clone(&cloned));
                    return cloned;
                }
            }
            state.index_epoch
        };
        let mut index = build_dir_index_for_plan(
            &self.plan.search_dirs[search_dir],
            &self.plan.base_dirs,
            Some((state_mutex, self.generation)),
        );
        {
            let mut state = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
            if state.generation == self.generation && state.index_epoch == epoch {
                let count = state.plan.search_dirs.len();
                state.dir_indexes.resize(count, None);
                if let Some(existing) = state.dir_indexes[search_dir].as_ref() {
                    index = Arc::clone(existing);
                } else {
                    state.dir_indexes[search_dir] = Some(Arc::clone(&index));
                }
            }
        }
        self.dir_indexes[search_dir] = Some(Arc::clone(&index));
        index
    }

    fn dir_has_icon(&mut self, search_dir: usize, name: &str, extension: &str) -> bool {
        let dir_path = self.plan.search_dirs[search_dir].path.clone();
        if name.contains('/') {
            return Path::new(&format!("{dir_path}{name}{extension}")).exists();
        }
        let index = self.dir_index(search_dir);
        let listed = if let Some(cache) = index.cache.as_ref() {
            let flag = if extension == SVG_EXTENSION {
                CACHE_SVG_FLAG
            } else {
                CACHE_PNG_FLAG
            };
            cache.has_image(name, index.cache_directory, flag)
        } else if !index.entry_hashes.is_empty() {
            let file_name = format!("{name}{extension}");
            index
                .entry_hashes
                .binary_search(&hash_name(&file_name))
                .is_ok()
        } else {
            false
        };
        listed && Path::new(&format!("{dir_path}{name}{extension}")).exists()
    }

    fn find_icon(&mut self, name: &str, target_size: i32) -> String {
        if name.starts_with('/') {
            return if Path::new(name).exists() {
                name.to_string()
            } else {
                String::new()
            };
        }

        let dir_count = self.plan.search_dirs.len();
        if target_size <= 0 {
            for i in 0..dir_count {
                let dir_path = self.plan.search_dirs[i].path.clone();
                for ext in [SVG_EXTENSION, PNG_EXTENSION] {
                    if self.dir_has_icon(i, name, ext) {
                        return format!("{dir_path}{name}{ext}");
                    }
                }
            }
        } else {
            let mut best = String::new();
            let mut current_theme = String::new();
            let mut best_size = 0i32;
            let mut best_is_upscale = true;

            for i in 0..dir_count {
                let (dir_path, dir_theme, dir_size) = {
                    let dir = &self.plan.search_dirs[i];
                    (dir.path.clone(), dir.theme.clone(), dir.size)
                };
                if dir_theme != current_theme {
                    if !best.is_empty() {
                        return best;
                    }
                    current_theme = dir_theme;
                }
                if self.dir_has_icon(i, name, SVG_EXTENSION) {
                    return format!("{dir_path}{name}{SVG_EXTENSION}");
                }
                if !self.dir_has_icon(i, name, PNG_EXTENSION) {
                    continue;
                }
                let png = format!("{dir_path}{name}{PNG_EXTENSION}");
                let is_upscale = dir_size < target_size;
                let better = if best.is_empty() {
                    true
                } else if best_is_upscale != is_upscale {
                    !is_upscale
                } else if is_upscale {
                    dir_size > best_size
                } else {
                    dir_size < best_size
                };
                if better {
                    best = png;
                    best_size = dir_size;
                    best_is_upscale = is_upscale;
                }
            }
            if !best.is_empty() {
                return best;
            }
        }

        for dir in &self.plan.base_dirs {
            for ext in [SVG_EXTENSION, PNG_EXTENSION] {
                let path = format!("{dir}/{name}{ext}");
                if Path::new(&path).exists() {
                    return path;
                }
            }
        }
        for dir in &self.plan.pixmap_dirs {
            for ext in [SVG_EXTENSION, PNG_EXTENSION] {
                let path = format!("{dir}/{name}{ext}");
                if Path::new(&path).exists() {
                    return path;
                }
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_by_inheritance_size_and_symbolic_preference() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().join("icons");
        let theme = base.join("TestTheme");
        fs::create_dir_all(theme.join("32x32/apps")).expect("32");
        fs::create_dir_all(theme.join("64x64/apps")).expect("64");
        fs::create_dir_all(theme.join("scalable/status")).expect("status");
        fs::write(
            theme.join("index.theme"),
            "[Icon Theme]\nName=Test\nFollowsColorScheme=true\nDirectories=32x32/apps,64x64/apps,scalable/status\n\n[32x32/apps]\nSize=32\nType=Fixed\n\n[64x64/apps]\nSize=64\nType=Fixed\n\n[scalable/status]\nSize=24\nMinSize=16\nMaxSize=32\nType=Scalable\n",
        )
        .expect("index");
        fs::write(theme.join("32x32/apps/app.png"), b"png32").expect("app32");
        fs::write(theme.join("64x64/apps/app.png"), b"png64").expect("app64");
        fs::write(theme.join("scalable/status/net-symbolic.svg"), b"<svg/>").expect("sym");

        let mut resolver = IconResolver::with_sources(
            vec![base.to_string_lossy().into_owned()],
            Vec::new(),
            &["TestTheme".to_string()],
            true,
        );
        assert!(resolver.follows_color_scheme());
        assert!(resolver.resolve("app", 28).ends_with("32x32/apps/app.png"));
        assert!(resolver.resolve("app", 48).ends_with("64x64/apps/app.png"));

        let sym = resolver.resolve_symbolic_preferred("net", 24);
        assert!(sym.symbolic);
        assert!(sym.path.ends_with("scalable/status/net-symbolic.svg"));
        assert!(resolver
            .resolve_status_vector("net-symbolic", 24)
            .ends_with("scalable/status/net-symbolic.svg"));
    }

    #[test]
    fn keeps_oracle_vector_order_and_theme_precedence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path();
        let theme = base.join("TestDark");
        for subdir in ["scalable/apps", "64x64/apps", "32x32/apps", "32x32/status"] {
            fs::create_dir_all(theme.join(subdir)).expect("theme directory");
        }
        fs::write(
            theme.join("index.theme"),
            "[Icon Theme]\nDirectories=32x32/apps,32x32/status,64x64/apps,scalable/apps\nInherits=TestParent\n\n[32x32/apps]\nSize=32\nType=Threshold\n\n[32x32/status]\nSize=32\nType=Threshold\n\n[64x64/apps]\nSize=64\nType=Fixed\n\n[scalable/apps]\nSize=48\nMaxSize=128\nType=Scalable\n",
        )
        .expect("index");
        for icon in [
            "32x32/apps/vector.svg",
            "32x32/status/vector.svg",
            "64x64/apps/vector.svg",
            "scalable/apps/vector.svg",
            "32x32/apps/bitmap.png",
        ] {
            fs::write(theme.join(icon), b"icon").expect("theme icon");
        }
        let parent = base.join("TestParent/scalable/apps");
        fs::create_dir_all(&parent).expect("parent directory");
        for icon in ["bitmap.svg", "parent.svg"] {
            fs::write(parent.join(icon), b"icon").expect("parent icon");
        }
        let mut resolver = IconResolver::with_sources(
            vec![base.to_string_lossy().into_owned()],
            Vec::new(),
            &["Unavailable".into(), "TestDark".into(), "TestParent".into()],
            false,
        );
        assert_eq!(resolver.active_theme(), "TestDark");
        assert!(resolver
            .resolve("vector", 24)
            .ends_with("TestDark/scalable/apps/vector.svg"));
        fs::remove_file(theme.join("scalable/apps/vector.svg")).expect("remove scalable icon");
        assert!(resolver
            .resolve("vector", 64)
            .ends_with("TestDark/32x32/apps/vector.svg"));
        assert!(resolver
            .resolve("bitmap", 64)
            .ends_with("TestDark/32x32/apps/bitmap.png"));
        assert!(resolver
            .resolve("parent", 64)
            .ends_with("TestParent/scalable/apps/parent.svg"));
    }

    #[test]
    fn parses_big_endian_gtk_icon_theme_cache() {
        let mut buf = Vec::new();
        let push_u16 = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_be_bytes());
        let push_u32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_be_bytes());

        push_u16(&mut buf, 1);
        push_u16(&mut buf, 0);
        push_u32(&mut buf, 12);
        push_u32(&mut buf, 20);

        push_u32(&mut buf, 1);
        push_u32(&mut buf, 28);

        push_u32(&mut buf, 1);
        push_u32(&mut buf, 52);

        push_u32(&mut buf, CACHE_NO_ENTRY);
        push_u32(&mut buf, 64);
        push_u32(&mut buf, 40);

        push_u32(&mut buf, 1);
        push_u16(&mut buf, 0);
        push_u16(&mut buf, CACHE_SVG_FLAG);
        push_u32(&mut buf, 0);

        assert_eq!(buf.len(), 52);
        buf.extend_from_slice(b"scalable\0");
        buf.resize(64, 0);
        buf.extend_from_slice(b"firefox\0");

        let cache = IconThemeCache::from_bytes(buf, SystemTime::now()).expect("cache");
        assert_eq!(cache.directory_index("scalable"), Some(0));
        assert!(cache.has_image("firefox", 0, CACHE_SVG_FLAG));
        assert!(!cache.has_image("firefox", 0, CACHE_PNG_FLAG));
    }
}
