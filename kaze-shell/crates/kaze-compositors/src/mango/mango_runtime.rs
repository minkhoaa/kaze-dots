use std::{
    io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::mango_workspace_backend::State;
use crate::compositor_runtime::{LineRuntime, ReplyBoundary, Request};

pub type Runtime = LineRuntime<State>;

pub fn socket_path() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("MANGO_INSTANCE_SIGNATURE")?);
    path.metadata()
        .ok()?
        .file_type()
        .is_socket()
        .then_some(path)
}

pub fn request(path: &Path, command: &str) -> io::Result<Request> {
    crate::hyprland::hyprland_runtime::safe_argument(command).ok_or(io::ErrorKind::InvalidInput)?;
    Request::connect(
        path,
        format!("{command}\n").as_bytes(),
        ReplyBoundary::Line,
        false,
    )
}

pub fn dispatch(command: &str) -> String {
    format!("dispatch {command}")
}

pub fn accepted(value: &Value) -> bool {
    value["success"].as_bool() == Some(true)
}
