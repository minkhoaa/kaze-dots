use crate::{
    plugin_api::supports_plugin_api_version,
    plugin_catalog::{discover_catalog, CatalogAccess, CatalogEntry},
    plugin_git,
    plugin_id::{is_valid_plugin_id, plugin_subdir_from_id},
    plugin_manifest::parse_plugin_manifest,
    plugin_registry::{scan_root, PluginRegistry},
    plugin_source_locks::source_lock,
    plugin_source_paths::{remove_tree_under, PluginPaths},
    script_io_pool::ScriptIoPool,
    script_worker_pool::PoolError,
};
use kaze_config::config_types::{
    is_valid_plugin_source_name, source_in_auto_update_scope, PluginAutoUpdateMode,
    PluginSourceConfig, PluginSourceKind, PluginsConfig,
};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

static NEXT_INSTALL: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct PluginStatus {
    pub id: String,
    pub name: String,
    pub source: String,
    pub enabled: bool,
    pub materialized: bool,
    pub version: Option<String>,
    pub available: Option<CatalogEntry>,
}

impl PluginStatus {
    pub fn update_available(&self) -> bool {
        match (
            &self.version,
            self.available
                .as_ref()
                .and_then(|entry| entry.resolved.as_ref()),
        ) {
            (Some(installed), Some(release)) => version_cmp(&release.version, installed).is_gt(),
            _ => false,
        }
    }
}

fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.split('.')
        .map(|p| (p.len(), p))
        .cmp(b.split('.').map(|p| (p.len(), p)))
}

pub type UpdateResult = mpsc::Receiver<Result<BTreeMap<String, Vec<CatalogEntry>>, String>>;

pub struct PluginManager {
    paths: PluginPaths,
    config: PluginsConfig,
    registry: PluginRegistry,
}

