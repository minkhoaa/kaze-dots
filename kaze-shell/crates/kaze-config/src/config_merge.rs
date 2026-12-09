use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::mem;
use std::path::{Component, Path, PathBuf};

use toml::{Table, Value};

use crate::config_origins::{load_config, ConfigOriginIndex, ParsedConfig};
use crate::schema::{validate_include_shape, Diagnostics, SourceOrigin};

#[derive(Debug, Default)]
pub struct MergeResult {
    pub merged: Table,
    pub loaded_files: Vec<PathBuf>,
    pub watched_dirs: Vec<PathBuf>,
    pub first_error: Option<(SourceOrigin, String)>,
    pub origins: ConfigOriginIndex,
}

pub fn deep_merge(base: &mut Table, overlay: Table) {
    for (key, mut value) in overlay {
        if let (Some(Value::Table(dst)), Value::Table(src)) = (base.get_mut(&key), &mut value) {
            if key == "session" {
                if let Some(Value::Array(mut actions)) = src.remove("actions") {
                    if let Some(Value::Array(previous)) = dst.get_mut("actions") {
                        for (action, old) in actions.iter_mut().zip(previous) {
                            if let (Value::Table(action), Value::Table(old)) = (action, old) {
                                if action.get("action").and_then(Value::as_str)
                                    == old.get("action").and_then(Value::as_str)
                                {
                                    mem::swap(action, old);
                                    deep_merge(action, mem::take(old));
                                }
                            }
                        }
                    }
                    dst.insert("actions".into(), Value::Array(actions));
                }
            }
            deep_merge(dst, mem::take(src));
        } else {
            base.insert(key, value);
        }
    }
}

pub fn system_config_dirs() -> Vec<PathBuf> {
    let dirs = env::var_os("XDG_CONFIG_DIRS");
    system_config_dirs_from(dirs.as_deref())
}

fn system_config_dirs_from(dirs: Option<&OsStr>) -> Vec<PathBuf> {
    let path = dirs
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| OsStr::new("/etc/xdg"));
    let mut dirs = Vec::new();
    for dir in env::split_paths(path).filter(|dir| dir.is_absolute()) {
        let dir = canonical_key(&dir.join("kaze-shell"));
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

pub fn merge_config_with_includes(config_dir: &Path, system_dirs: &[PathBuf]) -> MergeResult {
    merge_sources(config_dir, system_dirs, None)
}

pub(crate) fn merge_sources(
    config_dir: &Path,
    system_dirs: &[PathBuf],
    include_diag: Option<&mut Diagnostics>,
) -> MergeResult {
    let mut merger = Merger {
        out: MergeResult::default(),
        visited: HashSet::new(),
        include_diag,
    };
    let user_dir = (!config_dir.as_os_str().is_empty()).then(|| canonical_key(config_dir));
    for dir in system_dirs.iter().rev() {
        let dir = canonical_key(dir);
        if Some(&dir) == user_dir.as_ref() || !dir.is_dir() {
            continue;
        }
        merger.out.watched_dirs.push(dir.clone());
        merger.merge_root_dir(&dir);
    }
    if user_dir.is_some() {
        merger.merge_root_dir(config_dir);
    }
    merger.out
}

struct Merger<'a> {
    out: MergeResult,
    visited: HashSet<PathBuf>,
    include_diag: Option<&'a mut Diagnostics>,
}

