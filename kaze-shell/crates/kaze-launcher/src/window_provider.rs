use crate::{
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
};
use kaze_core::core::resource_paths::assets_root;
use kaze_system::{
    app_identity::find_desktop_entry, desktop_entry::DesktopEntry,
    internal_app_metadata::metadata_for_app_id,
};
use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
pub struct Window {
    pub id: String,
    pub title: String,
    pub app_id: String,
    pub workspace: String,
    pub minimized: bool,
}

#[derive(Default)]
pub struct WindowProvider {
    pub windows: Vec<Window>,
    pub desktop_entries: Vec<DesktopEntry>,
}

impl LauncherProvider for WindowProvider {
    fn id(&self) -> &str {
        "Windows"
    }
    fn default_prefix(&self) -> &str {
        "win"
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let mut seen = HashSet::new();
        let mut results: Vec<_> = self
            .windows
            .iter()
            .filter(|w| !w.id.is_empty() && seen.insert(w.id.as_str()))
            .filter_map(|window| {
                let title = if window.title.is_empty() {
                    &window.app_id
                } else {
                    &window.title
                };
                let s = score(
                    text.trim(),
                    &format!("{title} {}", window.app_id).to_ascii_lowercase(),
                );
                if !s.is_finite() {
                    return None;
                }
                let mut subtitle = window.app_id.clone();
                if window.minimized {
                    if !subtitle.is_empty() {
                        subtitle.push_str(" - ");
                    }
                    subtitle.push_str("Minimized");
                }
                let desktop = find_desktop_entry(&window.app_id, &self.desktop_entries, &[]);
                let icon_name = desktop
                    .map(|e| e.icon.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&window.app_id);
                let icon_path = metadata_for_app_id(&window.app_id, &assets_root())
                    .map(|meta| meta.icon_path)
                    .unwrap_or_default();
                Some(LauncherResult {
                    id: window.id.clone(),
                    provider_id: self.id().into(),
                    title: title.clone(),
                    subtitle,
                    icon_name: icon_name.into(),
                    icon_path,
                    glyph_name: "app-window".into(),
                    app_icon: !window.app_id.is_empty(),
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
        (result.provider_id == self.id() && self.windows.iter().any(|w| w.id == result.id))
            .then(|| Activation::FocusWindow(result.id.clone()))
    }
}
