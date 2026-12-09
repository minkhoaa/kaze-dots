use std::collections::HashMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicU64, Ordering};

use kaze_core::util::file_utils::{expand_xdg_base_dir, read_regular_file_bounded};

#[derive(Debug, Default, Eq, PartialEq)]
#[must_use]
pub struct KdeColorSchemeApplyResult {
    pub success: bool,
    pub error: String,
    pub notification_error: String,
}

#[derive(Clone, Copy)]
struct Key<'a> {
    name: &'a [u8],
    value: &'a [u8],
}

enum Line<'a> {
    Original(&'a [u8]),
    Updated(Key<'a>),
}

#[derive(Default)]
struct Section<'a> {
    name: &'a [u8],
    header: Option<&'a [u8]>,
    lines: Vec<Line<'a>>,
    keys: Vec<Key<'a>>,
    key_lines: HashMap<&'a [u8], usize>,
}

#[derive(Default)]
struct Document<'a> {
    prefix: Vec<&'a [u8]>,
    sections: Vec<Section<'a>>,
    section_indices: HashMap<&'a [u8], usize>,
}

fn trim(mut line: &[u8]) -> &[u8] {
    const fn is_space(ch: u8) -> bool {
        ch.is_ascii_whitespace() || ch == b'\x0b'
    }
    while line.first().is_some_and(|&ch| is_space(ch)) {
        line = &line[1..];
    }
    while line.last().is_some_and(|&ch| is_space(ch)) {
        line = &line[..line.len() - 1];
    }
    line
}

fn is_comment_or_blank(trimmed: &[u8]) -> bool {
    matches!(trimmed.first(), None | Some(b'#' | b';'))
}

fn read_config(path: &Path, required: bool) -> Result<Vec<u8>, String> {
    match read_regular_file_bounded(path, 4 * 1024 * 1024, false) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !required => Ok(Vec::new()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(format!(
            "failed to load {}: file does not exist",
            path.display()
        )),
        Err(error) => Err(format!("failed to read {}: {error}", path.display())),
    }
}

fn parse_config<'a>(text: &'a [u8], path: &Path) -> Result<Document<'a>, String> {
    let mut document = Document::default();
    for (index, line) in text.split_inclusive(|&ch| ch == b'\n').enumerate() {
        let line = line.strip_suffix(b"\n").map_or(line, |line| line);
        let line = line.strip_suffix(b"\r").map_or(line, |line| line);
        let trimmed = trim(line);
        let error = |problem| format!("{problem} at {}:{}", path.display(), index + 1);
        if is_comment_or_blank(trimmed) {
            if let Some(section) = document.sections.last_mut() {
                section.lines.push(Line::Original(line));
            } else {
                document.prefix.push(line);
            }
        } else if trimmed.starts_with(b"[") {
            if trimmed.len() < 3 || !trimmed.ends_with(b"]") {
                return Err(error("invalid group"));
            }
            let name = &trimmed[1..trimmed.len() - 1];
            if document
                .section_indices
                .insert(name, document.sections.len())
                .is_some()
            {
                return Err(error("duplicate or empty group"));
            }
            document.sections.push(Section {
                name,
                header: Some(line),
                ..Section::default()
            });
        } else {
            let (Some(section), Some(equals)) = (
                document.sections.last_mut(),
                trimmed.iter().position(|&ch| ch == b'='),
            ) else {
                return Err(error("invalid key"));
            };
            let name = trim(&trimmed[..equals]);
            if name.is_empty()
                || section
                    .key_lines
                    .insert(name, section.lines.len())
                    .is_some()
            {
                return Err(error("duplicate or empty key"));
            }
            section.keys.push(Key {
                name,
                value: trim(&trimmed[equals + 1..]),
            });
            section.lines.push(Line::Original(line));
        }
    }
    Ok(document)
}

fn merge_config<'a>(destination: &mut Document<'a>, source: Document<'a>) {
    for mut source in source.sections {
        if let Some(&index) = destination.section_indices.get(source.name) {
            let section = &mut destination.sections[index];
            let insert_at = section
                .key_lines
                .values()
                .max()
                .map_or(0, |index| index + 1);
            source.keys.retain(|key| {
                if let Some(&line_index) = section.key_lines.get(key.name) {
                    section.lines[line_index] = Line::Updated(*key);
                    false
                } else {
                    true
                }
            });
            section.lines.splice(
                insert_at..insert_at,
                source.keys.into_iter().map(Line::Updated),
            );
        } else {
            destination.sections.push(Section {
                name: source.name,
                lines: source.keys.into_iter().map(Line::Updated).collect(),
                ..Section::default()
            });
        }
    }
}

