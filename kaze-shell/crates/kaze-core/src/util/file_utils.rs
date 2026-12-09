use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, OpenOptions, Permissions};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use crate::core::application_identity::{application_env_var, application_identity};

const XDG_BASES: [(&str, &str); 4] = [
    ("XDG_CONFIG_HOME", ".config"),
    ("XDG_DATA_HOME", ".local/share"),
    ("XDG_STATE_HOME", ".local/state"),
    ("XDG_CACHE_HOME", ".cache"),
];
const MAX_BINARY_READ_BYTES: u64 = 256 * 1024 * 1024;

pub const fn private_file_mode() -> u32 {
    0o600
}
pub const fn private_directory_mode() -> u32 {
    0o700
}

pub fn set_private_file_permissions(path: impl AsRef<Path>) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(private_file_mode()))
}

pub fn set_private_directory_permissions(path: impl AsRef<Path>) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(private_directory_mode()))
}

pub fn create_private_directories(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    fs::create_dir_all(path)?;
    set_private_directory_permissions(path)
}

fn nonempty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn expand_user_with(path: &Path, home: Option<&OsStr>) -> PathBuf {
    let Some(home) = home.filter(|home| !home.is_empty()) else {
        return path.to_owned();
    };
    let bytes = path.as_os_str().as_bytes();
    if bytes == b"~" {
        return PathBuf::from(home);
    }
    if let Some(rest) = bytes.strip_prefix(b"~/") {
        return Path::new(home).join(OsStr::from_bytes(rest));
    }
    path.to_owned()
}

pub fn expand_user_path(path: impl AsRef<Path>) -> PathBuf {
    expand_user_with(path.as_ref(), nonempty_env("HOME").as_deref())
}

fn variable_reference(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('$')?;
    if let Some(braced) = text.strip_prefix('{') {
        return braced.split_once('}');
    }
    let first = *text.as_bytes().first()?;
    if !first.is_ascii_alphabetic() && first != b'_' {
        return None;
    }
    let len = text
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    Some(text.split_at(len))
}

fn interpolate_env(
    mut input: &str,
    mut value: impl FnMut(&str) -> Option<OsString>,
    reject_empty: bool,
) -> Option<OsString> {
    let mut out = OsString::new();
    while let Some(dollar) = input.find('$') {
        out.push(&input[..dollar]);
        input = &input[dollar..];
        if let Some((name, rest)) = variable_reference(input) {
            match value(name) {
                Some(value) if !value.is_empty() => out.push(value),
                _ if reject_empty => return None,
                _ => {}
            }
            input = rest;
        } else {
            out.push("$");
            input = &input[1..];
        }
    }
    out.push(input);
    Some(out)
}

