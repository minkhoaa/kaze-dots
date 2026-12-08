use std::borrow::Cow;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::application_identity::{application_env_var, application_identity};

const MAX_BYTES: u64 = 1024 * 1024;
const MAX_LINE: usize = 8 * 1024;
const FLUSH_LINES: usize = 64;
const FLUSH_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn tag(self) -> (&'static str, u8) {
        match self {
            Self::Debug => ("DBG", 36),
            Self::Info => ("INF", 32),
            Self::Warn => ("WRN", 33),
            Self::Error => ("ERR", 31),
        }
    }
}

pub const fn log_level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
    }
}

pub fn parse_log_level(value: &str) -> Option<LogLevel> {
    match value {
        "debug" => Some(LogLevel::Debug),
        "info" => Some(LogLevel::Info),
        "warn" => Some(LogLevel::Warn),
        "error" => Some(LogLevel::Error),
        _ => None,
    }
}

fn cap_message(message: &str, prefix_bytes: usize) -> Cow<'_, str> {
    let available = MAX_LINE.saturating_sub(prefix_bytes.saturating_add(1));
    if available == 0 {
        return Cow::Borrowed("");
    }
    if message.len() <= available {
        return Cow::Borrowed(message);
    }
    let suffix = format!(" ... [truncated, original={} bytes]", message.len());
    if suffix.len() > available {
        let short = " ... [truncated]";
        return Cow::Borrowed(&short[..short.len().min(available)]);
    }
    let end = message.floor_char_boundary(available - suffix.len());
    Cow::Owned(format!("{}{suffix}", &message[..end]))
}

fn write_line(writer: &mut impl Write, prefix: &str, message: &str) -> u64 {
    [prefix, message, "\n"]
        .into_iter()
        .map(|text| {
            let mut bytes = text.as_bytes();
            let mut written = 0;
            while !bytes.is_empty() {
                match writer.write(bytes) {
                    Ok(0) => break,
                    Ok(count) => {
                        written += count as u64;
                        bytes = &bytes[count..];
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            written
        })
        .sum()
}

struct FileLog {
    path: PathBuf,
    backup: PathBuf,
    writer: Option<BufWriter<File>>,
    bytes: u64,
    buffered_lines: usize,
    last_flush: Instant,
}

impl FileLog {
    fn new(path: PathBuf) -> Self {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".1");
        let mut log = Self {
            path,
            backup: backup.into(),
            writer: None,
            bytes: 0,
            buffered_lines: 0,
            last_flush: Instant::now(),
        };
        if fs::metadata(&log.path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
            log.rotate();
        } else {
            log.open();
        }
        log
    }

    fn open(&mut self) {
        self.writer = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok()
            .map(BufWriter::new);
        self.bytes = self
            .writer
            .as_ref()
            .and_then(|file| file.get_ref().metadata().ok())
            .map_or(0, |meta| meta.len());
        self.buffered_lines = 0;
        self.last_flush = Instant::now();
    }

    fn flush(&mut self) {
        if let Some(file) = &mut self.writer {
            let _ = file.flush();
            self.buffered_lines = 0;
            self.last_flush = Instant::now();
        }
    }

    fn rotate(&mut self) {
        self.flush();
        self.writer = None;
        let _ = fs::remove_file(&self.backup);
        let _ = fs::rename(&self.path, &self.backup);
        self.open();
    }

    fn append(&mut self, level: LogLevel, prefix: &str, message: &str) {
        if self.writer.is_none() {
            return;
        }
        let capped = cap_message(message, prefix.len());
        let line_bytes = (prefix.len() + capped.len() + 1) as u64;
        if self.bytes > 0 && self.bytes.saturating_add(line_bytes) > MAX_BYTES {
            self.rotate();
        }
        if let Some(writer) = &mut self.writer {
            self.bytes += write_line(writer, prefix, &capped);
            self.buffered_lines += 1;
            if level >= LogLevel::Warn
                || self.buffered_lines >= FLUSH_LINES
                || self.last_flush.elapsed() >= FLUSH_INTERVAL
            {
                self.flush();
            }
        }
    }
}

#[derive(Default)]
struct State {
    min_level: LogLevel,
    file: Option<FileLog>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

extern "C" fn flush_at_exit() {
    if let Ok(mut state) = STATE.lock() {
        if let Some(file) = &mut state.file {
            file.flush();
        }
    }
}

pub fn init_log_file() {
    static REGISTER_EXIT: Once = Once::new();
    let name = application_identity().name;
    let dir = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| Path::new(&home).join(".cache"))
        });
    let Some(dir) = dir.map(|dir| dir.join(&name)) else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut state = STATE.lock().expect("log lock");
    if let Some(file) = &mut state.file {
        file.flush();
    }
    let file = FileLog::new(dir.join(format!("{name}.log")));
    if file.writer.is_some() {
        REGISTER_EXIT.call_once(|| {
            unsafe { libc::atexit(flush_at_exit) };
        });
    }
    state.file = Some(file);
}

