use crate::freedesktop_key_file::{
    parse_bool, parse_key_file, split_list, unescape_value, KeyFile, ParseError, Section,
};
use crate::process::{self, data_home, nonempty_env};
use std::collections::{BTreeMap, HashSet};
use std::ffi::CString;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DesktopEntryOrigin {
    #[default]
    Unknown,
    User,
    System,
    Flatpak,
    Snap,
    Nix,
    AppImage,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DesktopAction {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub name_lower: String,
    pub exec_lower: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    pub id: String,
    pub path: PathBuf,
    pub origin: DesktopEntryOrigin,
    pub name: String,
    pub generic_name: String,
    pub comment: String,
    pub exec: String,
    pub icon: String,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub mime_types: Vec<String>,
    pub startup_wm_class: String,
    pub working_dir: PathBuf,
    pub startup_notify: bool,
    pub terminal: bool,
    pub dbus_activatable: bool,
    pub no_display: bool,
    pub name_lower: String,
    pub localized_names_lower: Vec<String>,
    pub generic_name_lower: String,
    pub keywords_lower: String,
    pub categories_lower: String,
    pub startup_wm_class_lower: String,
    pub id_lower: String,
    pub exec_lower: String,
    pub actions: Vec<DesktopAction>,
}

fn locale_key(locale: &str) -> String {
    let (base, modifier) = locale.split_once('@').unwrap_or((locale, ""));
    let base = base.split('.').next().unwrap_or_default();
    if matches!(base, "C" | "POSIX") || base.split(['_', '-']).any(str::is_empty) {
        return String::new();
    }
    let mut key = base.replace('_', "-").to_ascii_lowercase();
    if !modifier.is_empty() {
        key.push('@');
        key.push_str(&modifier.to_ascii_lowercase());
    }
    key
}

fn locale_candidates(locale: &str) -> Vec<String> {
    let key = locale_key(locale);
    if key.is_empty() {
        return Vec::new();
    }
    let (base, modifier) = key.split_once('@').unwrap_or((&key, ""));
    let parts = base.split('-').collect::<Vec<_>>();
    let language = parts[0];
    let script_index = parts
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, s)| s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|(i, _)| i);
    let script = script_index.map(|i| parts[i]);
    let region = parts
        .iter()
        .skip(1)
        .find(|s| {
            (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
                || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .copied();
    let mut result = Vec::new();
    if !modifier.is_empty() {
        result.push(key.clone());
    }
    let inferred = match (language, region) {
        ("zh", Some("cn" | "sg" | "my")) if script.is_none() => Some("hans"),
        ("zh", Some("tw" | "hk" | "mo")) if script.is_none() => Some("hant"),
        _ => None,
    };
    if let Some(script) = inferred {
        result.push(format!("{language}-{script}-{}", parts[1..].join("-")));
    }
    result.push(base.into());
    if let Some(index) = script_index.filter(|_| region.is_some()) {
        let mut without_script = parts.clone();
        without_script.remove(index);
        result.push(without_script.join("-"));
    }
    if !modifier.is_empty() {
        result.push(format!("{language}@{modifier}"));
    }
    if let Some(script) = script.or(inferred) {
        result.push(format!("{language}-{script}"));
    }
    result.push(language.into());
    result
}

fn values<'a>(section: &'a Section, key: &str) -> BTreeMap<String, &'a str> {
    section
        .iter()
        .filter_map(|(name, value)| {
            let locale = name
                .strip_prefix(key)?
                .strip_prefix('[')?
                .strip_suffix(']')?;
            let locale = locale_key(locale);
            (!locale.is_empty()).then_some((locale, value.as_str()))
        })
        .collect()
}

fn raw<'a>(section: &'a Section, key: &str) -> &'a str {
    section.get(key).map_or("", String::as_str)
}

fn localized<'a>(section: &'a Section, key: &str, candidates: &[String]) -> &'a str {
    let values = values(section, key);
    candidates
        .iter()
        .find_map(|candidate| values.get(candidate).copied())
        .unwrap_or_else(|| raw(section, key))
}

fn visible(desktops: &str, only: &[String], not: &[String]) -> bool {
    for desktop in desktops.split(':').filter(|d| !d.is_empty()) {
        if only.iter().any(|d| d == desktop) {
            return true;
        }
        if not.iter().any(|d| d == desktop) {
            return false;
        }
    }
    only.is_empty()
}