pub fn expand_env_vars(input: &str) -> String {
    interpolate_env(input, |name| std::env::var_os(name), false)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn pictures_from_config(home: &Path, config: impl BufRead) -> Option<PathBuf> {
    for line in config.lines().map_while(Result::ok) {
        let Some(raw) = line
            .trim_start_matches([' ', '\t'])
            .strip_prefix("XDG_PICTURES_DIR=")
        else {
            continue;
        };
        let Some(raw) = raw.trim_start_matches([' ', '\t']).strip_prefix('"') else {
            continue;
        };
        let mut value = String::new();
        let mut chars = raw.chars();
        let mut terminated = false;
        while let Some(ch) = chars.next() {
            if ch == '"' {
                terminated = true;
                break;
            }
            value.push(if ch == '\\' {
                chars.next().unwrap_or(ch)
            } else {
                ch
            });
        }
        if terminated {
            if let Some(relative) = value.strip_prefix("$HOME/") {
                return Some(home.join(relative));
            }
            if Path::new(&value).is_absolute() {
                return Some(value.into());
            }
        }
    }
    None
}

pub fn default_pictures_directory() -> PathBuf {
    let home = nonempty_env("HOME");
    if let Some(raw) = nonempty_env("XDG_PICTURES_DIR") {
        let expanded = if let Some(raw) = raw.to_str() {
            interpolate_env(raw, nonempty_env, true)
        } else {
            Some(raw)
        };
        if let Some(expanded) = expanded {
            let resolved = expand_user_with(Path::new(&expanded), home.as_deref());
            if resolved.is_absolute() {
                return resolved;
            }
        }
    }

    let Some(home) = home
        .as_deref()
        .map(Path::new)
        .filter(|home| home.is_absolute())
    else {
        return PathBuf::from("/tmp");
    };
    let config = nonempty_env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    read_regular_file_bounded(config.join("user-dirs.dirs"), 1024 * 1024, false)
        .ok()
        .and_then(|bytes| pictures_from_config(home, BufReader::new(bytes.as_slice())))
        .unwrap_or_else(|| home.join("Pictures"))
}

fn xdg_base_token(path: &str) -> Option<(&'static str, &'static str, &str)> {
    XDG_BASES.iter().find_map(|&(name, default)| {
        let tail = path.strip_prefix('$')?.strip_prefix(name)?;
        (tail.is_empty() || tail.starts_with('/')).then_some((name, default, tail))
    })
}

pub fn expand_xdg_base_dir(path: &str) -> String {
    let Some((variable, default, suffix)) = xdg_base_token(path) else {
        return path.to_owned();
    };
    let base = nonempty_env(variable).or_else(|| {
        let mut home = nonempty_env("HOME")?;
        home.push("/");
        home.push(default);
        Some(home)
    });
    if let Some(mut base) = base {
        base.push(suffix);
        base.to_string_lossy().into_owned()
    } else {
        path.to_owned()
    }
}

pub fn infer_client_config_root(path: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = path
        .components()
        .filter(|part| *part != Component::CurDir)
        .collect();
    for (i, group) in parts.windows(4).enumerate() {
        if group[0].as_os_str() == ".var"
            && group[1].as_os_str() == "app"
            && group[3].as_os_str() == "config"
        {
            return Some(parts[..i + 4].iter().collect());
        }
    }
    for current in path.ancestors().skip(1) {
        if current.file_name() == Some(OsStr::new("themes")) {
            let parent = current.parent()?;
            if parent.file_name() == Some(OsStr::new("extensions")) {
                return parent.parent().map(Path::to_owned);
            }
            if let Some(grandparent) = parent
                .parent()
                .filter(|p| p.file_name() == Some(OsStr::new("extensions")))
            {
                return grandparent.parent().map(Path::to_owned);
            }
            return Some(parent.to_owned());
        }
    }
    None
}

pub fn is_output_path_applicable(output_path: &str) -> bool {
    let resolved = expand_user_path(expand_xdg_base_dir(output_path));
    infer_client_config_root(&resolved).is_none_or(|root| root.exists())
}

pub fn xdg_path_for_display(raw: &str) -> String {
    if let Some((_, default, suffix)) = xdg_base_token(raw) {
        return format!("~/{default}{suffix}");
    }
    if !raw.starts_with("~/") {
        if let Some(home) = nonempty_env("HOME") {
            if let Some(suffix) = raw
                .strip_prefix(home.to_string_lossy().as_ref())
                .filter(|s| s.is_empty() || s.starts_with('/'))
            {
                return format!("~{suffix}");
            }
        }
    }
    raw.to_owned()
}

pub fn contains_path(paths: &[PathBuf], path: &Path) -> bool {
    paths.iter().any(|candidate| candidate == path)
}

pub fn read_small_text_file(path: impl AsRef<Path>) -> Option<String> {
    const MAX_SMALL_TEXT_BYTES: u64 = 64 * 1024;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut buffer = String::new();
    let bytes = BufReader::new(file.take(MAX_SMALL_TEXT_BYTES))
        .read_line(&mut buffer)
        .ok()?;
    if bytes == 0 || buffer == "\n" {
        return None;
    }
    buffer.truncate(buffer.trim_end_matches(['\n', '\r', ' ', '\t']).len());
    Some(buffer)
}

pub fn application_xdg_dir(override_suffix: &str, xdg_var: &str, home_fallback: &str) -> PathBuf {
    let mut path = match nonempty_env(&application_env_var(override_suffix))
        .or_else(|| nonempty_env(xdg_var))
    {
        Some(path) => path,
        None => {
            let Some(mut home) = nonempty_env("HOME") else {
                return PathBuf::new();
            };
            home.push("/");
            home.push(home_fallback);
            home
        }
    };
    path.push("/");
    path.push(application_identity().name);
    path.into()
}

pub fn config_dir() -> PathBuf {
    application_xdg_dir("CONFIG_HOME", "XDG_CONFIG_HOME", ".config")
}
pub fn state_dir() -> PathBuf {
    application_xdg_dir("STATE_HOME", "XDG_STATE_HOME", ".local/state")
}
pub fn data_dir() -> PathBuf {
    application_xdg_dir("DATA_HOME", "XDG_DATA_HOME", ".local/share")
}

pub fn read_regular_file_bounded(
    path: impl AsRef<Path>,
    max_bytes: u64,
    no_follow: bool,
) -> io::Result<Vec<u8>> {
    let mut flags = libc::O_NONBLOCK | libc::O_CLOEXEC;
    if no_follow {
        flags |= libc::O_NOFOLLOW;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a bounded regular file",
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds maximum byte limit",
        ));
    }
    Ok(bytes)
}