impl PluginManager {
    pub fn new(paths: PluginPaths, config: PluginsConfig) -> Self {
        Self {
            paths,
            config,
            registry: PluginRegistry::default(),
        }
    }
    pub fn config(&self) -> &PluginsConfig {
        &self.config
    }
    pub fn registry(&self) -> &PluginRegistry {
        &self.registry
    }
    pub fn find_source(&self, name: &str) -> Option<&PluginSourceConfig> {
        self.config.sources.iter().find(|s| s.name == name)
    }
    pub fn refresh(&mut self) -> Vec<String> {
        let roots = self
            .config
            .sources
            .iter()
            .filter(|s| s.enabled)
            .filter_map(|s| self.paths.registry_root(s))
            .chain(std::iter::once(self.paths.local.clone()))
            .collect();
        self.registry.set_sources(roots);
        self.registry
            .set_enabled_filter(Some(self.config.enabled.iter().cloned().collect()));
        self.registry.scan()
    }
    pub fn add_or_update_source(
        &mut self,
        source: PluginSourceConfig,
    ) -> Result<Vec<String>, String> {
        if self.paths.registry_root(&source).is_none() || source.name == "local" {
            return Err("invalid plugin source".into());
        }
        if let Some(existing) = self
            .config
            .sources
            .iter_mut()
            .find(|s| s.name == source.name)
        {
            if (existing.kind != source.kind || existing.location != source.location)
                && existing.kind == PluginSourceKind::Git
            {
                remove_source_files(&self.paths, existing)?;
            }
            *existing = source;
        } else {
            self.config.sources.push(source);
        }
        Ok(self.refresh())
    }
    pub fn remove_source(&mut self, name: &str) -> Result<Vec<String>, String> {
        let source = self.find_source(name).ok_or("unknown source")?;
        if source.kind == PluginSourceKind::Git {
            remove_source_files(&self.paths, source)?;
        }
        self.config.sources.retain(|s| s.name != name);
        Ok(self.refresh())
    }
    pub fn set_auto_update_mode(&mut self, mode: PluginAutoUpdateMode) {
        self.config.auto_update = mode;
    }
    pub fn list(&self, access: CatalogAccess) -> (Vec<PluginStatus>, Vec<String>) {
        let mut plugins = BTreeMap::new();
        let mut errors = Vec::new();
        let enabled = |id: &str| self.config.enabled.iter().any(|s| s == id);
        for source in self.config.sources.iter().filter(|s| s.enabled) {
            let mut rows = match discover_catalog(&self.paths, source, access) {
                Ok(catalog) => catalog.entries,
                Err(error) => {
                    errors.push(format!("{}: {error}", source.name));
                    Vec::new()
                }
            };
            let installed: BTreeMap<_, _> = self
                .paths
                .registry_root(source)
                .into_iter()
                .flat_map(|root| scan_root(&root))
                .filter_map(Result::ok)
                .map(|plugin| (plugin.manifest.id.clone(), plugin.manifest))
                .collect();
            for row in rows.drain(..) {
                let current = installed.get(&row.id);
                plugins.insert(
                    row.id.clone(),
                    PluginStatus {
                        id: row.id.clone(),
                        name: row.name.clone(),
                        source: source.name.clone(),
                        enabled: enabled(&row.id),
                        materialized: current.is_some(),
                        version: current.map(|m| m.version.clone()),
                        available: Some(row),
                    },
                );
            }
            for (id, manifest) in installed {
                if plugins.get(&id).is_some_and(|p| p.source == source.name) {
                    continue;
                }
                plugins.insert(
                    id.clone(),
                    PluginStatus {
                        enabled: enabled(&id),
                        id,
                        name: manifest.name,
                        source: source.name.clone(),
                        materialized: true,
                        version: Some(manifest.version),
                        available: None,
                    },
                );
            }
        }
        for plugin in scan_root(&self.paths.local).filter_map(Result::ok) {
            let manifest = plugin.manifest;
            plugins.insert(
                manifest.id.clone(),
                PluginStatus {
                    enabled: enabled(&manifest.id),
                    id: manifest.id,
                    name: manifest.name,
                    source: "local".into(),
                    materialized: true,
                    version: Some(manifest.version),
                    available: None,
                },
            );
        }
        (plugins.into_values().collect(), errors)
    }
    pub fn enable(&mut self, id: &str) -> Result<Vec<String>, String> {
        if !is_valid_plugin_id(id) {
            return Err("invalid plugin id".into());
        }
        let (plugins, _) = self.list(CatalogAccess::LocalOnly);
        let status = plugins
            .iter()
            .find(|p| p.id == id)
            .ok_or("plugin not found")?;
        if !status.materialized {
            let source = self
                .find_source(&status.source)
                .ok_or("plugin source not found")?;
            let row = status.available.as_ref().ok_or("plugin unavailable")?;
            materialize(&self.paths, source, row)?;
        } else {
            let root = if status.source == "local" {
                self.paths.local.clone()
            } else {
                self.find_source(&status.source)
                    .and_then(|s| self.paths.registry_root(s))
                    .ok_or("plugin source not found")?
            };
            let loaded = scan_root(&root)
                .filter_map(Result::ok)
                .find(|p| p.manifest.id == id)
                .ok_or("plugin not found on disk")?;
            if !supports_plugin_api_version(loaded.manifest.plugin_api_version) {
                return Err("unsupported plugin API".into());
            }
        }
        if !self.config.enabled.iter().any(|p| p == id) {
            self.config.enabled.push(id.to_owned());
        }
        Ok(self.refresh())
    }
    pub fn disable(&mut self, id: &str) -> Vec<String> {
        self.config.enabled.retain(|p| p != id);
        self.refresh()
    }
    pub fn remove(&mut self, id: &str) -> Result<Vec<String>, String> {
        let subdir = plugin_subdir_from_id(id).ok_or("invalid plugin id")?;
        for source in self
            .config
            .sources
            .iter()
            .filter(|s| s.kind == PluginSourceKind::Git)
        {
            let lock = source_lock(&source.name);
            let _guard = lock.lock().map_err(|e| e.to_string())?;
            let root = self
                .paths
                .git_materialized_root(&source.name)
                .ok_or("invalid source")?;
            let dir = root.join(subdir);
            if dir.is_dir()
                && parse_plugin_manifest(&dir.join("plugin.toml"))
                    .is_ok_and(|manifest| manifest.id == id)
            {
                remove_tree_under(&dir, &root).map_err(|e| e.to_string())?;
            }
        }
        self.config.plugin_settings.remove(id);
        Ok(self.disable(id))
    }
    pub fn update(&mut self, name: &str) -> Result<Vec<String>, String> {
        let source = self.find_source(name).ok_or("unknown source")?;
        update_source(&self.paths, source, &self.config.enabled)?;
        Ok(self.refresh())
    }
    pub fn update_in_background(&self, io: &ScriptIoPool) -> Result<UpdateResult, PoolError> {
        let paths = self.paths.clone();
        let config = self.config.clone();
        io.submit(move || {
            let mut catalogs = BTreeMap::new();
            for source in config
                .sources
                .iter()
                .filter(|s| source_in_auto_update_scope(s, config.auto_update))
            {
                let catalog = update_source(&paths, source, &config.enabled)?;
                catalogs.insert(source.name.clone(), catalog);
            }
            Ok(catalogs)
        })
    }
}

