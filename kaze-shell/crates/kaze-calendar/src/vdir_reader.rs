use crate::{
    ical_parser::{parse_ical_events, ParseControl, ParseError},
    CalendarEvent, CalendarSource, TimeWindow,
};
use kaze_core::util::string_utils::natural_case_insensitive_compare;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VdirCollection {
    pub source: CalendarSource,
    pub path: PathBuf,
    pub color: String,
    pub order: i32,
}

pub fn default_vdir_path() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".local/share")
        })
        .join("calendars")
}

fn ics_files(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files: Vec<_> = fs::read_dir(path)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            if name.starts_with('.') || !name.ends_with(".ics") {
                return None;
            }
            entry.file_type().ok()?.is_file().then(|| entry.path())
        })
        .collect();
    files.sort();
    Ok(files)
}

fn open_regular(path: &Path) -> io::Result<fs::File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

fn read(path: &Path, max: u64) -> io::Result<String> {
    let mut out = Vec::new();
    let file = open_regular(path)?;
    if file.metadata()?.len() > max {
        return Err(io::Error::other("calendar file too large"));
    }
    file.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(io::Error::other("calendar file too large"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn read_prefix(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    open_regular(path)?.take(max).read_to_end(&mut out)?;
    Ok(out)
}

fn collection(root: &Path, path: PathBuf, first: &Path) -> VdirCollection {
    let tail = path
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("calendar");
    let id = path
        .strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(tail)
        .to_owned();
    let text = |leaf| {
        read(&path.join(leaf), 4096)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    let mut name = text("displayname");
    if name.is_empty() {
        if let Ok(header) = read_prefix(first, 4096) {
            name = String::from_utf8_lossy(&header)
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| {
                    key.split(';')
                        .next()
                        .is_some_and(|key| key.eq_ignore_ascii_case("X-WR-CALNAME"))
                })
                .map(|(_, value)| value.trim().to_owned())
                .unwrap_or_default();
        }
    }
    if name.is_empty() {
        name = tail.into();
    }
    let mut color = text("color");
    if ![7, 9].contains(&color.len())
        || !color
            .strip_prefix('#')
            .is_some_and(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        color.clear();
    }
    let order = text("order").parse().unwrap_or_default();
    VdirCollection {
        source: CalendarSource {
            id,
            name,
            default_selected: true,
        },
        path,
        color,
        order,
    }
}

pub fn discover(root: &Path, max_depth: usize) -> io::Result<Vec<VdirCollection>> {
    let mut result = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((path, depth)) = pending.pop() {
        let files = match ics_files(&path) {
            Ok(files) => files,
            Err(e) if depth == 0 => return Err(e),
            Err(_) => continue,
        };
        if let Some(first) = files.first() {
            result.push(collection(root, path, first));
            continue;
        }
        if depth >= max_depth.min(64) {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&path) {
            pending.extend(entries.filter_map(Result::ok).filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                (!name.starts_with('.')
                    && !name.ends_with(".tmp")
                    && entry.file_type().ok()?.is_dir())
                .then(|| (entry.path(), depth + 1))
            }));
        }
    }
    result.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| natural_case_insensitive_compare(&a.source.id, &b.source.id))
    });
    Ok(result)
}

pub fn load_events(
    collection: &VdirCollection,
    window: TimeWindow,
    remaining: &mut usize,
    cancel: Option<&AtomicBool>,
) -> io::Result<Vec<CalendarEvent>> {
    load_events_with_control(
        collection,
        window,
        remaining,
        &mut ParseControl {
            cancelled: cancel,
            ..Default::default()
        },
    )
}

pub(crate) fn load_events_with_control(
    collection: &VdirCollection,
    window: TimeWindow,
    remaining: &mut usize,
    control: &mut ParseControl<'_>,
) -> io::Result<Vec<CalendarEvent>> {
    let mut result = Vec::new();
    for path in ics_files(&collection.path)? {
        if *remaining == 0 {
            break;
        }
        control.check().map_err(io::Error::other)?;
        let Ok(text) = read(&path, 16 * 1024 * 1024) else {
            continue;
        };
        let mut events = match parse_ical_events(&text, window, control) {
            Ok(events) => events,
            Err(ParseError::InvalidCalendar) => continue,
            Err(error) => return Err(io::Error::other(error)),
        };
        events.truncate(*remaining);
        *remaining -= events.len();
        for event in &mut events {
            let extra = collection
                .source
                .name
                .len()
                .saturating_add(collection.source.id.len())
                .saturating_add(if event.color_hex.is_empty() {
                    collection.color.len()
                } else {
                    0
                });
            control
                .consume_output_bytes(extra)
                .map_err(io::Error::other)?;
            event.calendar_name.clone_from(&collection.source.name);
            event.source_id.clone_from(&collection.source.id);
            if event.color_hex.is_empty() {
                event.color_hex.clone_from(&collection.color);
            }
        }
        result.extend(events);
    }
    Ok(result)
}
