use std::io;
use std::path::Path;

use kaze_core::util::file_utils::read_regular_file_bounded;
use serde_json::{Map, Value};

use super::write_json;

fn load(path: &Path) -> Map<String, Value> {
    if let Some(Value::Object(settings)) = read_regular_file_bounded(path, 1024 * 1024, false)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        settings
    } else {
        Map::new()
    }
}

pub fn get(path: &Path, key: &str) -> Option<String> {
    match load(path).remove(key)? {
        Value::String(value) => Some(value),
        _ => None,
    }
}

pub fn set(path: &Path, key: &str, value: &str) -> io::Result<()> {
    let mut settings = load(path);
    settings.insert(key.into(), value.into());
    write_json(path, &settings)
}
