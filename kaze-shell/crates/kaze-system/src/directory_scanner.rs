use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const IMAGE_EXTENSIONS: [&str; 10] = [
    ".jpg", ".jpeg", ".png", ".webp", ".jxl", ".bmp", ".gif", ".heic", ".heif", ".avif",
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FileDialogSortField {
    #[default]
    Name,
    Size,
    Modified,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FileDialogSortOrder {
    #[default]
    Ascending,
    Descending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub abs_path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DirectoryScanner;

impl DirectoryScanner {
    pub fn scan(
        &self,
        dir: &Path,
        extensions: &[String],
        show_hidden_files: bool,
        sort_field: FileDialogSortField,
        sort_order: FileDialogSortOrder,
    ) -> Vec<FileEntry> {
        if dir.as_os_str().is_empty() || !dir.is_dir() {
            return Vec::new();
        }

        let normalized_extensions: Vec<String> = extensions
            .iter()
            .map(|ext| Self::normalize_extension(ext))
            .filter(|ext| !ext.is_empty())
            .collect();

        let Ok(read_dir) = fs::read_dir(dir) else {
            return Vec::new();
        };

        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            if !show_hidden_files && Self::is_hidden_name(&name) {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let is_dir = meta.is_dir();
            if !is_dir
                && (!meta.is_file() || !Self::matches_extension(&path, &normalized_extensions))
            {
                continue;
            }
            let abs_path = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(&path))
                    .unwrap_or(path)
            };
            entries.push(FileEntry {
                name,
                abs_path,
                is_dir,
                size: if is_dir { 0 } else { meta.len() },
                mtime: meta.modified().ok(),
            });
        }

        let lower_names: Vec<String> = entries
            .iter()
            .map(|entry| entry.name.to_ascii_lowercase())
            .collect();
        let mut indices: Vec<usize> = (0..entries.len()).collect();
        let ascending = sort_order == FileDialogSortOrder::Ascending;

        indices.sort_by(|&ai, &bi| {
            let a = &entries[ai];
            let b = &entries[bi];
            if a.is_dir != b.is_dir {
                return b.is_dir.cmp(&a.is_dir);
            }
            match sort_field {
                FileDialogSortField::Size => {
                    if !a.is_dir && !b.is_dir && a.size != b.size {
                        return if ascending {
                            a.size.cmp(&b.size)
                        } else {
                            b.size.cmp(&a.size)
                        };
                    }
                }
                FileDialogSortField::Modified => {
                    if a.mtime != b.mtime {
                        return if ascending {
                            a.mtime.cmp(&b.mtime)
                        } else {
                            b.mtime.cmp(&a.mtime)
                        };
                    }
                }
                FileDialogSortField::Name => {}
            }
            let lower_cmp = lower_names[ai].cmp(&lower_names[bi]);
            if lower_cmp != Ordering::Equal {
                return if ascending {
                    lower_cmp
                } else {
                    lower_cmp.reverse()
                };
            }
            let name_cmp = a.name.cmp(&b.name);
            if name_cmp != Ordering::Equal {
                return if ascending {
                    name_cmp
                } else {
                    name_cmp.reverse()
                };
            }
            a.abs_path.cmp(&b.abs_path)
        });

        let mut slots: Vec<Option<FileEntry>> = entries.into_iter().map(Some).collect();
        indices
            .into_iter()
            .filter_map(|idx| slots[idx].take())
            .collect()
    }

    pub fn is_image_path(path: &Path) -> bool {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(Self::normalize_extension)
            .unwrap_or_default();
        IMAGE_EXTENSIONS.contains(&ext.as_str())
    }

    pub fn image_extension_filter(include_svg: bool) -> Vec<String> {
        let mut out: Vec<String> = IMAGE_EXTENSIONS.iter().map(|s| (*s).to_string()).collect();
        if include_svg {
            out.push(".svg".to_string());
        }
        out
    }

    fn matches_extension(path: &Path, extensions: &[String]) -> bool {
        if extensions.is_empty() {
            return true;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(Self::normalize_extension)
            .unwrap_or_default();
        extensions.iter().any(|candidate| candidate == &ext)
    }

    fn is_hidden_name(name: &str) -> bool {
        name.starts_with('.')
    }

    fn normalize_extension(extension: &str) -> String {
        if extension.is_empty() {
            return String::new();
        }
        let mut out = String::with_capacity(extension.len() + 1);
        if !extension.starts_with('.') {
            out.push('.');
        }
        for byte in extension.bytes() {
            out.push(byte.to_ascii_lowercase() as char);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_filters_extensions_hides_dotfiles_and_sorts_dirs_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("z_dir")).expect("dir");
        fs::write(dir.path().join("b.png"), "12345").expect("b");
        fs::write(dir.path().join("a.PNG"), "12").expect("a");
        fs::write(dir.path().join(".hidden.png"), "123").expect("hidden");
        fs::write(dir.path().join("ignore.txt"), "text").expect("txt");

        let scanner = DirectoryScanner;
        let entries = scanner.scan(
            dir.path(),
            &["png".to_string()],
            false,
            FileDialogSortField::Size,
            FileDialogSortOrder::Descending,
        );
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["z_dir", "b.png", "a.PNG"]);

        assert!(DirectoryScanner::is_image_path(Path::new("photo.WEBP")));
        assert!(!DirectoryScanner::is_image_path(Path::new("vector.svg")));
        assert_eq!(DirectoryScanner::image_extension_filter(false).len(), 10);
        assert_eq!(DirectoryScanner::image_extension_filter(true).len(), 11);
    }
}
