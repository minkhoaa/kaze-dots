use crate::desktop_entry::DesktopEntry;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct InternalAppDefinition {
    pub app_id: &'static str,
    pub window_title: &'static str,
    pub display_name: &'static str,
    pub icon_asset_path: &'static str,
}

static APPS: &[InternalAppDefinition] = &[InternalAppDefinition {
    app_id: "dev.kaze.Kaze Shell",
    window_title: "Kaze Shell Settings",
    display_name: "Kaze Shell",
    icon_asset_path: "kaze-shell.svg",
}];

#[derive(Debug, PartialEq, Eq)]
pub struct AppMetadata {
    pub display_name: &'static str,
    pub icon_path: PathBuf,
}

pub fn app_definition_for_app_id(app_id: &str) -> Option<&'static InternalAppDefinition> {
    APPS.iter().find(|app| app.app_id == app_id)
}

pub fn app_definition_for_window_title(title: &str) -> Option<&'static InternalAppDefinition> {
    APPS.iter()
        .find(|app| !app.window_title.is_empty() && app.window_title == title)
}

pub fn definition_for_desktop_entry(
    entry: &DesktopEntry,
) -> Option<&'static InternalAppDefinition> {
    app_definition_for_app_id(&entry.id)
        .or_else(|| app_definition_for_app_id(&entry.startup_wm_class))
        .or_else(|| app_definition_for_window_title(&entry.name))
}

impl InternalAppDefinition {
    pub fn metadata(&self, asset_root: &Path) -> AppMetadata {
        AppMetadata {
            display_name: self.display_name,
            icon_path: asset_root.join(self.icon_asset_path),
        }
    }
}

pub fn metadata_for_app_id(app_id: &str, asset_root: &Path) -> Option<AppMetadata> {
    Some(app_definition_for_app_id(app_id)?.metadata(asset_root))
}

pub fn metadata_for_desktop_entry(entry: &DesktopEntry, asset_root: &Path) -> Option<AppMetadata> {
    Some(definition_for_desktop_entry(entry)?.metadata(asset_root))
}

pub fn apply_metadata_to_desktop_entry(entry: &mut DesktopEntry, asset_root: &Path) {
    if let Some(metadata) = metadata_for_desktop_entry(entry, asset_root) {
        if entry.icon.is_empty() {
            entry.icon = metadata.icon_path.to_string_lossy().into_owned();
        }
        if entry.name == entry.id {
            entry.name = metadata.display_name.into();
            entry.name_lower = entry.name.to_ascii_lowercase();
        }
    }
}
