use std::{
    io,
    path::{Path, PathBuf},
};

use serde_json::{json, Value};

use super::niri_event_handler::State;
use crate::compositor_runtime::{LineRuntime, ReplyBoundary, Request};

pub type Runtime = LineRuntime<State>;

pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("NIRI_SOCKET")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub fn request(path: &Path, value: &Value) -> io::Result<Request> {
    Request::connect(
        path,
        format!("{value}\n").as_bytes(),
        ReplyBoundary::Line,
        false,
    )
}

pub fn action(value: Value) -> Value {
    json!({"Action": value})
}
