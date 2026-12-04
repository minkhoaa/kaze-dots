use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use super::write_json;

fn load(path: &Path) -> Map<String, Value> {
    if let Some(Value::Object(settings)) = fs::read(path)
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
