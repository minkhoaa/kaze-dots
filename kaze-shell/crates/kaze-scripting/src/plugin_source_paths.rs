use crate::plugin_id::is_valid_plugin_id;
use kaze_config::config_types::{
    is_valid_plugin_source_name, PluginSourceConfig, PluginSourceKind,
};
use kaze_core::util::file_utils::{data_dir, expand_user_path, state_dir};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct PluginPaths {
    pub state: PathBuf,
    pub local: PathBuf,
}

impl Default for PluginPaths {
    fn default() -> Self {
        let data = data_dir();
        Self {
            state: state_dir(),
            local: if data.as_os_str().is_empty() {
                data
            } else {
                data.join("plugins")
            },
        }
    }
}

impl PluginPaths {
    fn under_state(&self, prefix: &str, name: &str) -> Option<PathBuf> {
        (!self.state.as_os_str().is_empty()).then(|| self.state.join(prefix).join(name))
    }
    pub fn plugin_data_dir(&self, id: &str) -> Option<PathBuf> {
        is_valid_plugin_id(id)
            .then(|| self.under_state("plugins/data", id))
            .flatten()
    }
    pub fn source_storage_root(&self, name: &str) -> Option<PathBuf> {
        is_valid_plugin_source_name(name)
            .then(|| self.under_state("plugins/sources", name))
            .flatten()
    }
    pub fn git_repo_root(&self, name: &str) -> Option<PathBuf> {
        Some(self.source_storage_root(name)?.join("repo"))
    }
    pub fn git_materialized_root(&self, name: &str) -> Option<PathBuf> {
        is_valid_plugin_source_name(name)
            .then(|| self.under_state("plugins/materialized", name))
            .flatten()
    }
    pub fn registry_root(&self, source: &PluginSourceConfig) -> Option<PathBuf> {
        if !is_valid_plugin_source_name(&source.name) || source.location.is_empty() {
            return None;
        }
        match source.kind {
            PluginSourceKind::Path => Some(expand_user_path(&source.location)),
            PluginSourceKind::Git => self.git_materialized_root(&source.name),
        }
    }
}

pub fn path_is_inside(path: &str, parent: &str) -> bool {
    use std::ffi::OsString;
    use std::path::Component;

    fn normalized(value: &str) -> Option<(Vec<OsString>, bool)> {
        if value.is_empty() {
            return None;
        }
        let input = Path::new(value);
        let absolute = if input.is_absolute() {
            input.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(input)
        };
        let trailing_separator =
            value.ends_with('/') || value.ends_with("/.") || value.ends_with("/..");
        let mut parts = Vec::new();
        for component in absolute.components() {
            match component {
                Component::Prefix(prefix) => parts.push(prefix.as_os_str().to_os_string()),
                Component::RootDir => parts.push(OsString::from("/")),
                Component::CurDir => {}
                Component::ParentDir => {
                    if parts.last().is_some_and(|part| part != "/") {
                        parts.pop();
                    }
                }
                Component::Normal(part) => parts.push(part.to_os_string()),
            }
        }
        if trailing_separator {
            parts.push(OsString::new());
        }
        Some((parts, trailing_separator))
    }

    let Some((child, _)) = normalized(path) else {
        return false;
    };
    let Some((root, _)) = normalized(parent) else {
        return false;
    };
    child.len() > root.len() && child.starts_with(&root)
}

pub fn valid_relative_file(value: &str) -> bool {
    value
        .split('/')
        .all(|part| !matches!(part, "" | "." | "..") && !part.contains(['\0', '\\']))
}

pub fn confined_file(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    let path = root.join(path).canonicalize()?;
    if path == root || !path.starts_with(&root) || !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is not a regular file under the plugin root",
        ));
    }
    Ok(path)
}

pub fn remove_tree_under(path: &Path, parent: &Path) -> io::Result<()> {
    let parent = parent.canonicalize()?;
    let resolved = path.canonicalize()?;
    if resolved == parent
        || !resolved.starts_with(&parent)
        || fs::symlink_metadata(path)?.is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing to remove outside the source root",
        ));
    }
    fs::remove_dir_all(path)
}

pub fn read_bounded_text(path: &Path, limit: usize) -> io::Result<String> {
    String::from_utf8(read_bounded_file(path, limit)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn read_bounded_file(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file: File = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds size limit",
        ));
    }
    Ok(bytes)
}
