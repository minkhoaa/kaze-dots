use crate::{
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
};
use kaze_core::util::file_utils::walk_directory_tree;
use kaze_system::directory_scanner::DirectoryScanner;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct WallpaperProvider {
    pub candidates: Vec<PathBuf>,
}

impl WallpaperProvider {
    pub fn scan(directory: &Path) -> Self {
        let mut candidates = Vec::new();
        if !directory.as_os_str().is_empty() {
            walk_directory_tree(
                directory,
                |_| true,
                |entry| {
                    let path = entry.path();
                    if DirectoryScanner::is_image_path(&path) && path.is_file() {
                        candidates.push(path);
                    }
                },
            );
        }
        Self { candidates }
    }
}

impl LauncherProvider for WallpaperProvider {
    fn id(&self) -> &str {
        "Wallpaper"
    }
    fn default_prefix(&self) -> &str {
        "wall"
    }
    fn track_usage(&self) -> bool {
        true
    }
    fn supports_grid(&self) -> bool {
        true
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let mut results: Vec<_> = self
            .candidates
            .iter()
            .filter_map(|path| {
                let title = path.file_name()?.to_string_lossy();
                let label = path.to_string_lossy();
                let parent = path
                    .parent()
                    .and_then(Path::file_name)
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                let s = score(
                    text.trim(),
                    &format!("{title} {parent}").to_ascii_lowercase(),
                );
                s.is_finite().then(|| LauncherResult {
                    id: label.to_string(),
                    provider_id: self.id().into(),
                    title: title.into_owned(),
                    subtitle: label.into_owned(),
                    glyph_name: "wallpaper-selector".into(),
                    icon_path: path.clone(),
                    score: s,
                    ..Default::default()
                })
            })
            .collect();
        results.sort_by_cached_key(|result| result.title.to_ascii_lowercase());
        rank(&mut results, 50);
        results
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        (result.provider_id == self.id() && self.candidates.contains(&result.icon_path))
            .then(|| Activation::SetWallpaper(result.icon_path.clone()))
    }
}