fn serialize_config(document: &Document<'_>) -> Vec<u8> {
    let mut text = Vec::new();
    for line in &document.prefix {
        text.extend_from_slice(line);
        text.push(b'\n');
    }
    for (index, section) in document.sections.iter().enumerate() {
        if index != 0
            && !matches!(
                document.sections[index - 1].lines.last(),
                Some(Line::Original(b""))
            )
        {
            text.push(b'\n');
        }
        if let Some(header) = section.header {
            text.extend_from_slice(header);
        } else {
            text.push(b'[');
            text.extend_from_slice(section.name);
            text.push(b']');
        }
        text.push(b'\n');
        for line in &section.lines {
            match line {
                Line::Original(line) => text.extend_from_slice(line),
                Line::Updated(key) => {
                    text.extend_from_slice(key.name);
                    text.push(b'=');
                    text.extend_from_slice(key.value);
                }
            }
            text.push(b'\n');
        }
    }
    text
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir if normalized.file_name().is_some_and(|name| name != "..") => {
                normalized.pop();
            }
            Component::ParentDir if normalized.has_root() => {}
            Component::CurDir => {}
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

pub(crate) fn write_target(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_owned();
    for hops in 0..=40 {
        match fs::symlink_metadata(&current) {
            Ok(status) if status.is_symlink() => {}
            Ok(_) => return Ok(current),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(current),
            Err(error) => return Err(error),
        }
        if hops == 0 {
            match fs::canonicalize(&current) {
                Ok(target) => return Ok(target),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let link = fs::read_link(&current)?;
        let next = if link.is_absolute() {
            link
        } else {
            current.with_file_name(link)
        };
        current = normalize_lexical(&next);
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

pub(crate) fn write_atomic(
    path: &Path,
    contents: &[u8],
    permissions: Option<Permissions>,
    durable: bool,
) -> io::Result<()> {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent directory"))?;
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }
    let pid = process::id();
    let (temp, mut file) = loop {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".kaze-{pid}-{id}.tmp"));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_CLOEXEC);
        if let Some(permissions) = &permissions {
            options.mode(permissions.mode());
        }
        match options.open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(contents)?;
        if durable {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn merge_kde_color_scheme(scheme_path: &Path, kde_globals_path: &Path) -> Result<(), String> {
    let scheme_text = read_config(scheme_path, true)?;
    let scheme = parse_config(&scheme_text, scheme_path)?;
    if scheme.sections.is_empty() {
        return Err(format!(
            "color scheme contains no groups: {}",
            scheme_path.display()
        ));
    }

    let globals_text = read_config(kde_globals_path, false)?;
    let mut globals = parse_config(&globals_text, kde_globals_path)?;
    merge_config(&mut globals, scheme);
    let serialized = serialize_config(&globals);
    let permissions = fs::metadata(kde_globals_path)
        .ok()
        .map(|status| Permissions::from_mode(status.permissions().mode() & 0o777));
    write_target(kde_globals_path)
        .and_then(|path| write_atomic(&path, &serialized, permissions, true))
        .map_err(|_| format!("failed to write {}", kde_globals_path.display()))
}

fn notify_kde_color_scheme_changed() -> Result<(), String> {
    let output = Command::new("busctl")
        .args([
            "--user",
            "emit",
            "/KGlobalSettings",
            "org.kde.KGlobalSettings",
            "notifyChange",
            "ii",
            "0",
            "0",
        ])
        .output()
        .map_err(|error| format!("failed to run busctl: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.trim();
    Err(if message.is_empty() {
        format!("busctl exited with {}", output.status)
    } else {
        message.to_owned()
    })
}

pub fn apply_kde_color_scheme(scheme_path: &Path) -> KdeColorSchemeApplyResult {
    let globals_path = PathBuf::from(expand_xdg_base_dir("$XDG_CONFIG_HOME/kdeglobals"));
    let mut result = KdeColorSchemeApplyResult::default();
    if !globals_path.is_absolute() {
        result.error = "failed to resolve $XDG_CONFIG_HOME/kdeglobals".to_owned();
    } else if let Err(error) = merge_kde_color_scheme(scheme_path, &globals_path) {
        result.error = error;
    } else {
        result.success = true;
        if let Err(error) = notify_kde_color_scheme_changed() {
            result.notification_error = error;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn merge_keeps_existing_layout_through_symlink_and_preserves_mode(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let target = folder.path().join("globals");
        let globals = folder.path().join("kdeglobals");
        let scheme = folder.path().join("scheme.colors");
        fs::write(&target, b"# original\xff\r\n [General] \r\n Theme = old\r\nExtra = keep\r\n; footer\r\n\r\n[Unrelated]\r\nKeep=on")?;
        fs::set_permissions(&target, Permissions::from_mode(0o640))?;
        symlink("globals", &globals)?;
        fs::write(&scheme, "# not imported\n[General]\nTheme = new\nName = kaze-shell\n[Colors:Header][Inactive]\nForegroundNormal = 6,5,4\n")?;
        merge_kde_color_scheme(&scheme, &globals)?;
        assert!(fs::symlink_metadata(&globals)?.is_symlink());
        assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o640);
        assert_eq!(fs::read(&target)?, b"# original\xff\n [General] \nTheme=new\nExtra = keep\nName=kaze-shell\n; footer\n\n[Unrelated]\nKeep=on\n\n[Colors:Header][Inactive]\nForegroundNormal=6,5,4\n");
        Ok(())
    }

    #[test]
    fn invalid_or_missing_scheme_and_invalid_globals_are_not_written() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let scheme = folder.path().join("scheme.colors");
        let globals = folder.path().join("kdeglobals");
        assert!(merge_kde_color_scheme(&scheme, &globals).is_err());
        assert!(!globals.exists());
        let valid = b"[General]\nKeep=yes\n";
        fs::write(&globals, valid)?;
        for invalid in [
            "# no groups\n",
            "[bad\n",
            "[G]\nK=1\nK=2\n",
            "[G]\n[G]\n",
            "K=1\n",
        ] {
            fs::write(&scheme, invalid)?;
            assert!(merge_kde_color_scheme(&scheme, &globals).is_err());
            assert_eq!(fs::read(&globals)?, valid);
        }
        fs::write(&scheme, "[General]\nNew=1\n")?;
        let invalid = b"[General]\n=invalid\n";
        fs::write(&globals, invalid)?;
        assert!(merge_kde_color_scheme(&scheme, &globals).is_err());
        assert_eq!(fs::read(&globals)?, invalid);
        Ok(())
    }

    #[test]
    fn merge_creates_a_missing_symlink_target() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let globals = folder.path().join("kdeglobals");
        let scheme = folder.path().join("scheme.colors");
        symlink("absent/../actual/kdeglobals", &globals)?;
        fs::write(&scheme, "[General]\nTheme = new\n")?;
        merge_kde_color_scheme(&scheme, &globals)?;
        assert!(fs::symlink_metadata(&globals)?.is_symlink());
        assert_eq!(
            fs::read(folder.path().join("actual/kdeglobals"))?,
            b"[General]\nTheme=new\n"
        );
        assert!(!folder.path().join("absent").exists());
        Ok(())
    }

    #[test]
    fn write_target_follows_multi_hop_dangling_symlinks_and_rejects_cycles(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let links = folder.path().join("links");
        fs::create_dir(&links)?;
        let first = folder.path().join("kdeglobals");
        let second = links.join("inner");
        symlink("links/inner", &first)?;
        symlink("../final/kdeglobals", &second)?;

        let scheme = folder.path().join("scheme.colors");
        fs::write(&scheme, "[General]\nTheme = multi\n")?;
        merge_kde_color_scheme(&scheme, &first)?;
        assert!(fs::symlink_metadata(&first)?.is_symlink());
        assert!(fs::symlink_metadata(&second)?.is_symlink());
        assert_eq!(
            fs::read(folder.path().join("final/kdeglobals"))?,
            b"[General]\nTheme=multi\n"
        );

        let cycle_a = links.join("cycle_a");
        let cycle_b = links.join("cycle_b");
        symlink("cycle_b", &cycle_a)?;
        symlink("cycle_a", &cycle_b)?;
        assert_eq!(
            write_target(&cycle_a)
                .err()
                .and_then(|err| err.raw_os_error()),
            Some(libc::ELOOP)
        );
        Ok(())
    }
}
