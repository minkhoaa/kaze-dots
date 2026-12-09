use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kaze_core::util::file_utils::read_regular_file_bounded;
use serde_json::{json, Value};

use super::write_json;

pub const EXTENSION_ID: &str = "pywalfox@frewacom.org";
pub const NAME: &str = "pywalfox";
pub const DESCRIPTION: &str = "Kaze Shell Firefox theme native messaging host";
const LEGACY_DESCRIPTION: &str = "Kaze Shell Pywalfox native messaging host";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Ownership {
    #[default]
    Missing,
    KazeShell,
    Foreign,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inspection {
    pub ownership: Ownership,
    pub host_path: Option<PathBuf>,
}

pub fn inspect(path: &Path) -> Inspection {
    if matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound) {
        return Inspection::default();
    }
    let mut result = Inspection {
        ownership: Ownership::Foreign,
        host_path: None,
    };
    if let Ok(bytes) = read_regular_file_bounded(path, 1024 * 1024, false) {
        if let Ok(root) = serde_json::from_slice::<Value>(&bytes) {
            result.host_path = root.get("path").and_then(Value::as_str).map(PathBuf::from);
            if matches!(
                root.get("description").and_then(Value::as_str),
                Some(DESCRIPTION | LEGACY_DESCRIPTION)
            ) {
                result.ownership = Ownership::KazeShell;
            }
        }
    }
    result
}

pub fn install(path: &Path, host_executable: &Path) -> Result<(), String> {
    if !host_executable.is_file() {
        return Err("kaze-shell executable not found".into());
    }
    let canonical = host_executable
        .canonicalize()
        .map_err(|error| format!("failed to resolve {}: {error}", host_executable.display()))?;
    let host = canonical
        .to_str()
        .ok_or("native messaging executable path is not UTF-8")?;
    write_json(
        path,
        &json!({
            "name": NAME,
            "description": DESCRIPTION,
            "path": host,
            "type": "stdio",
            "allowed_extensions": [EXTENSION_ID],
        }),
    )
    .map_err(|error| format!("failed to write {}: {error}", path.display()))
}

pub fn uninstall(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
