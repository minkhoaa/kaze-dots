use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use thiserror::Error;

use super::application_identity::{application_env_var, application_identity};
use super::log::Logger;

const PREFIX: &str = match option_env!("KAZE_SHELL_UI_INSTALL_PREFIX") {
    Some(value) => value,
    None => "/usr/local",
};
const DATADIR: &str = match option_env!("KAZE_SHELL_UI_INSTALL_DATADIR") {
    Some(value) => value,
    None => "share",
};
const LOG: Logger<'static> = Logger::new("paths");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRoots {
    pub application: PathBuf,
    pub library: PathBuf,
}

#[derive(Debug, Error)]
pub enum AssetError {
    #[error("asset roots must be configured once before any asset lookup")]
    AlreadyStarted,
    #[error("invalid application asset directory: {0}")]
    InvalidApplication(PathBuf),
    #[error("invalid library asset directory: {0}")]
    InvalidLibrary(PathBuf),
    #[error("could not locate library assets directory")]
    MissingLibrary,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Default)]
struct State {
    started: bool,
    application: Option<PathBuf>,
    library: Option<PathBuf>,
}

#[derive(Default)]
pub struct ResourcePaths(Mutex<State>);

static PATHS: std::sync::LazyLock<ResourcePaths> = std::sync::LazyLock::new(ResourcePaths::default);

impl ResourcePaths {
    pub fn set_asset_roots(&self, roots: AssetRoots) -> Result<(), AssetError> {
        let mut state = self.0.lock().expect("asset paths lock");
        if state.started || state.application.is_some() {
            return Err(AssetError::AlreadyStarted);
        }
        if !roots.application.is_dir() {
            return Err(AssetError::InvalidApplication(roots.application));
        }
        if !is_library_root(&roots.library) {
            return Err(AssetError::InvalidLibrary(roots.library));
        }
        let application = std::path::absolute(roots.application)?;
        let library = std::path::absolute(roots.library)?;
        state.application = Some(application);
        state.library = Some(library);
        Ok(())
    }

    pub fn assets_root(&self) -> PathBuf {
        Self::application(&mut self.0.lock().expect("asset paths lock")).clone()
    }

    fn application(state: &mut State) -> &PathBuf {
        state.started = true;
        state.application.get_or_insert_with(resolve_assets_root)
    }

    pub fn library_assets_root(&self) -> Result<PathBuf, AssetError> {
        let mut state = self.0.lock().expect("asset paths lock");
        state.started = true;
        if let Some(root) = &state.library {
            return Ok(root.clone());
        }
        if let Some(root) = env_root(
            "LIBRARY_ASSETS_DIR",
            is_library_root,
            "library asset bundle",
        ) {
            LOG.debug(format_args!("using library assets from {}", root.display()));
            state.library = Some(root.clone());
            return Ok(root);
        }
        let mut candidates = vec![Self::application(&mut state).clone()];
        if let Some(dir) = executable_dir().as_deref().and_then(Path::parent) {
            append_unique(&mut candidates, dir.join("lib/assets"));
        }
        let root = candidates
            .into_iter()
            .find(|path| is_library_root(path))
            .ok_or(AssetError::MissingLibrary)?;
        LOG.debug(format_args!("using library assets from {}", root.display()));
        state.library = Some(root.clone());
        Ok(root)
    }
}

pub fn set_asset_roots(roots: AssetRoots) -> Result<(), AssetError> {
    PATHS.set_asset_roots(roots)
}
pub fn assets_root() -> PathBuf {
    PATHS.assets_root()
}
pub fn asset_path(relative: impl AsRef<Path>) -> PathBuf {
    assets_root().join(relative)
}
pub fn library_assets_root() -> Result<PathBuf, AssetError> {
    PATHS.library_assets_root()
}
pub fn library_asset_path(relative: impl AsRef<Path>) -> Result<PathBuf, AssetError> {
    Ok(library_assets_root()?.join(relative))
}

fn env_root(suffix: &str, valid: fn(&Path) -> bool, description: &str) -> Option<PathBuf> {
    let name = application_env_var(suffix);
    let path = PathBuf::from(std::env::var_os(&name).filter(|value| !value.is_empty())?);
    if valid(&path) {
        Some(path)
    } else {
        LOG.warn(format_args!(
            "{name} is not a valid {description}: {}",
            path.display()
        ));
        None
    }
}

