use crate::{
    plugin_api::supports_plugin_api_version,
    plugin_manifest::{parse_plugin_manifest, PluginEntry, PluginEntryKind, PluginManifest},
    plugin_source_paths::{confined_file, valid_relative_file, PluginPaths},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ResolvedPluginEntry<'a> {
    pub manifest: &'a PluginManifest,
    pub entry: &'a PluginEntry,
    pub source_path: PathBuf,
    pub plugin_dir: &'a Path,
}

impl ResolvedPluginEntry<'_> {
    pub fn full_id(&self) -> String {
        format!("{}:{}", self.manifest.id, self.entry.id)
    }
}

#[derive(Default)]
pub struct PluginRegistry {
    roots: Vec<PathBuf>,
    enabled: Option<BTreeSet<String>>,
    plugins: BTreeMap<String, LoadedPlugin>,
    scanned: bool,
}

pub fn scan_root(root: &Path) -> impl Iterator<Item = Result<LoadedPlugin, String>> {
    let mut dirs: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs.into_iter().filter_map(|dir| {
        let path = dir.join("plugin.toml");
        path.is_file()
            .then(|| parse_plugin_manifest(&path).map(|manifest| LoadedPlugin { manifest, dir }))
    })
}

impl PluginRegistry {
    pub fn set_sources(&mut self, roots: Vec<PathBuf>) {
        self.roots = roots;
        self.scanned = false;
    }
    pub fn set_enabled_filter(&mut self, enabled: Option<BTreeSet<String>>) {
        self.enabled = enabled;
        self.scanned = false;
    }
    pub fn ensure_scanned(&mut self) -> Vec<String> {
        if self.scanned {
            Vec::new()
        } else {
            self.scan()
        }
    }
    pub fn scan(&mut self) -> Vec<String> {
        self.plugins.clear();
        let roots = if self.roots.is_empty() {
            vec![PluginPaths::default().local]
        } else {
            self.roots.clone()
        };
        let mut errors = Vec::new();
        for root in roots.iter().filter(|p| !p.as_os_str().is_empty()) {
            for result in scan_root(root) {
                match result {
                    Ok(plugin)
                        if self
                            .enabled
                            .as_ref()
                            .is_none_or(|set| set.contains(&plugin.manifest.id)) =>
                    {
                        if supports_plugin_api_version(plugin.manifest.plugin_api_version) {
                            self.plugins.insert(plugin.manifest.id.clone(), plugin);
                        } else {
                            errors.push(format!(
                                "unsupported plugin API {} for {}",
                                plugin.manifest.plugin_api_version, plugin.manifest.id
                            ));
                        }
                    }
                    Ok(_) => {}
                    Err(error) => errors.push(error),
                }
            }
        }
        self.scanned = true;
        errors
    }
    pub fn find_plugin(&self, id: &str) -> Option<&LoadedPlugin> {
        self.plugins.get(id)
    }
    pub fn plugins(&self) -> impl Iterator<Item = &LoadedPlugin> {
        self.plugins.values()
    }
    fn resolve_entry<'a>(
        plugin: &'a LoadedPlugin,
        entry: &'a PluginEntry,
    ) -> Option<ResolvedPluginEntry<'a>> {
        let name = entry.entry.to_str()?;
        if !valid_relative_file(name) || !name.ends_with(".luau") {
            return None;
        }
        let source_path = confined_file(&plugin.dir, &entry.entry).ok()?;
        Some(ResolvedPluginEntry {
            manifest: &plugin.manifest,
            entry,
            source_path,
            plugin_dir: &plugin.dir,
        })
    }
    pub fn resolve(&self, id: &str) -> Option<ResolvedPluginEntry<'_>> {
        let (plugin, entry) = id.split_once(':')?;
        let plugin = self.find_plugin(plugin)?;
        Self::resolve_entry(plugin, plugin.manifest.find_entry(entry)?)
    }
    pub fn entries_of_kind(
        &self,
        kind: PluginEntryKind,
    ) -> impl Iterator<Item = ResolvedPluginEntry<'_>> {
        self.plugins().flat_map(move |plugin| {
            plugin
                .manifest
                .entries
                .iter()
                .filter(move |entry| entry.kind == kind)
                .filter_map(|entry| Self::resolve_entry(plugin, entry))
        })
    }
}
