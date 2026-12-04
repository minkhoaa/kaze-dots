use std::os::unix::ffi::OsStrExt;
use std::{
    env, io,
    path::{Path, PathBuf},
};

pub fn socket_path(runtime: &Path, display: &str) -> io::Result<PathBuf> {
    if !runtime.is_absolute() || display.is_empty() || display.contains(['/', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid runtime directory or display",
        ));
    }
    let path = runtime.join(format!("kaze-dmenu-{display}.sock"));
    if path.as_os_str().as_bytes().len() >= 108 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path too long",
        ));
    }
    Ok(path)
}

pub fn resolve_dmenu_socket_path() -> io::Result<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is not set"))?;
    let display = env::var("WAYLAND_DISPLAY")
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    socket_path(Path::new(&runtime), &display)
}