fn origin(path: &Path, user: bool, app_image: bool) -> DesktopEntryOrigin {
    let text = path.to_string_lossy();
    if text.contains("/flatpak/") && text.contains("/exports/share/applications/") {
        DesktopEntryOrigin::Flatpak
    } else if text.contains("/snap/") || text.contains("/snapd/desktop/applications/") {
        DesktopEntryOrigin::Snap
    } else if text.contains("/nix/store/")
        || path
            .canonicalize()
            .is_ok_and(|p| p.starts_with("/nix/store"))
    {
        DesktopEntryOrigin::Nix
    } else if app_image {
        DesktopEntryOrigin::AppImage
    } else if user {
        DesktopEntryOrigin::User
    } else {
        DesktopEntryOrigin::System
    }
}

fn exec_program(mut line: &str) -> &str {
    let mut token = || {
        line = line.trim_start_matches([' ', '\t']);
        if let Some(quoted) = line.strip_prefix('"') {
            let (value, rest) = quoted.split_once('"').unwrap_or((quoted, ""));
            line = rest;
            value
        } else {
            let end = line.find([' ', '\t']).unwrap_or(line.len());
            let (value, rest) = line.split_at(end);
            line = rest;
            value
        }
    };
    let mut program = token();
    if Path::new(program).file_name().is_some_and(|p| p == "env") {
        loop {
            program = token();
            if !program.contains('=') {
                break;
            }
        }
    }
    program
}

fn is_app_image(program: &str, search_path: bool) -> bool {
    let path = Path::new(program);
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("appimage"))
    {
        return true;
    }
    let binary = if program.contains('/') {
        path.to_owned()
    } else if search_path && !program.is_empty() {
        let Some(found) = nonempty_env("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(path))
                .find(|p| process::executable(p))
        }) else {
            return false;
        };
        found
    } else {
        return false;
    };
    let mut header = [0; 10];
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(binary)
        .and_then(|mut f| {
            if !f.metadata()?.is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "not a regular file",
                ));
            }
            f.read_exact(&mut header)
        })
        .is_ok()
        && &header[..4] == b"\x7fELF"
        && &header[8..] == b"AI"
}

fn actions(file: &KeyFile, section: &Section, candidates: &[String]) -> Vec<DesktopAction> {
    split_list(raw(section, "Actions"))
        .into_iter()
        .filter_map(|id| {
            let action = file.section(&format!("Desktop Action {id}"))?;
            let name = unescape_value(localized(action, "Name", candidates));
            let exec = raw(action, "Exec").to_owned();
            if name.is_empty() || exec.is_empty() {
                return None;
            }
            Some(DesktopAction {
                id,
                name_lower: name.to_ascii_lowercase(),
                exec_lower: exec.to_ascii_lowercase(),
                name,
                exec,
                icon: unescape_value(raw(action, "Icon")),
            })
        })
        .collect()
}

pub fn parse_desktop_entry(
    path: &Path,
    id: &str,
    language: &str,
    desktops: &str,
    user: bool,
) -> Result<Option<DesktopEntry>, ParseError> {
    parse_entry(path, id, language, Some(desktops), user)
}