pub fn read_binary_file(path: impl AsRef<Path>) -> Vec<u8> {
    let path = expand_user_path(path);
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
    else {
        return Vec::new();
    };
    let Ok(metadata) = file.metadata() else {
        return Vec::new();
    };
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_BINARY_READ_BYTES {
        return Vec::new();
    }
    let mut data = Vec::with_capacity(metadata.len() as usize);
    if file
        .take(MAX_BINARY_READ_BYTES + 1)
        .read_to_end(&mut data)
        .is_err()
        || data.is_empty()
        || data.len() as u64 > MAX_BINARY_READ_BYTES
    {
        return Vec::new();
    }
    data
}

fn lexical_normal(path: &Path) -> PathBuf {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() {
        return PathBuf::new();
    }
    let absolute = path.is_absolute();
    let mut parts = Vec::<&[u8]>::new();
    let mut trailing = false;
    for part in bytes.split(|&byte| byte == b'/') {
        trailing = match part {
            b"" | b"." => true,
            b".." if parts.last().is_some_and(|&last| last != b"..") => {
                parts.pop();
                true
            }
            b".." if absolute => true,
            _ => {
                parts.push(part);
                false
            }
        };
    }
    if parts.is_empty() && !absolute {
        return PathBuf::from(".");
    }
    let mut normalized = if absolute { vec![b'/'] } else { Vec::new() };
    normalized.extend_from_slice(&parts.join(&b'/'));
    if trailing && parts.last().is_some_and(|&last| last != b"..") {
        normalized.push(b'/');
    }
    OsString::from_vec(normalized).into()
}

pub fn resolve_path(path: &str, base_dir: Option<&Path>) -> PathBuf {
    if path.is_empty() || path.starts_with("color:") {
        return path.into();
    }
    let mut resolved = expand_user_path(path);
    if resolved.is_relative() {
        if let Some(base) = base_dir.filter(|base| !base.as_os_str().is_empty()) {
            resolved = base.join(resolved);
        } else if let Ok(absolute) = std::path::absolute(&resolved) {
            resolved = absolute;
        } else {
            return path.into();
        }
    }
    lexical_normal(&resolved)
}

pub fn normalize_wallpaper_path(path: &str) -> String {
    if path.is_empty() || path.starts_with("color:") {
        return path.to_owned();
    }
    let expanded = expand_user_path(path);
    let absolute = std::path::absolute(&expanded).unwrap_or(expanded);
    lexical_normal(&absolute).to_string_lossy().into_owned()
}