impl Merger<'_> {
    fn load(&mut self, path: &Path) -> Option<ParsedConfig> {
        match load_config(path) {
            Ok(parsed) => Some(parsed),
            Err(error) => {
                if self.out.first_error.is_none() {
                    self.out.first_error = Some(error);
                }
                None
            }
        }
    }

    fn merge_root_dir(&mut self, dir: &Path) {
        let mut roots = Vec::new();
        let mut any_opt_out = false;
        for path in sorted_toml_in_dir(dir) {
            if let Some(parsed) = self.load(&path) {
                let opt_out = parsed
                    .table
                    .get("include")
                    .and_then(Value::as_table)
                    .and_then(|include| include.get("autoload"))
                    .and_then(Value::as_bool)
                    == Some(false);
                any_opt_out |= opt_out;
                roots.push((path, parsed, opt_out));
            }
        }
        for (path, parsed, opt_out) in roots {
            if !any_opt_out || opt_out {
                let layer = self.expand_file(&path, parsed, 0);
                deep_merge(&mut self.out.merged, layer);
            }
        }
    }

    fn expand_file(&mut self, path: &Path, mut parsed: ParsedConfig, depth: usize) -> Table {
        const MAX_INCLUDE_DEPTH: usize = 32;
        let key = canonical_key(path);
        if !self.visited.insert(key.clone()) {
            return Table::new();
        }
        self.out.loaded_files.push(key);

        let mut base = Table::new();
        if let Some(include) = parsed.table.remove("include") {
            if let Some(diag) = self.include_diag.as_deref_mut() {
                let mut per_file = Diagnostics::default();
                validate_include_shape(&include, &mut per_file);
                parsed.origins.annotate(&mut per_file);
                diag.entries.append(&mut per_file.entries);
            }
            if let Value::Table(mut include) = include {
                if let Some(Value::Array(files)) = include.remove("files") {
                    for (entry, origin) in files.into_iter().zip(parsed.include_file_origins) {
                        if let Value::String(entry) = entry {
                            if depth >= MAX_INCLUDE_DEPTH {
                                if self.out.first_error.is_none() {
                                    self.out.first_error = Some((
                                        origin,
                                        format!("include depth limit exceeded: {entry}"),
                                    ));
                                }
                                continue;
                            }
                            self.merge_include(path, entry, origin, &mut base, depth + 1);
                        }
                    }
                }
            }
        }
        self.out.origins.extend(parsed.origins);
        deep_merge(&mut base, parsed.table);
        base
    }

    fn merge_include(
        &mut self,
        path: &Path,
        entry: String,
        origin: SourceOrigin,
        base: &mut Table,
        depth: usize,
    ) {
        let target = resolve_include(expand_config_path(&entry), path.parent());
        if target.is_dir() {
            self.out.watched_dirs.push(canonical_key(&target));
            for child in sorted_toml_in_dir(&target) {
                self.merge_file(&child, base, depth);
            }
        } else if target.is_file() {
            self.merge_file(&target, base, depth);
        } else if self.out.first_error.is_none() {
            self.out.first_error = Some((origin, format!("include not found: {entry}")));
        }
    }

    fn merge_file(&mut self, path: &Path, base: &mut Table, depth: usize) {
        if let Some(parsed) = self.load(path) {
            deep_merge(base, self.expand_file(path, parsed, depth));
        }
    }
}

fn sorted_toml_in_dir(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension() == Some(OsStr::new("toml")) && path.is_file())
        .collect();
    files.sort_unstable();
    files
}

fn lexically_normal(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(
                    normalized.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    normalized.pop();
                } else if !normalized.has_root() {
                    normalized.push(part);
                }
            }
            _ => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() && !path.as_os_str().is_empty() {
        normalized.push(".");
    }
    normalized
}

fn canonical_key(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    for parent in path
        .ancestors()
        .skip(1)
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        if let (Ok(canonical), Ok(tail)) = (parent.canonicalize(), path.strip_prefix(parent)) {
            return lexically_normal(&canonical.join(tail));
        }
    }
    lexically_normal(path)
}

pub(crate) fn expand_config_path(raw: &str) -> PathBuf {
    let path = if raw.contains('$') {
        PathBuf::from(expand_env_vars(raw))
    } else {
        PathBuf::from(raw)
    };
    if let Ok(relative) = path.strip_prefix("~") {
        if let Some(home) = env::var_os("HOME").filter(|home| !home.is_empty()) {
            return PathBuf::from(home).join(relative);
        }
    }
    path
}

fn resolve_include(path: PathBuf, base_dir: Option<&Path>) -> PathBuf {
    if path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().starts_with(b"color:") {
        return path;
    }
    if path.is_absolute() {
        return lexically_normal(&path);
    }
    if let Some(base_dir) = base_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        return lexically_normal(&base_dir.join(&path));
    }
    match env::current_dir() {
        Ok(current) => lexically_normal(&current.join(path)),
        Err(_) => path,
    }
}

