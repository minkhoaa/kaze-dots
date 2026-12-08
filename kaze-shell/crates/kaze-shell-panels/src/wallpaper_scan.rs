use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallpaperScanEntry {
    pub name: String,
    pub path: String,
    pub directory: bool,
}

fn image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| {
            [
                "jpg", "jpeg", "png", "webp", "jxl", "bmp", "gif", "heic", "heif", "avif",
            ]
            .iter()
            .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

fn natural_compare(left: &str, right: &str) -> Ordering {
    let a = left.as_bytes();
    let b = right.as_bytes();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let a_start = i;
            let b_start = j;
            while i < a.len() && a[i] == b'0' {
                i += 1;
            }
            while j < b.len() && b[j] == b'0' {
                j += 1;
            }
            let a_digits = i;
            let b_digits = j;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let a_len = i - a_digits;
            let b_len = j - b_digits;
            let order = a_len
                .cmp(&b_len)
                .then_with(|| a[a_digits..i].cmp(&b[b_digits..j]));
            if order != Ordering::Equal {
                return order;
            }
            let a_zeroes = a_digits - a_start;
            let b_zeroes = b_digits - b_start;
            if a_zeroes != b_zeroes {
                continue;
            }
        } else {
            let order = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i)
        .cmp(&(b.len() - j))
        .then_with(|| left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase()))
}

const MAX_SCAN_DEPTH: usize = 32;
const MAX_SCAN_ENTRIES: usize = 100_000;

fn scan_flat(
    dir: &Path,
    entries: &mut Vec<WallpaperScanEntry>,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
    scanned_entries: &mut usize,
) {
    if depth > MAX_SCAN_DEPTH || *scanned_entries >= MAX_SCAN_ENTRIES {
        return;
    }
    let Ok(canonical) = fs::canonicalize(dir) else {
        return;
    };
    if !visited.insert(canonical.clone()) {
        return;
    }
    let Ok(read_dir) = fs::read_dir(&canonical) else {
        return;
    };
    for item in read_dir {
        if *scanned_entries >= MAX_SCAN_ENTRIES {
            return;
        }
        *scanned_entries += 1;
        let Ok(item) = item else {
            continue;
        };
        let path = item.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            scan_flat(&path, entries, visited, depth + 1, scanned_entries);
            if *scanned_entries >= MAX_SCAN_ENTRIES {
                return;
            }
        } else if metadata.is_file() && image_path(&path) {
            entries.push(WallpaperScanEntry {
                name: name.to_owned(),
                path: path.to_string_lossy().into_owned(),
                directory: false,
            });
        }
    }
}

pub fn scan_directory(path: impl AsRef<Path>, flatten: bool) -> Vec<WallpaperScanEntry> {
    let root = path.as_ref();
    if root.as_os_str().is_empty() || !root.is_dir() {
        return Vec::new();
    }
    let mut entries = Vec::new();
    if flatten {
        scan_flat(root, &mut entries, &mut HashSet::new(), 0, &mut 0);
    } else if let Ok(read_dir) = fs::read_dir(root) {
        for (scanned_entries, item) in read_dir.enumerate() {
            if scanned_entries >= MAX_SCAN_ENTRIES {
                break;
            }
            let Ok(item) = item else {
                continue;
            };
            let path = item.path();
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                entries.push(WallpaperScanEntry {
                    name: name.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    directory: true,
                });
            } else if metadata.is_file() && image_path(&path) {
                entries.push(WallpaperScanEntry {
                    name: name.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    directory: false,
                });
            }
        }
    }
    entries.sort_by(|left, right| {
        right
            .directory
            .cmp(&left.directory)
            .then_with(|| natural_compare(&left.name, &right.name))
    });
    entries
}