pub fn current_log_level() -> LogLevel {
    STATE.lock().expect("log lock").min_level
}

pub fn set_log_level(level: LogLevel) {
    STATE.lock().expect("log lock").min_level = level;
}

pub fn init_log_level_from_environment() {
    let name = application_env_var("LOG_LEVEL");
    if let Some(value) = std::env::var_os(&name) {
        if let Some(level) = parse_log_level(&value.to_string_lossy()) {
            set_log_level(level);
            log_info(format_args!("log level set to {}", log_level_name(level)));
        } else {
            log_warn(format_args!(
                "invalid {name} '{}'; expected debug, info, warn, or error",
                value.to_string_lossy()
            ));
        }
    }
}

fn log_message(level: LogLevel, section: &str, message: fmt::Arguments<'_>) {
    let message = message.to_string();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() as libc::time_t;
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    unsafe { libc::localtime_r(&seconds, &mut tm) };
    let mut state = STATE.lock().expect("log lock");
    let (tag, color) = level.tag();
    let clock = format!(
        "{:02}:{:02}:{:02}.{:03}",
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        now.subsec_millis()
    );
    if level >= state.min_level {
        let mut prefix = format!("{clock} [\x1b[{color}m{tag}\x1b[0m]");
        if !section.is_empty() {
            prefix.push_str(&format!(" [\x1b[34m{section}\x1b[0m]"));
        }
        prefix.push(' ');
        write_line(
            &mut io::stderr().lock(),
            &prefix,
            &cap_message(&message, prefix.len()),
        );
    }
    if let Some(file) = &mut state.file {
        let mut prefix = format!(
            "{:04}-{:02}-{:02} {clock} [{tag}]",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        );
        if !section.is_empty() {
            prefix.push_str(&format!(" [{section}]"));
        }
        prefix.push(' ');
        file.append(level, &prefix, &message);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Logger<'a> {
    section: &'a str,
}

impl<'a> Logger<'a> {
    pub const fn new(section: &'a str) -> Self {
        Self { section }
    }

    pub fn message(self, level: LogLevel, message: fmt::Arguments<'_>) {
        log_message(level, self.section, message);
    }

    pub fn debug(self, message: fmt::Arguments<'_>) {
        self.message(LogLevel::Debug, message);
    }

    pub fn info(self, message: fmt::Arguments<'_>) {
        self.message(LogLevel::Info, message);
    }

    pub fn warn(self, message: fmt::Arguments<'_>) {
        self.message(LogLevel::Warn, message);
    }

    pub fn error(self, message: fmt::Arguments<'_>) {
        self.message(LogLevel::Error, message);
    }
}

pub fn log_debug(message: fmt::Arguments<'_>) {
    log_message(LogLevel::Debug, "", message);
}
pub fn log_info(message: fmt::Arguments<'_>) {
    log_message(LogLevel::Info, "", message);
}
pub fn log_warn(message: fmt::Arguments<'_>) {
    log_message(LogLevel::Warn, "", message);
}
pub fn log_error(message: fmt::Arguments<'_>) {
    log_message(LogLevel::Error, "", message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_utf8_and_parses_exact_level_names() {
        let capped = cap_message(&"\u{e9}".repeat(9000), 29).into_owned();
        assert!(capped.ends_with("[truncated, original=18000 bytes]"));
        assert!(capped.len() + 29 < MAX_LINE);
        assert_eq!(cap_message("a", MAX_LINE), "");
        assert_eq!(parse_log_level("DEBUG"), None);
        for level in [
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ] {
            assert_eq!(parse_log_level(log_level_name(level)), Some(level));
        }
    }

    #[test]
    fn rotates_prior_to_overflow_and_flushes_warnings() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("test.log");
        fs::write(&path, vec![b'x'; MAX_BYTES as usize])?;
        let mut log = FileLog::new(path.clone());
        log.append(LogLevel::Warn, "[WRN] ", "sample");
        assert_eq!(fs::metadata(&log.backup)?.len(), MAX_BYTES);
        assert_eq!(fs::read_to_string(&path)?, "[WRN] sample\n");
        for _ in 0..FLUSH_LINES {
            log.append(LogLevel::Debug, "", "x");
        }
        assert_eq!(log.buffered_lines, 0);
        assert!(fs::read_to_string(path)?.ends_with("x\n"));
        Ok(())
    }
}
