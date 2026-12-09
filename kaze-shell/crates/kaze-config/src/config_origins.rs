use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use toml::{Table, Value};
use toml_edit::{Document, Item, TableLike};

use crate::schema::{Diagnostics, SourceOrigin};

const MAX_CONFIG_FILE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ConfigOriginIndex {
    entries: HashMap<String, SourceOrigin>,
}

type LoadError = (SourceOrigin, String);

impl ConfigOriginIndex {
    pub fn record(&mut self, file: &Path, source: &str) -> Result<(), (SourceOrigin, String)> {
        let doc = parse_document(file, source)?;
        self.record_table(
            doc.as_table(),
            &mut String::new(),
            &Positions::new(file, source),
        );
        Ok(())
    }

    fn record_table(
        &mut self,
        table: &dyn TableLike,
        path: &mut String,
        positions: &Positions<'_>,
    ) {
        let parent_len = path.len();
        for (key, item) in table.iter() {
            if parent_len != 0 {
                path.push('.');
            }
            path.push_str(key);
            if let Some(span) = item
                .span()
                .or_else(|| table.key(key).and_then(toml_edit::Key::span))
            {
                self.entries.insert(path.clone(), positions.at(span.start));
            }
            if let Some(child) = item.as_table_like() {
                self.record_table(child, path, positions);
            }
            path.truncate(parent_len);
        }
    }

    pub(crate) fn extend(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    pub fn find(&self, mut path: &str) -> Option<&SourceOrigin> {
        while !path.is_empty() {
            if let Some(origin) = self.entries.get(path) {
                return Some(origin);
            }
            let cut = if path.ends_with(']') {
                path.rfind('[').or_else(|| path.rfind('.'))
            } else {
                path.rfind('.')
            }?;
            path = &path[..cut];
        }
        None
    }

    pub fn annotate(&self, diag: &mut Diagnostics) {
        for entry in &mut diag.entries {
            if entry.origin.file.is_empty() {
                if let Some(origin) = self.find(&entry.path) {
                    entry.origin = origin.clone();
                }
            }
        }
    }
}

struct Positions<'a> {
    file: String,
    source: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> Positions<'a> {
    fn new(file: &Path, source: &'a str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self {
            file: file.to_string_lossy().into_owned(),
            source,
            line_starts,
        }
    }

    fn at(&self, offset: usize) -> SourceOrigin {
        let offset = offset.min(self.source.len());
        let line = self.line_starts.partition_point(|&start| start <= offset);
        let start = self.line_starts[line - 1];
        let column = self.source.as_bytes()[start..offset]
            .iter()
            .filter(|&&byte| byte & 0xc0 != 0x80)
            .count()
            + 1;
        SourceOrigin {
            file: self.file.clone(),
            line: line as u32,
            column: column as u32,
        }
    }
}

fn file_origin(file: &Path) -> SourceOrigin {
    SourceOrigin {
        file: file.to_string_lossy().into_owned(),
        ..SourceOrigin::default()
    }
}

pub fn parse_error_origin(error: &toml_edit::TomlError, file: &Path, source: &str) -> SourceOrigin {
    match error.span() {
        Some(span) => Positions::new(file, source).at(span.start),
        None => file_origin(file),
    }
}

fn parse_document<'a>(file: &Path, source: &'a str) -> Result<Document<&'a str>, LoadError> {
    Document::parse(source).map_err(|error| {
        (
            parse_error_origin(&error, file, source),
            error.message().to_owned(),
        )
    })
}

#[derive(Debug)]
pub(crate) struct ParsedConfig {
    pub(crate) table: Table,
    pub(crate) origins: ConfigOriginIndex,
    pub(crate) include_file_origins: Vec<SourceOrigin>,
}

pub(crate) fn read_config_source(path: &Path) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "config is not a regular file",
        ));
    }
    if metadata.len() > MAX_CONFIG_FILE_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "config file exceeds size limit",
        ));
    }
    let mut source = String::new();
    file.take((MAX_CONFIG_FILE_BYTES + 1) as u64)
        .read_to_string(&mut source)?;
    if source.len() > MAX_CONFIG_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "config file exceeds size limit",
        ));
    }
    Ok(source)
}

