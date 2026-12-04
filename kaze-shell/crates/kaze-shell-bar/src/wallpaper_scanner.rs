use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WallpaperEntry {
    pub path: PathBuf,
    pub name: String,
}

pub fn scan_directory(path: impl AsRef<Path>) -> Vec<WallpaperEntry> {
    let Ok(root) = fs::canonicalize(path) else {
        return Vec::new();
    };
    let mut pending = vec![root];
    let mut visited = HashSet::new();
    let mut files = HashSet::new();
    let mut result = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(canonical) = fs::canonicalize(&dir) else {
            continue;
        };
        if !visited.insert(canonical.clone()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(canonical) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(target) = fs::canonicalize(&path) else {
                continue;
            };
            if target.is_dir() {
                pending.push(target);
            } else if target.is_file()
                && path
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|extension| {
                        ["png", "jpg", "jpeg", "webp", "jxl", "bmp", "ico"]
                            .iter()
                            .any(|allowed| extension.eq_ignore_ascii_case(allowed))
                    })
                && files.insert(target.clone())
            {
                result.push(WallpaperEntry {
                    name: path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default()
                        .to_owned(),
                    path: target,
                });
            }
        }
    }
    result.sort_by(|left, right| left.path.cmp(&right.path));
    result
}

#[derive(Clone, Debug, Default)]
pub struct WallpaperShuffleState {
    seen: HashMap<(String, String), HashSet<String>>,
    pub favorites: HashSet<String>,
}

impl WallpaperShuffleState {
    pub fn toggle_favorite(&mut self, path: impl Into<String>) -> bool {
        let path = path.into();
        if !self.favorites.insert(path.clone()) {
            self.favorites.remove(&path);
            false
        } else {
            true
        }
    }

    pub fn pick(
        &mut self,
        scope: &str,
        source: &str,
        candidates: &[String],
        current: &str,
        random_unit: f32,
    ) -> String {
        if candidates.is_empty() {
            return String::new();
        }
        let seen = self
            .seen
            .entry((scope.to_owned(), source.to_owned()))
            .or_default();
        let allowed: HashSet<&str> = candidates.iter().map(String::as_str).collect();
        seen.retain(|path| allowed.contains(path.as_str()));
        if allowed.contains(current) {
            seen.insert(current.to_owned());
        }
        let mut available: Vec<&String> = candidates
            .iter()
            .filter(|path| path.as_str() != current && !seen.contains(*path))
            .collect();
        if available.is_empty() {
            seen.clear();
            if allowed.contains(current) {
                seen.insert(current.to_owned());
            }
            available = candidates
                .iter()
                .filter(|path| path.as_str() != current && !seen.contains(*path))
                .collect();
        }
        if available.is_empty() {
            return candidates[0].clone();
        }
        let random_unit = if random_unit.is_finite() {
            random_unit.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let index = ((random_unit * available.len() as f32) as usize).min(available.len() - 1);
        let picked = available[index].clone();
        seen.insert(picked.clone());
        picked
    }
}