fn update_source(
    paths: &PluginPaths,
    source: &PluginSourceConfig,
    enabled: &[String],
) -> Result<Vec<CatalogEntry>, String> {
    if source.kind != PluginSourceKind::Git {
        return Ok(discover_catalog(paths, source, CatalogAccess::LocalOnly)?.entries);
    }
    let repo = paths.git_repo_root(&source.name).ok_or("invalid source")?;
    {
        let lock = source_lock(&source.name);
        let _guard = lock.lock().map_err(|e| e.to_string())?;
        plugin_git::ensure_repo(&repo, &source.location)?;
        plugin_git::fetch(&repo)?;
    }
    let result = discover_catalog(paths, source, CatalogAccess::LocalOnly)?;
    for row in result
        .entries
        .iter()
        .filter(|row| row.resolved.is_some() && enabled.contains(&row.id))
    {
        materialize(paths, source, row)?;
    }
    let lock = source_lock(&source.name);
    let _guard = lock.lock().map_err(|e| e.to_string())?;
    plugin_git::set_head(&repo, &result.revision)?;
    Ok(result.entries)
}

pub fn materialize(
    paths: &PluginPaths,
    source: &PluginSourceConfig,
    row: &CatalogEntry,
) -> Result<(), String> {
    if source.kind != PluginSourceKind::Git {
        return Err("only git plugins can be materialized".into());
    }
    let revision = row.resolved.as_ref().ok_or("no compatible release")?;
    let subdir = plugin_subdir_from_id(&row.id).ok_or("invalid plugin id")?;
    let root = paths
        .git_materialized_root(&source.name)
        .ok_or("invalid source")?;
    let repo = paths
        .git_repo_root(&source.name)
        .ok_or("invalid repository path")?;
    let lock = source_lock(&source.name);
    let _guard = lock.lock().map_err(|e| e.to_string())?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let staging = root.join(format!(
        ".stage-{}-{}",
        std::process::id(),
        NEXT_INSTALL.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let result = (|| {
        plugin_git::export_subdir(&repo, &revision.revision, subdir, &staging)?;
        let fresh = staging.join(subdir);
        if fs::symlink_metadata(&fresh)
            .map_err(|e| e.to_string())?
            .is_symlink()
        {
            return Err("plugin root is a symlink".into());
        }
        let manifest = parse_plugin_manifest(&fresh.join("plugin.toml"))?;
        if manifest.id != row.id
            || manifest.plugin_api_version != revision.plugin_api_version
            || manifest.version != revision.version
            || !supports_plugin_api_version(manifest.plugin_api_version)
        {
            return Err("exported manifest does not match the selected release".into());
        }
        let target = root.join(subdir);
        let backup = staging.join(".previous");
        let exists = target.symlink_metadata().is_ok();
        if exists {
            let prior = parse_plugin_manifest(&target.join("plugin.toml"))?;
            if prior.id != row.id {
                return Err("a different plugin owns the materialization path".into());
            }
            fs::rename(&target, &backup).map_err(|e| e.to_string())?;
        }
        if let Err(error) = fs::rename(&fresh, &target) {
            if exists {
                fs::rename(&backup, &target)
                    .map_err(|rollback| format!("{error}; rollback failed: {rollback}"))?;
            }
            return Err(error.to_string());
        }
        Ok(())
    })();
    if result.is_ok() || !staging.join(".previous").exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn remove_source_files(paths: &PluginPaths, source: &PluginSourceConfig) -> Result<(), String> {
    if !is_valid_plugin_source_name(&source.name) {
        return Err("invalid source name".into());
    }
    let lock = source_lock(&source.name);
    let _guard = lock.lock().map_err(|e| e.to_string())?;
    for root in [
        paths.source_storage_root(&source.name),
        paths.git_materialized_root(&source.name),
    ]
    .into_iter()
    .flatten()
    {
        if root.is_dir() {
            remove_tree_under(&root, root.parent().unwrap_or(Path::new("")))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