fn executable_dir() -> Option<PathBuf> {
    let path = std::fs::read_link("/proc/self/exe").ok()?;
    if path.as_os_str().as_bytes().len() >= 4095 {
        return None;
    }
    path.parent().map(Path::to_owned)
}

fn append_unique(candidates: &mut Vec<PathBuf>, path: PathBuf) {
    if !path.as_os_str().is_empty() && !candidates.contains(&path) {
        candidates.push(path);
    }
}

fn is_application_root(root: &Path) -> bool {
    !root.as_os_str().is_empty() && root.is_dir()
}

fn is_library_root(root: &Path) -> bool {
    !root.as_os_str().is_empty() && root.is_dir()
}

fn user_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
}

fn application_candidates(
    exe_dir: Option<&Path>,
    prefix: &Path,
    datadir: &Path,
    name: &str,
    data_home: Option<&Path>,
) -> (Vec<PathBuf>, PathBuf) {
    let mut candidates = Vec::new();
    let installed = prefix.join(datadir).join(name).join("assets");
    if let Some(dir) = exe_dir {
        let parent = dir.parent().unwrap_or(Path::new(""));
        append_unique(&mut candidates, dir.join("assets"));
        append_unique(&mut candidates, parent.join("assets"));
        if !datadir.as_os_str().is_empty() && datadir.is_relative() {
            append_unique(
                &mut candidates,
                parent.join(datadir).join(name).join("assets"),
            );
        }
        append_unique(
            &mut candidates,
            parent.join("share").join(name).join("assets"),
        );
    }
    append_unique(&mut candidates, installed.clone());
    if let Some(home) = data_home.filter(|path| !path.as_os_str().is_empty()) {
        append_unique(&mut candidates, home.join(name));
    }
    append_unique(&mut candidates, Path::new("/usr/share").join(name));
    (candidates, installed)
}

fn resolve_assets_root() -> PathBuf {
    if let Some(root) = env_root("APP_ASSETS_DIR", is_application_root, "asset bundle") {
        LOG.debug(format_args!("using assets from {}", root.display()));
        return root;
    }
    if let Some(root) = env_root("ASSET_DIR", is_application_root, "asset bundle") {
        LOG.debug(format_args!("using assets from {}", root.display()));
        return root;
    }
    let (candidates, installed) = application_candidates(
        executable_dir().as_deref(),
        Path::new(PREFIX),
        Path::new(DATADIR),
        &application_identity().name,
        user_data_home().as_deref(),
    );
    if let Some(root) = candidates
        .into_iter()
        .find(|path| is_application_root(path))
    {
        LOG.debug(format_args!("using assets from {}", root.display()));
        root
    } else {
        installed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn explicit_roots_validate_retry_and_bypass_discovery() -> Result<(), Box<dyn std::error::Error>>
    {
        let root = tempfile::tempdir()?;
        let lib = root.path().join("library");
        let roots = AssetRoots {
            application: root.path().into(),
            library: lib.clone(),
        };
        let paths = ResourcePaths::default();
        assert!(matches!(
            paths.set_asset_roots(roots.clone()),
            Err(AssetError::InvalidLibrary(_))
        ));
        fs::create_dir_all(&lib)?;
        paths.set_asset_roots(roots.clone())?;
        assert_eq!(paths.library_assets_root()?, lib);
        assert_eq!(paths.assets_root(), root.path());
        assert!(matches!(
            paths.set_asset_roots(roots),
            Err(AssetError::AlreadyStarted)
        ));
        Ok(())
    }

    #[test]
    fn discovers_build_relocatable_and_installed_candidates_in_order() {
        let (candidates, fallback) = application_candidates(
            Some(Path::new("/build/bin")),
            Path::new("/usr"),
            Path::new("share"),
            "app",
            Some(Path::new("/home/user/.local/share")),
        );
        assert_eq!(
            candidates,
            [
                "/build/bin/assets",
                "/build/assets",
                "/build/share/app/assets",
                "/usr/share/app/assets",
                "/home/user/.local/share/app",
                "/usr/share/app",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(fallback, Path::new("/usr/share/app/assets"));
        let (candidates, fallback) =
            application_candidates(None, Path::new("/usr"), Path::new("/data"), "app", None);
        assert_eq!(
            candidates,
            ["/data/app/assets", "/usr/share/app"].map(PathBuf::from)
        );
        assert_eq!(fallback, Path::new("/data/app/assets"));
    }
}
