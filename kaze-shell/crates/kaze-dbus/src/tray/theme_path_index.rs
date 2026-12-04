use super::identifier::{identifier_variants, is_unique_bus_name};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

pub const MAX_DEPTH: usize = 6;
pub const MAX_ENTRIES: usize = 20_000;

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(value) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(value));
    } else if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }
    let configured =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
    dirs.extend(
        configured
            .split(':')
            .filter(|part| !part.is_empty())
            .map(PathBuf::from),
    );
    dirs
}

fn under(child: &Path, parent: &Path) -> bool {
    child.strip_prefix(parent).is_ok()
}

pub fn is_system_icon_root(path: &Path) -> bool {
    let lexical = path.to_path_buf();
    let canonical = fs::canonicalize(path).ok();
    data_dirs()
        .iter()
        .flat_map(|dir| [dir.join("icons"), dir.join("pixmaps")])
        .any(|root| {
            let root_canonical = fs::canonicalize(&root).ok();
            [Some(&lexical), canonical.as_ref()]
                .into_iter()
                .flatten()
                .any(|probe| {
                    [Some(&root), root_canonical.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|base| under(probe, base))
                })
        })
}

fn visit(
    root: &Path,
    current: &Path,
    depth: usize,
    count: &mut usize,
    index: &mut HashMap<String, String>,
) {
    if depth > MAX_DEPTH || *count >= MAX_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        if *count >= MAX_ENTRIES {
            break;
        }
        *count += 1;
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if depth < MAX_DEPTH && !name.contains("cursor") {
                visit(root, &path, depth + 1, count, index);
            }
        } else if file_type.is_file() {
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if extension != "png" && extension != "svg" {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
                continue;
            };
            let stored = path.to_string_lossy().into_owned();
            for variant in identifier_variants(stem) {
                index.entry(variant).or_insert_with(|| stored.clone());
            }
        }
    }
    let _ = root;
}

pub fn build_theme_path_index(root: &Path) -> HashMap<String, String> {
    let mut index = HashMap::new();
    if !root.is_dir() || is_system_icon_root(root) {
        return index;
    }
    let mut count = 0;
    visit(root, root, 0, &mut count, &mut index);
    index
}

pub fn is_unique_icon_query(value: &str) -> bool {
    is_unique_bus_name(value)
}