fn expand_env_vars(mut input: &str) -> OsString {
    let mut expanded = OsString::with_capacity(input.len());
    while let Some(dollar) = input.find('$') {
        expanded.push(&input[..dollar]);
        input = &input[dollar + 1..];
        let reference = if let Some(rest) = input.strip_prefix('{') {
            rest.split_once('}')
        } else if input
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        {
            let end = input
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                .count();
            Some(input.split_at(end))
        } else {
            None
        };
        if let Some((name, rest)) = reference {
            if !name.is_empty() && !name.contains(['=', '\0']) {
                if let Some(value) = env::var_os(name) {
                    expanded.push(value);
                }
            }
            input = rest;
        } else {
            expanded.push("$");
        }
    }
    expanded.push(input);
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_overlay_sorted_children_and_keep_first_missing_entry(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let system = temp.path().join("system");
        let user = temp.path().join("user");
        let included = user.join("base");
        fs::create_dir(&system)?;
        fs::create_dir_all(&included)?;
        fs::write(
            system.join("config.toml"),
            "[shell]\nfrom_system = true\nvalue = 0\n",
        )?;
        fs::write(user.join("a.toml"), "[shell]\nignored = true\n")?;
        fs::write(user.join("main.toml"), "[include]\nautoload = false\nfiles = ['base', 'missing.toml', 'another.toml']\n[shell]\nvalue = 3\n")?;
        fs::write(
            included.join("a.toml"),
            "[shell]\nvalue = 1\nfrom_include = 'a'\n",
        )?;
        fs::write(
            included.join("z.toml"),
            "[include]\nfiles = ['../main.toml']\n[shell]\nvalue = 2\nfrom_include = 'z'\n",
        )?;

        let out = merge_config_with_includes(&user, std::slice::from_ref(&system));
        let expected: Table =
            "[shell]\nvalue = 3\nfrom_system = true\nfrom_include = 'z'\n".parse()?;
        assert_eq!(out.merged, expected);
        assert_eq!(
            out.loaded_files,
            [
                system.join("config.toml"),
                user.join("main.toml"),
                included.join("a.toml"),
                included.join("z.toml")
            ]
        );
        assert_eq!(out.watched_dirs, [system, included]);
        let (origin, err) = out.first_error.ok_or("missing error for invalid include")?;
        assert_eq!(err, "include not found: missing.toml");
        assert_eq!((origin.line, origin.column), (3, 18));
        assert_eq!(origin.file, user.join("main.toml").to_string_lossy());
        assert_eq!(
            out.origins.find("shell.value").map(|o| o.file.as_str()),
            Some(origin.file.as_str())
        );
        Ok(())
    }

    #[test]
    fn session_action_overrides_inherit_only_a_matching_index_and_name(
    ) -> Result<(), toml::de::Error> {
        let mut base: Table = "[session]\nactions = [{ action = 'lock', ask = true }, { action = 'reboot', ask = true }, { action = 'logout' }]\n".parse()?;
        let overlay =
            "[session]\nactions = [{ action = 'lock', icon = 'new' }, { action = 'logout' }]\n"
                .parse()?;
        deep_merge(&mut base, overlay);
        let expected: Table = "[session]\nactions = [{ action = 'lock', ask = true, icon = 'new' }, { action = 'logout' }]\n".parse()?;
        assert_eq!(base, expected);
        Ok(())
    }

    #[test]
    fn include_chain_stops_at_max_depth() -> Result<(), Box<dyn std::error::Error>> {
        let sandbox = tempfile::tempdir()?;
        let user = sandbox.path().join("user");
        let chain = sandbox.path().join("chain");
        fs::create_dir_all(&user)?;
        fs::create_dir_all(&chain)?;
        for i in 0..=40 {
            let next = if i < 40 {
                format!("[include]\nfiles = ['../chain/f{}.toml']\n", i + 1)
            } else {
                String::new()
            };
            let path = if i == 0 {
                user.join("config.toml")
            } else {
                chain.join(format!("f{i}.toml"))
            };
            fs::write(path, format!("{next}[shell]\ndepth = {i}\n"))?;
        }
        let out = merge_config_with_includes(&user, &[]);
        assert!(out
            .first_error
            .as_ref()
            .is_some_and(|(_, msg)| msg.contains("include depth limit exceeded")));
        assert!(out.loaded_files.len() <= 33);
        Ok(())
    }
}