pub(crate) fn load_config(file: &Path) -> Result<ParsedConfig, LoadError> {
    let source =
        read_config_source(file).map_err(|error| (file_origin(file), error.to_string()))?;
    let doc = parse_document(file, &source)?;
    let positions = Positions::new(file, &source);
    let mut origins = ConfigOriginIndex::default();
    origins.record_table(doc.as_table(), &mut String::new(), &positions);
    let include_file_origins = doc
        .get("include")
        .and_then(|item| item.get("files"))
        .and_then(Item::as_array)
        .map(|files| {
            files
                .iter()
                .map(|file| {
                    file.span().map_or_else(
                        || file_origin(Path::new(&positions.file)),
                        |span| positions.at(span.start),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ParsedConfig {
        table: convert_table(doc.into_table()),
        origins,
        include_file_origins,
    })
}

fn convert_table(table: toml_edit::Table) -> Table {
    table
        .into_iter()
        .filter_map(|(key, item)| {
            let value = match item {
                Item::None => return None,
                Item::Value(value) => convert_value(value),
                Item::Table(table) => Value::Table(convert_table(table)),
                Item::ArrayOfTables(array) => Value::Array(
                    array
                        .into_iter()
                        .map(|table| Value::Table(convert_table(table)))
                        .collect(),
                ),
            };
            Some((key, value))
        })
        .collect()
}

fn convert_value(value: toml_edit::Value) -> Value {
    match value {
        toml_edit::Value::String(v) => Value::String(v.into_value()),
        toml_edit::Value::Integer(v) => Value::Integer(v.into_value()),
        toml_edit::Value::Float(v) => Value::Float(v.into_value()),
        toml_edit::Value::Boolean(v) => Value::Boolean(v.into_value()),
        toml_edit::Value::Datetime(v) => Value::Datetime(v.into_value()),
        toml_edit::Value::Array(array) => {
            Value::Array(array.into_iter().map(convert_value).collect())
        }
        toml_edit::Value::InlineTable(table) => Value::Table(convert_table(table.into_table())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_exact_origins_and_uses_array_origin_for_nested_values() -> Result<(), LoadError> {
        let first = Path::new("first.toml");
        let last = Path::new("last.toml");
        let mut origins = ConfigOriginIndex::default();
        origins.record(
            first,
            "[session]\nactions = [{ action = 'logout' }]\nenabled = true\n",
        )?;
        origins.record(last, "[session]\nenabled = false\n")?;
        assert_eq!(
            origins.find("session.enabled"),
            Some(&SourceOrigin {
                file: "last.toml".into(),
                line: 2,
                column: 11
            })
        );
        assert_eq!(
            origins.find("session.actions[0].action"),
            Some(&SourceOrigin {
                file: "first.toml".into(),
                line: 2,
                column: 11
            })
        );
        Ok(())
    }

    #[test]
    fn columns_count_characters_and_explicit_diagnostic_origins_are_preserved(
    ) -> Result<(), LoadError> {
        let mut origins = ConfigOriginIndex::default();
        origins.record(
            Path::new("file.toml"),
            "shell = { '\u{e9}' = 1, size = 24 }\n",
        )?;
        let mut diag = Diagnostics::default();
        diag.warn("shell.size", "wrong size");
        let explicit = SourceOrigin {
            file: "other.toml".into(),
            line: 4,
            column: 1,
        };
        diag.fatal_at(
            explicit.clone(),
            "shell.size",
            "syntax failure",
            "config.syntax",
        );
        origins.annotate(&mut diag);
        assert_eq!(diag.entries[0].origin.column, 27);
        assert_eq!(diag.entries[1].origin, explicit);
        Ok(())
    }

    #[test]
    fn load_config_rejects_non_regular_and_oversized_files_without_blocking() -> io::Result<()> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir()?;

        let (_, dir_msg) = load_config(dir.path()).expect_err("directory rejected");
        assert!(dir_msg.contains("config is not a regular file"));

        let fifo = dir.path().join("pipe.toml");
        let fifo_cstr = CString::new(fifo.as_os_str().as_bytes()).expect("fifo cstr");
        assert_eq!(unsafe { libc::mkfifo(fifo_cstr.as_ptr(), 0o600) }, 0);
        let (_, fifo_msg) = load_config(&fifo).expect_err("fifo rejected");
        assert!(fifo_msg.contains("config is not a regular file"));

        let huge = dir.path().join("huge.toml");
        std::fs::write(&huge, vec![b'a'; MAX_CONFIG_FILE_BYTES + 1])?;
        let (_, huge_msg) = load_config(&huge).expect_err("oversized rejected");
        assert!(huge_msg.contains("config file exceeds size limit"));

        let valid = dir.path().join("config.toml");
        std::fs::write(&valid, "[shell]\nsize = 28\n")?;
        let parsed = load_config(&valid).expect("valid config parses");
        assert_eq!(
            parsed
                .table
                .get("shell")
                .and_then(Value::as_table)
                .and_then(|t| t.get("size"))
                .and_then(Value::as_integer),
            Some(28)
        );
        assert_eq!(
            parsed.origins.find("shell.size"),
            Some(&SourceOrigin {
                file: valid.to_string_lossy().into_owned(),
                line: 2,
                column: 8,
            })
        );
        Ok(())
    }
}