fn parse_entry(
    path: &Path,
    id: &str,
    language: &str,
    desktops: Option<&str>,
    user: bool,
) -> Result<Option<DesktopEntry>, ParseError> {
    let file = parse_key_file(path)?.file;
    let Some(section) = file.section("Desktop Entry") else {
        return Ok(None);
    };
    let get = |key| raw(section, key);
    let boolean = |key| parse_bool(get(key));
    let list = |key| split_list(get(key));
    let try_exec = unescape_value(get("TryExec"));
    if get("Type") != "Application"
        || boolean("Hidden")
        || get("Name").is_empty()
        || desktops.is_some_and(|desktops| {
            boolean("NoDisplay") || !visible(desktops, &list("OnlyShowIn"), &list("NotShowIn"))
        })
        || (!try_exec.is_empty() && !process::command_exists(&try_exec))
    {
        return Ok(None);
    }
    let candidates = locale_candidates(language);
    let translated = |key| localized(section, key, &candidates);
    let name = unescape_value(translated("Name"));
    let generic_name = unescape_value(translated("GenericName"));
    let categories = list("Categories");
    let keywords = split_list(translated("Keywords"));
    let startup_wm_class = unescape_value(get("StartupWMClass"));
    let exec = get("Exec").to_owned();
    let app_image = (get("X-AppImage-Integrate").is_empty() || boolean("X-AppImage-Integrate"))
        && (!get("X-AppImage-Version").is_empty()
            || is_app_image(&try_exec, user)
            || is_app_image(exec_program(&exec), user));
    let name_lower = name.to_ascii_lowercase();
    let mut localized_names_lower = Vec::new();
    for alias in std::iter::once(get("Name")).chain(values(section, "Name").into_values()) {
        let alias = unescape_value(alias).to_ascii_lowercase();
        if !alias.is_empty() && alias != name_lower && !localized_names_lower.contains(&alias) {
            localized_names_lower.push(alias);
        }
    }
    Ok(Some(DesktopEntry {
        id: id.into(),
        path: path.into(),
        origin: origin(path, user, app_image),
        name,
        name_lower,
        generic_name_lower: generic_name.to_ascii_lowercase(),
        generic_name,
        localized_names_lower,
        comment: unescape_value(translated("Comment")),
        exec_lower: exec.to_ascii_lowercase(),
        exec,
        icon: unescape_value(get("Icon")),
        categories_lower: categories.join(";").to_ascii_lowercase(),
        categories,
        keywords_lower: keywords.join(";").to_ascii_lowercase(),
        keywords,
        mime_types: list("MimeType"),
        startup_wm_class_lower: startup_wm_class.to_ascii_lowercase(),
        startup_wm_class,
        working_dir: unescape_value(get("Path")).into(),
        startup_notify: boolean("StartupNotify"),
        terminal: boolean("Terminal"),
        dbus_activatable: boolean("DBusActivatable"),
        no_display: boolean("NoDisplay"),
        id_lower: id.to_ascii_lowercase(),
        actions: actions(&file, section, &candidates),
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSources {
    pub user_data: Option<PathBuf>,
    pub data_dirs: Vec<PathBuf>,
    pub desktops: String,
}

impl DesktopSources {
    pub fn from_environment() -> Self {
        let user_data = data_home();
        let configured = nonempty_env("XDG_DATA_DIRS").unwrap_or_default();
        let mut data_dirs: Vec<_> = std::env::split_paths(&configured)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if let Some(home) = &user_data {
            data_dirs.push(home.join("flatpak/exports/share"));
        }
        data_dirs.extend(
            [
                "/var/lib/flatpak/exports/share",
                "/usr/local/share",
                "/usr/share",
            ]
            .map(PathBuf::from),
        );
        Self {
            user_data,
            data_dirs,
            desktops: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        }
    }

    pub(crate) fn application_dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.user_data
            .iter()
            .chain(&self.data_dirs)
            .map(|p| p.join("applications"))
    }

    pub fn scan(&self, language: &str) -> Vec<DesktopEntry> {
        self.scan_directories(language, |_| {})
    }

    pub fn find_handler(
        &self,
        id: &str,
        language: &str,
    ) -> Result<Option<DesktopEntry>, ParseError> {
        const MAX_DESKTOP_WALK_ENTRIES: usize = 50_000;
        let mut seen = 0usize;
        for dir in self.application_dirs() {
            for child in WalkDir::new(&dir)
                .max_depth(8)
                .sort_by_file_name()
                .into_iter()
                .filter_map(Result::ok)
            {
                seen += 1;
                if seen > MAX_DESKTOP_WALK_ENTRIES {
                    break;
                }
                let path = child.path();
                if desktop_id(&dir, path).is_some_and(|candidate| candidate == id) && path.is_file()
                {
                    return parse_entry(path, id, language, None, self.is_user_entry(path));
                }
            }
        }
        Ok(None)
    }

    fn is_user_entry(&self, path: &Path) -> bool {
        self.user_data
            .as_ref()
            .is_some_and(|p| path.starts_with(p.join("applications")))
    }

    pub(crate) fn scan_directories(
        &self,
        language: &str,
        mut visit: impl FnMut(&Path),
    ) -> Vec<DesktopEntry> {
        const MAX_DESKTOP_WALK_ENTRIES: usize = 50_000;
        let mut entries = Vec::new();
        let mut ids = HashSet::new();
        let mut dirs = HashSet::new();
        let mut seen = 0usize;
        for dir in self.application_dirs().filter(|p| dirs.insert(p.clone())) {
            for child in WalkDir::new(&dir)
                .max_depth(8)
                .sort_by_file_name()
                .into_iter()
                .filter_map(Result::ok)
            {
                seen += 1;
                if seen > MAX_DESKTOP_WALK_ENTRIES {
                    break;
                }
                let path = child.path();
                if child.file_type().is_dir() {
                    visit(path);
                } else if let Some(id) = desktop_id(&dir, path) {
                    if !path.is_file() || !ids.insert(id.clone()) {
                        continue;
                    }
                    if let Ok(Some(entry)) = parse_desktop_entry(
                        path,
                        &id,
                        language,
                        &self.desktops,
                        self.is_user_entry(path),
                    ) {
                        entries.push(entry);
                    }
                }
            }
        }
        let mut collation: Vec<_> = entries
            .into_iter()
            .map(|e| (CString::new(e.name_lower.as_str()).ok(), e))
            .collect();
        collation.sort_by(|(a, left), (b, right)| {
            match (a, b) {
                (Some(a), Some(b)) => unsafe { libc::strcoll(a.as_ptr(), b.as_ptr()) }.cmp(&0),
                _ => a
                    .is_some()
                    .cmp(&b.is_some())
                    .then_with(|| left.name_lower.cmp(&right.name_lower)),
            }
            .then_with(|| left.id.cmp(&right.id))
        });
        collation.into_iter().map(|(_, e)| e).collect()
    }
}

fn desktop_id(directory: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(directory).ok()?.to_str()?;
    Some(relative.strip_suffix(".desktop")?.replace('/', "-"))
}

pub fn scan_desktop_entries(language: &str) -> Vec<DesktopEntry> {
    DesktopSources::from_environment().scan(language)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scans_in_precedence_order_with_localized_actions_and_hidden_masks() {
        let tmp = tempfile::tempdir().expect("test data directory");
        let user = tmp.path().join("user");
        let system = tmp.path().join("system");
        fs::create_dir_all(user.join("applications")).expect("user applications");
        fs::create_dir_all(system.join("applications/vendor")).expect("system applications");
        fs::write(
            user.join("applications/hidden.desktop"),
            "[Desktop Entry]\nHidden=true\n",
        )
        .expect("mask system entry");
        fs::write(
            system.join("applications/hidden.desktop"),
            "[Desktop Entry]\nType=Application\nName=Hidden\n",
        )
        .expect("system entry");
        fs::write(system.join("applications/vendor/app.desktop"), "[Desktop Entry]\nType=Application\nName=Default\nName[sr]=Base\nName[sr@latin]=Latin\\sName\nExec=app %U\nTryExec=/bin/sh\nOnlyShowIn=Hyprland;\nNotShowIn=GNOME;\nStartupNotify=true\nMimeType=text/plain;\nKeywords=one\\;two;\nActions=Other;New;\n[Desktop Action New]\nName=New\nName[sr]=Novo\nExec=app --new\n").expect("localized desktop file");
        let sources = DesktopSources {
            user_data: Some(user),
            data_dirs: vec![system],
            desktops: "Hyprland:GNOME".into(),
        };
        let entries = sources.scan("sr_RS.UTF-8@latin");
        let [entry] = &entries[..] else {
            panic!("expected one entry: {entries:?}");
        };
        assert_eq!(entry.id, "vendor-app");
        assert_eq!(entry.name, "Latin Name");
        assert_eq!(entry.localized_names_lower, ["default", "base"]);
        assert_eq!(entry.actions[0].name, "Novo");
        assert_eq!(entry.mime_types, ["text/plain"]);
        assert_eq!(entry.keywords, ["one;two"]);
        assert!(entry.startup_notify);
        assert!(DesktopSources {
            desktops: "GNOME:Hyprland".into(),
            ..sources
        }
        .scan("sr")
        .is_empty());
    }

    #[test]
    fn default_handlers_can_be_unlisted_but_not_hidden() {
        let tmp = tempfile::tempdir().expect("test data directory");
        let dir = tmp.path().join("applications");
        std::fs::create_dir(&dir).expect("applications directory");
        let file = dir.join("handler.desktop");
        let contents =
            "[Desktop Entry]\nType=Application\nName=Handler\nExec=/bin/true\nNoDisplay=true\n";
        std::fs::write(&file, contents).expect("unlisted handler");
        let sources = DesktopSources {
            user_data: Some(tmp.path().into()),
            data_dirs: Vec::new(),
            desktops: String::new(),
        };
        assert!(sources.scan("").is_empty());
        assert!(sources
            .find_handler("handler", "")
            .expect("lookup handler")
            .is_some());
        std::fs::write(&file, format!("{contents}Hidden=true\n")).expect("hide handler");
        assert!(sources
            .find_handler("handler", "")
            .expect("lookup hidden handler")
            .is_none());
    }

    #[test]
    fn try_exec_filters_missing_programs() {
        let tmp = tempfile::NamedTempFile::new().expect("desktop file");
        fs::write(
            tmp.path(),
            "[Desktop Entry]\nType=Application\nName=No\nTryExec=/no-such-path/no-such-program\n",
        )
        .expect("desktop contents");
        assert!(parse_desktop_entry(tmp.path(), "app", "", "", false)
            .expect("parse desktop entry")
            .is_none());
    }
}
