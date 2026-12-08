use crate::{
    plugin_api::supports_plugin_api_version,
    plugin_git,
    plugin_id::is_valid_plugin_id,
    plugin_manifest::{is_valid_plugin_version, PluginManifest},
    plugin_registry::scan_root,
    plugin_source_locks::source_lock,
    plugin_source_paths::{read_bounded_text, PluginPaths},
};
use kaze_config::config_types::{PluginSourceConfig, PluginSourceKind};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CatalogRelease {
    #[serde(rename = "plugin_api")]
    pub plugin_api_version: u32,
    pub version: String,
    #[serde(rename = "rev")]
    pub revision: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(rename = "plugin_api")]
    pub plugin_api_version: u32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub added_at: u64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "license")]
    pub license: String,
    #[serde(default)]
    pub deprecated: bool,
    #[serde(skip)]
    pub releases: Vec<CatalogRelease>,
    #[serde(skip)]
    pub resolved: Option<CatalogRelease>,
    #[serde(skip)]
    pub held_back: bool,
}

fn license() -> String {
    "MIT".into()
}

impl CatalogEntry {
    pub fn from_manifest(m: PluginManifest) -> Self {
        let mut row = Self {
            id: m.id,
            name: m.name,
            tags: m.tags,
            dependencies: m.dependencies,
            version: m.version,
            author: m.author,
            icon: m.icon,
            description: m.description,
            license: m.license,
            plugin_api_version: m.plugin_api_version,
            deprecated: m.deprecated,
            updated_at: 0,
            added_at: 0,
            releases: Vec::new(),
            resolved: None,
            held_back: false,
        };
        row.resolve("");
        row
    }
    fn resolve(&mut self, head: &str) {
        self.held_back = false;
        self.resolved = if supports_plugin_api_version(self.plugin_api_version) {
            Some(CatalogRelease {
                plugin_api_version: self.plugin_api_version,
                version: self.version.clone(),
                revision: head.to_owned(),
            })
        } else if !head.is_empty() {
            let release = self
                .releases
                .iter()
                .find(|r| supports_plugin_api_version(r.plugin_api_version))
                .cloned();
            self.held_back = release.is_some();
            release
        } else {
            None
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogAccess {
    Network,
    LocalOnly,
}

#[derive(Clone, Debug)]
pub struct CatalogResult {
    pub entries: Vec<CatalogEntry>,
    pub revision: String,
}

pub fn parse_catalog_toml(body: &str, head: &str) -> Result<Vec<CatalogEntry>, toml::de::Error> {
    let raw = body.parse::<toml::Table>()?;
    Ok(raw
        .get("plugin")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let mut row = row.clone();
            let releases = row.as_table_mut()?.remove("release");
            let mut entry: CatalogEntry = row.try_into().ok()?;
            if entry.name.is_empty()
                || !is_valid_plugin_id(&entry.id)
                || !is_valid_plugin_version(&entry.version)
                || entry.plugin_api_version == 0
            {
                return None;
            }
            if let Some(releases) = releases.and_then(|v| v.as_array().cloned()) {
                entry.releases = releases
                    .into_iter()
                    .filter_map(|v| v.try_into::<CatalogRelease>().ok())
                    .filter(|r| {
                        r.plugin_api_version > 0
                            && r.plugin_api_version < entry.plugin_api_version
                            && is_valid_plugin_version(&r.version)
                            && plugin_git::is_commit_sha(&r.revision)
                    })
                    .collect();
                entry
                    .releases
                    .sort_by_key(|r| std::cmp::Reverse(r.plugin_api_version));
            }
            entry.resolve(head);
            Some(entry)
        })
        .collect())
}

pub fn discover_catalog(
    paths: &PluginPaths,
    source: &PluginSourceConfig,
    access: CatalogAccess,
) -> Result<CatalogResult, String> {
    let root = paths.registry_root(source).ok_or("invalid source")?;
    if source.kind == PluginSourceKind::Path {
        if !root.is_dir() {
            return Err(format!("source directory not found: {}", root.display()));
        }
        let entries = match read_bounded_text(&root.join("catalog.toml"), 4 * 1024 * 1024) {
            Ok(body) => parse_catalog_toml(&body, "").map_err(|e| e.to_string())?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => scan_root(&root)
                .filter_map(Result::ok)
                .map(|plugin| CatalogEntry::from_manifest(plugin.manifest))
                .collect(),
            Err(error) => return Err(error.to_string()),
        };
        return Ok(CatalogResult {
            entries,
            revision: String::new(),
        });
    }
    let repo = paths
        .git_repo_root(&source.name)
        .ok_or("missing source repo path")?;
    let lock = source_lock(&source.name);
    let _guard = lock.lock().map_err(|e| e.to_string())?;
    let local = access == CatalogAccess::LocalOnly;
    if !local {
        plugin_git::ensure_repo(&repo, &source.location)?;
    }
    let head = plugin_git::head_revision(&repo)?;
    let fetched = plugin_git::remote_head(&repo)
        .ok()
        .filter(|rev| rev != &head);
    let (body, revision) = fetched
        .and_then(|rev| {
            plugin_git::show_file(&repo, "catalog.toml", &rev, local)
                .ok()
                .map(|body| (body, rev))
        })
        .map_or_else(
            || plugin_git::show_file(&repo, "catalog.toml", &head, local).map(|body| (body, head)),
            Ok,
        )?;
    let body = String::from_utf8(body).map_err(|e| e.to_string())?;
    let entries = parse_catalog_toml(&body, &revision).map_err(|e| e.to_string())?;
    Ok(CatalogResult { entries, revision })
}
