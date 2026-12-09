use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use kaze_core::util::file_utils::read_regular_file_bounded;

use super::{atomic_write, settings};

pub fn default_profile_path(root: &Path) -> Option<PathBuf> {
    let bytes = read_regular_file_bounded(root.join("profiles.ini"), 1024 * 1024, false).ok()?;
    let ini = String::from_utf8(bytes).ok()?;
    let mut section = "";
    let mut install_default = "";
    let mut profile_path = "";
    let mut profile_relative = true;
    for line in ini.lines() {
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            match (section, key) {
                ("Profile0", "Path") => profile_path = value,
                ("Profile0", "IsRelative") => profile_relative = value == "1",
                (section, "Default") if section.starts_with("Install") => install_default = value,
                _ => (),
            }
        }
    }
    if !install_default.is_empty() {
        let path = root.join(install_default);
        if path.is_dir() {
            return Some(path);
        }
    }
    if profile_path.is_empty() {
        return None;
    }
    let path = if profile_relative {
        root.join(profile_path)
    } else {
        PathBuf::from(profile_path)
    };
    path.is_dir().then_some(path)
}

pub fn firefox_chrome_path(
    settings_path: &Path,
    xdg_profiles: &Path,
    legacy_profiles: &Path,
) -> Result<PathBuf, String> {
    let override_root =
        settings::get(settings_path, "profile_path").filter(|path| !path.is_empty());
    let root = if let Some(path) = override_root.as_deref() {
        Path::new(path)
    } else if xdg_profiles.join("profiles.ini").is_file() {
        xdg_profiles
    } else {
        legacy_profiles
    };
    let chrome = default_profile_path(root)
        .ok_or("Could not find profiles.ini in Firefox profiles folder")?
        .join("chrome");
    fs::create_dir_all(&chrome)
        .map_err(|error| format!("Could not create chrome folder: {error}"))?;
    Ok(chrome)
}

fn filename(name: &str) -> Result<std::borrow::Cow<'_, str>, String> {
    let path = Path::new(name);
    if path.file_name() != Some(path.as_os_str())
        || !matches!(path.components().next(), Some(Component::Normal(_)))
        || name.as_bytes().contains(&0)
    {
        return Err("Invalid custom CSS filename".into());
    }
    if name.ends_with(".css") {
        Ok(name.into())
    } else {
        Ok(format!("{name}.css").into())
    }
}

pub fn enable(chrome: &Path, assets: &Path, name: &str) -> Result<String, String> {
    let filename = filename(name)?;
    if !assets.is_dir() {
        return Err("Could not locate shipped Firefox theme CSS assets".into());
    }
    let copy = || {
        let content = read_regular_file_bounded(assets.join(&*filename), 4 * 1024 * 1024, false)?;
        atomic_write(&chrome.join(&*filename), |out| out.write_all(&content))
    };
    copy().map_err(|error| format!("Could not copy custom CSS to folder: {error}"))?;
    Ok(format!("Custom CSS: {filename} has been enabled"))
}

pub fn disable(chrome: &Path, name: &str) -> Result<String, String> {
    let filename = filename(name)?;
    let path = chrome.join(&*filename);
    let result = match fs::metadata(&path) {
        Ok(info) if info.is_file() => fs::remove_file(&path),
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    result.map_err(|error| format!("Could not remove custom CSS: {error}"))?;
    Ok(format!("Custom CSS: {filename} has been disabled"))
}

pub fn set_font_size(chrome: &Path, name: &str, size: i32) -> Result<String, String> {
    let path = chrome.join(&*filename(name)?);
    let content = read_regular_file_bounded(&path, 4 * 1024 * 1024, false)
        .map_err(|_| "Could not set font size: file not found")?;
    atomic_write(&path, |out| {
        const PROPERTY: &[u8] = b"--pywalfox-font-size:";
        for line in content.split_inclusive(|&byte| byte == b'\n') {
            if line
                .windows(PROPERTY.len())
                .any(|window| window == PROPERTY)
            {
                writeln!(out, "  --pywalfox-font-size: {size}px;")?;
            } else {
                out.write_all(line)?;
                if !line.ends_with(b"\n") {
                    out.write_all(b"\n")?;
                }
            }
        }
        Ok(())
    })
    .map_err(|error| format!("Could not set font size: write failed: {error}"))?;
    Ok(format!("Font size was set to: {size}"))
}
