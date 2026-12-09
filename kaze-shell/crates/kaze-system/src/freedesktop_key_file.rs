use std::collections::{btree_map::Entry, BTreeMap};
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_KEY_FILE_BYTES: u64 = 1024 * 1024;

pub type Section = BTreeMap<String, String>;

#[derive(Debug, Default)]
pub struct KeyFile {
    sections: BTreeMap<String, Section>,
    section_names: Vec<String>,
}

impl KeyFile {
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.get(name)
    }

    pub fn value(&self, section: &str, key: &str) -> Option<&str> {
        self.section(section)?.get(key).map(String::as_str)
    }

    pub fn section_names(&self) -> &[String] {
        &self.section_names
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("file does not exist")]
    NotFound,
    #[error("I/O error: {0}")]
    Read(#[source] io::Error),
    #[error("invalid UTF-8 at line {line}")]
    InvalidEncoding { line: usize },
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseDiagnostic {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct ParseResult {
    pub file: KeyFile,
    pub diagnostics: Vec<ParseDiagnostic>,
}

pub fn parse_key_file(path: &Path) -> Result<ParseResult, ParseError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => ParseError::NotFound,
            _ => ParseError::Read(e),
        })?;
    let meta = file.metadata().map_err(ParseError::Read)?;
    if !meta.is_file() || meta.len() > MAX_KEY_FILE_BYTES {
        return Err(ParseError::Read(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a bounded regular key file",
        )));
    }
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_KEY_FILE_BYTES) as usize);
    file.take(MAX_KEY_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ParseError::Read)?;
    if bytes.len() as u64 > MAX_KEY_FILE_BYTES {
        return Err(ParseError::Read(io::Error::new(
            io::ErrorKind::InvalidData,
            "key file exceeds size limit",
        )));
    }
    parse_key_file_contents(&bytes)
}

fn trim(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b')
}

pub fn parse_key_file_contents(contents: impl AsRef<[u8]>) -> Result<ParseResult, ParseError> {
    let contents = contents.as_ref();
    let text = std::str::from_utf8(contents).map_err(|e| ParseError::InvalidEncoding {
        line: 1 + contents[..e.valid_up_to()]
            .iter()
            .filter(|&&c| c == b'\n')
            .count(),
    })?;
    let mut result = ParseResult::default();
    let mut section = "";
    for (index, line) in text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .enumerate()
    {
        let mut report = |message| {
            result.diagnostics.push(ParseDiagnostic {
                line: index + 1,
                message,
            })
        };
        let line = trim(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            section = "";
            match header.strip_suffix(']') {
                None | Some("") => report("malformed section header".into()),
                Some(name) if trim(name).is_empty() => report("empty section name".into()),
                Some(name) => {
                    section = trim(name);
                    match result.file.sections.entry(section.into()) {
                        Entry::Vacant(entry) => {
                            entry.insert(Section::new());
                            result.file.section_names.push(section.into());
                        }
                        Entry::Occupied(_) => report(format!("duplicate section '{section}'")),
                    }
                }
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let key = trim(key);
            match result.file.sections.get_mut(section) {
                None => report("assignment outside a section".into()),
                Some(_) if key.is_empty() => report("empty key".into()),
                Some(values) => {
                    if values.insert(key.into(), trim(value).into()).is_some() {
                        report(format!("duplicate key '{key}' in section '{section}'"));
                    }
                }
            }
        } else {
            report("malformed assignment".into());
        }
    }
    Ok(result)
}

fn decode_escape(code: char) -> Option<char> {
    match code {
        's' => Some(' '),
        'n' => Some('\n'),
        't' => Some('\t'),
        'r' => Some('\r'),
        '\\' => Some('\\'),
        _ => None,
    }
}

pub fn unescape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                if let Some(decoded) = decode_escape(next) {
                    out.push(decoded);
                } else {
                    out.push(c);
                    out.push(next);
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

pub fn split_list(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut items = value.char_indices();
    let mut start = 0;
    let mut item = String::new();
    while let Some((index, c)) = items.next() {
        if c == ';' {
            item.push_str(&unescape_value(&value[start..index]));
            if !item.is_empty() {
                result.push(std::mem::take(&mut item));
            }
            start = index + 1;
        } else if c == '\\' {
            if let Some((_, ';')) = items.next() {
                item.push_str(&unescape_value(&value[start..index]));
                item.push(';');
                start = index + 2;
            }
        }
    }
    item.push_str(&unescape_value(&value[start..]));
    if !item.is_empty() {
        result.push(item);
    }
    result
}

pub fn parse_bool(value: &str) -> bool {
    value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_bad_lines_and_keeps_last_assignment() {
        let input = "\u{feff} # hi\r\nfoo=x\n[A]\nx=1\n[bad\ny=2\n[A]\nx = \u{e9}\n[B]\n=z\n";
        let parsed = parse_key_file_contents(input).expect("valid UTF-8");
        assert_eq!(parsed.file.section_names(), &["A", "B"]);
        assert_eq!(parsed.file.value("A", "x"), Some("\u{e9}"));
        assert_eq!(parsed.file.value("A", "y"), None);
        assert_eq!(
            parsed
                .diagnostics
                .iter()
                .map(|d| d.line)
                .collect::<Vec<_>>(),
            [2, 5, 6, 7, 8, 10]
        );
    }

    #[test]
    fn rejects_invalid_utf8_even_in_a_comment() {
        assert!(matches!(
            parse_key_file_contents(b"[A]\n# \xed\xa0\x80"),
            Err(ParseError::InvalidEncoding { line: 2 })
        ));
    }

    #[test]
    fn escapes_and_list_separators() {
        assert_eq!(
            unescape_value("a\\sb\\nc\\td\\re\\\\f\\q\\"),
            "a b\nc\td\re\\f\\q\\"
        );
        assert_eq!(
            split_list(r"one\;two;three\\;four\s;"),
            ["one;two", "three\\", "four "]
        );
        assert!(parse_bool("YeS"));
        assert!(!parse_bool("0"));
    }

    #[test]
    fn parse_key_file_rejects_fifo_without_blocking() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let fifo = dir.path().join("entry.desktop");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("cstr");
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(matches!(parse_key_file(&fifo), Err(ParseError::Read(_))));
        Ok(())
    }
}
