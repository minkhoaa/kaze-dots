use crate::{
    plugin_i18n::PluginTranslationCatalog, plugin_manifest::PluginEntryKind,
    plugin_registry::ResolvedPluginEntry, plugin_source_paths::PluginPaths,
    script_api_context::ScriptApiContext,
};
use std::path::PathBuf;

#[derive(Clone)]
pub struct PluginRuntimeContext {
    pub entry_id: String,
    pub kind: PluginEntryKind,
    pub plugin_api: u32,
    pub plugin_dir: PathBuf,
    pub data_dir: Option<PathBuf>,
    pub source_path: PathBuf,
    pub api: ScriptApiContext,
    pub translations: PluginTranslationCatalog,
}

impl PluginRuntimeContext {
    pub fn from_entry(
        entry: &ResolvedPluginEntry<'_>,
        paths: &PluginPaths,
        api: ScriptApiContext,
        language: &str,
    ) -> (Self, Vec<String>) {
        let (translations, errors) = PluginTranslationCatalog::load(entry.plugin_dir, language);
        (
            Self {
                entry_id: entry.full_id(),
                kind: entry.entry.kind,
                plugin_api: entry.manifest.plugin_api_version,
                plugin_dir: entry.plugin_dir.to_owned(),
                data_dir: paths.plugin_data_dir(&entry.manifest.id),
                source_path: entry.source_path.clone(),
                api,
                translations,
            },
            errors,
        )
    }
    pub fn plugin_id(&self) -> &str {
        self.entry_id
            .split_once(':')
            .map_or(self.entry_id.as_str(), |(id, _)| id)
    }
}
