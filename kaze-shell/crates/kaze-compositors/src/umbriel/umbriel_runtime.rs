use std::{
    io,
    path::{Path, PathBuf},
};

use serde_json::{json, Map, Value};

use super::umbriel_event_handler::State;
use crate::compositor_runtime::{LineRuntime, ReplyBoundary, Request};

pub type Runtime = LineRuntime<State>;

pub fn socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("UMBRIEL_SOCKET").filter(|s| !s.is_empty()) {
        return Some(path.into());
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty())?;
    let display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|s| !s.is_empty() && !s.contains('/'))?;
    Some(PathBuf::from(dir).join(format!("umbriel-{display}.sock")))
}

pub fn request(path: &Path, value: &Value) -> io::Result<Request> {
    Request::connect(
        path,
        format!("{value}\n").as_bytes(),
        ReplyBoundary::Line,
        false,
    )
}

pub fn command(command: &str) -> Value {
    json!({"cmd": command})
}

pub fn action(action: &str, mut fields: Map<String, Value>) -> Value {
    fields.insert("cmd".into(), Value::String("action".into()));
    fields.insert("action".into(), Value::String(action.into()));
    fields.into()
}

pub fn simple_action(name: &str) -> Value {
    action(name, Map::new())
}

pub fn accepted(value: &Value) -> Option<&Value> {
    if value.get("err").is_some() {
        return None;
    }
    value.get("ok")
}