pub fn walk_directory_tree(
    root: impl AsRef<Path>,
    mut on_directory: impl FnMut(&DirEntry) -> bool,
    mut on_file: impl FnMut(&DirEntry),
) {
    const MAX_WALK_DEPTH: usize = 64;
    let root = root.as_ref();
    let (Ok(canonical), Ok(entries)) = (root.canonicalize(), root.read_dir()) else {
        return;
    };
    let mut claimed = HashSet::from([canonical]);
    let mut stack = vec![entries];
    while let Some(entries) = stack.last_mut() {
        let entry = match entries.next() {
            Some(Ok(entry)) => entry,
            Some(Err(error)) if error.kind() == io::ErrorKind::PermissionDenied => continue,
            Some(Err(_)) => {
                stack.pop();
                continue;
            }
            None => {
                stack.pop();
                continue;
            }
        };
        let path = entry.path();
        if !path.is_dir() {
            on_file(&entry);
            continue;
        }
        if stack.len() < MAX_WALK_DEPTH
            && path
                .canonicalize()
                .is_ok_and(|target| claimed.insert(target))
            && on_directory(&entry)
        {
            if let Ok(entries) = path.read_dir() {
                stack.push(entries);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::unix::fs::symlink;

    #[test]
    fn creates_private_paths_and_reads_exact_initial_file_size() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a/b/config");
        create_private_directories(path.parent().expect("parent"))?;
        fs::write(&path, "value  \r\nnext\n")?;
        set_private_file_permissions(&path)?;
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        assert_eq!(
            path.parent()
                .expect("parent")
                .metadata()?
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(read_small_text_file(&path).as_deref(), Some("value"));
        assert_eq!(read_binary_file(&path), b"value  \r\nnext\n");
        fs::write(&path, "  \n")?;
        assert_eq!(read_small_text_file(&path).as_deref(), Some(""));
        fs::write(&path, "\n")?;
        assert_eq!(read_small_text_file(&path), None);
        File::options()
            .write(true)
            .open(&path)?
            .set_len(MAX_BINARY_READ_BYTES + 1)?;
        assert!(read_binary_file(&path).is_empty());
        Ok(())
    }

    #[test]
    fn environment_and_paths_preserve_literal_shell_syntax() {
        let lookup = |name: &str| (name == "A_1").then(|| OsString::from("/value"));
        assert_eq!(
            interpolate_env("$A_1/${A_1}/$NA/$1/${oops", lookup, false).expect("expansion"),
            "/value//value//$1/${oops"
        );
        assert!(interpolate_env("$NA", lookup, true).is_none());
        assert_eq!(
            expand_user_with(Path::new("~/a"), Some(OsStr::new("/home/x"))),
            Path::new("/home/x/a")
        );
        assert_eq!(
            expand_user_with(Path::new("~other/a"), Some(OsStr::new("/home/x"))),
            Path::new("~other/a")
        );
        assert_eq!(
            resolve_path("a/../b/.", Some(Path::new("/base"))).as_os_str(),
            "/base/b/"
        );
        assert_eq!(
            resolve_path("color:#aabbcc", Some(Path::new("/base"))),
            Path::new("color:#aabbcc")
        );
        assert_eq!(
            xdg_path_for_display("$XDG_DATA_HOME/app"),
            "~/.local/share/app"
        );
        assert_eq!(
            xdg_path_for_display("$XDG_DATA_HOME2/app"),
            "$XDG_DATA_HOME2/app"
        );
    }

    #[test]
    fn picture_config_and_client_root_discovery() {
        let config = b"XDG_PICTURES_DIR =\"/ignored\"\n XDG_PICTURES_DIR= \"$HOME/Some\\ Space\"\n";
        assert_eq!(
            pictures_from_config(Path::new("/home/test"), &config[..]),
            Some("/home/test/Some Space".into())
        );
        for (path, root) in [
            (
                "/home/test/.var/app/app.test/config/themes/t.css",
                "/home/test/.var/app/app.test/config",
            ),
            (
                "/home/test/.config/app/themes/sub/t.css",
                "/home/test/.config/app",
            ),
            (
                "/home/test/.config/app/extensions/extension/themes/t.css",
                "/home/test/.config/app",
            ),
        ] {
            assert_eq!(infer_client_config_root(Path::new(path)), Some(root.into()));
        }
    }

    #[test]
    fn follows_new_directories_once_and_honors_pruning() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("a"))?;
        fs::create_dir(root.join("skip"))?;
        fs::write(root.join("a/x"), "")?;
        fs::write(root.join("skip/y"), "")?;
        symlink("a", root.join("alias"))?;
        symlink("..", root.join("a/cycle"))?;
        let mut directories = Vec::new();
        let mut files = Vec::new();
        walk_directory_tree(
            root,
            |entry| {
                let name = entry.file_name();
                let descend = name != "skip";
                directories.push(name);
                descend
            },
            |entry| files.push(entry.file_name()),
        );
        assert_eq!(directories.len(), 2);
        assert_eq!(files, [OsString::from("x")]);
        Ok(())
    }

    #[test]
    fn small_text_and_binary_reads_reject_fifos_without_blocking() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let fifo = dir.path().join("pipe");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_bytes()).expect("cstr");
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(read_small_text_file(&fifo), None);
        assert!(read_binary_file(&fifo).is_empty());
        Ok(())
    }
}
