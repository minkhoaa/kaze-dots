use crate::atomic_file::{write_text_file_atomic, AtomicWriteFallback};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

const PRIVATE_MODE: u32 = 0o600;
const MAX_STATE_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct StateStore {
    path: PathBuf,
    state: Table,
    parse_error: String,
}

enum PreviousValue {
    Owner(Option<Value>),
    Field(Option<Value>),
}

impl StateStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    pub fn set_path(&mut self, path: impl Into<PathBuf>) {
        self.path = path.into();
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn parse_error(&self) -> &str {
        &self.parse_error
    }

    pub fn load(&mut self) -> io::Result<()> {
        self.state.clear();
        self.parse_error.clear();
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }

        let filename = self.path.file_name().map_or(self.path.as_path(), Path::new);
        let content = match read_state_file(&self.path) {
            Ok(Some(content)) => content,
            Ok(None) => return Ok(()),
            Err(error) => {
                self.parse_error = format!("{}: {error}", filename.display());
                return Err(error);
            }
        };
        match content.parse() {
            Ok(state) => self.state = state,
            Err(error) => self.parse_error = describe_parse_error(filename, &content, &error),
        }
        Ok(())
    }

    pub fn owner_valid(&self, owner: &str) -> bool {
        valid_identifier(owner) && self.state.get(owner).is_none_or(Value::is_table)
    }

    pub fn contains(&self, owner: &str, key: &str) -> bool {
        self.value(owner, key).is_some()
    }

    pub fn bool_value(&self, owner: &str, key: &str) -> Option<bool> {
        self.value(owner, key)?.as_bool()
    }

    pub fn string_value(&self, owner: &str, key: &str) -> Option<&str> {
        self.value(owner, key)?.as_str()
    }

    pub fn string_array_value(&self, owner: &str, key: &str) -> Option<Vec<String>> {
        self.value(owner, key)?
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect()
    }

    pub fn set_bool(&mut self, owner: &str, key: &str, value: bool) -> bool {
        self.update(owner, key, |previous| {
            (previous.and_then(Value::as_bool) != Some(value)).then_some(Value::Boolean(value))
        })
    }

    pub fn set_string(&mut self, owner: &str, key: &str, value: &str) -> bool {
        self.update(owner, key, |previous| {
            (previous.and_then(Value::as_str) != Some(value))
                .then(|| Value::String(value.to_owned()))
        })
    }

    pub fn set_string_array(&mut self, owner: &str, key: &str, value: &[String]) -> bool {
        self.update(owner, key, |previous| {
            let unchanged = previous.and_then(Value::as_array).is_some_and(|prev| {
                prev.len() == value.len()
                    && prev
                        .iter()
                        .zip(value)
                        .all(|(item, expected)| item.as_str() == Some(expected.as_str()))
            });
            (!unchanged).then(|| Value::Array(value.iter().cloned().map(Value::String).collect()))
        })
    }

    pub fn clear_owner(&mut self, owner: &str) -> bool {
        if self.path.as_os_str().is_empty()
            || !self.parse_error.is_empty()
            || !valid_identifier(owner)
        {
            return false;
        }
        let Some(previous) = self.state.remove(owner) else {
            return true;
        };
        if self.write() {
            return true;
        }
        self.state.insert(owner.to_owned(), previous);
        false
    }

    fn value(&self, owner: &str, key: &str) -> Option<&Value> {
        if !valid_identifier(owner) || !valid_identifier(key) {
            return None;
        }
        self.state.get(owner)?.as_table()?.get(key)
    }

    fn update(
        &mut self,
        owner: &str,
        key: &str,
        replacement: impl FnOnce(Option<&Value>) -> Option<Value>,
    ) -> bool {
        if self.path.as_os_str().is_empty()
            || !self.parse_error.is_empty()
            || !valid_identifier(owner)
            || !valid_identifier(key)
        {
            return false;
        }

        let previous = if let Some(table) = self.state.get_mut(owner).and_then(Value::as_table_mut)
        {
            let Some(value) = replacement(table.get(key)) else {
                return true;
            };
            PreviousValue::Field(put(table, key, value))
        } else {
            let Some(value) = replacement(None) else {
                return true;
            };
            let table = Table::from_iter([(key.to_owned(), value)]);
            PreviousValue::Owner(put(&mut self.state, owner, Value::Table(table)))
        };

        if self.write() {
            return true;
        }
        let (table, key, previous) = match previous {
            PreviousValue::Owner(previous) => (&mut self.state, owner, previous),
            PreviousValue::Field(previous) => {
                let Some(Value::Table(table)) = self.state.get_mut(owner) else {
                    unreachable!("a failed write does not modify state");
                };
                (table, key, previous)
            }
        };
        if let Some(previous) = previous {
            put(table, key, previous);
        } else {
            table.remove(key);
        }
        false
    }

    fn write(&self) -> bool {
        self.parse_error.is_empty()
            && toml::to_string(&self.state).is_ok_and(|content| {
                write_text_file_atomic(
                    &self.path,
                    &content,
                    Some(PRIVATE_MODE),
                    AtomicWriteFallback::None,
                )
                .is_ok()
            })
    }
}

fn put(table: &mut Table, key: &str, value: Value) -> Option<Value> {
    match table.get_mut(key) {
        Some(existing) => Some(std::mem::replace(existing, value)),
        None => table.insert(key.to_owned(), value),
    }
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

fn read_state_file(path: &Path) -> io::Result<Option<String>> {
    let file: File = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "state is not a regular file",
        ));
    }
    if metadata.len() > MAX_STATE_FILE_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "state file exceeds size limit",
        ));
    }
    if metadata.permissions().mode() & 0o7777 != PRIVATE_MODE {
        file.set_permissions(Permissions::from_mode(PRIVATE_MODE))?;
    }
    let mut content = String::new();
    file.take((MAX_STATE_FILE_BYTES + 1) as u64)
        .read_to_string(&mut content)?;
    if content.len() > MAX_STATE_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "state file exceeds size limit",
        ));
    }
    Ok(Some(content))
}

fn describe_parse_error(filename: &Path, content: &str, error: &toml::de::Error) -> String {
    let Some(span) = error.span() else {
        return format!("{}: {}", filename.display(), error.message());
    };
    let offset = span.start.min(content.len());
    let (line, column) =
        content.as_bytes()[..offset]
            .iter()
            .fold((1, 1), |(line, column), byte| match byte {
                b'\n' => (line + 1, 1),
                0x80..=0xbf => (line, column),
                _ => (line, column + 1),
            });
    format!(
        "{} line {line}, column {column}: {}",
        filename.display(),
        error.message()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn typed_state_round_trips_and_rejects_invalid_identifiers() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let path = sandbox.path().join("private/state.toml");
        let mut store = StateStore::new(path.clone());
        store.load()?;
        assert!(!store.contains("prefs", "name"));
        assert!(store.owner_valid("prefs"));
        assert!(store.set_bool("prefs", "flag", true));
        assert!(store.set_string("prefs", "name", "'\n\u{e9}"));
        let list = ["alpha:Owner/Plugin".to_owned(), String::new()];
        assert!(store.set_string_array("prefs", "list", &list));
        assert!(!store.set_bool("prefs.bad", "flag", true));
        assert!(!store.set_string("prefs", "Upper", "wrong"));
        assert!(!store.owner_valid(""));
        assert!(!store.contains("prefs", "Upper"));

        let mut loaded = StateStore::new(path.clone());
        loaded.load()?;
        assert_eq!(loaded.bool_value("prefs", "flag"), Some(true));
        assert_eq!(loaded.string_value("prefs", "name"), Some("'\n\u{e9}"));
        assert_eq!(
            loaded.string_array_value("prefs", "list"),
            Some(list.to_vec())
        );
        assert_eq!(loaded.bool_value("prefs", "name"), None);
        assert!(loaded.set_string_array("prefs", "list", &[]));
        store.load()?;
        assert_eq!(store.string_array_value("prefs", "list"), Some(Vec::new()));
        assert!(loaded.clear_owner("prefs"));
        store.load()?;
        assert!(!store.contains("prefs", "name"));
        assert!(!fs::read_to_string(path)?.contains("[prefs]"));
        Ok(())
    }

    #[test]
    fn malformed_state_never_gets_overwritten_and_can_be_reloaded_after_repair() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let path = sandbox.path().join("state.toml");
        let malformed = "[prefs]\nname = [\n";
        fs::write(&path, malformed)?;
        let mut store = StateStore::new(path.clone());
        store.load()?;
        assert!(store.parse_error().contains("state.toml"));
        assert!(store.parse_error().contains("line "));
        assert_eq!(store.string_value("prefs", "name"), None);
        assert!(!store.set_bool("prefs", "flag", true));
        assert!(!store.set_string("prefs", "name", "replacement"));
        assert!(!store.contains("prefs", "flag"));
        assert_eq!(fs::read_to_string(&path)?, malformed);

        fs::write(&path, "[prefs]\nname = []\nflag = false\n")?;
        store.load()?;
        assert!(store.parse_error().is_empty());
        assert_eq!(store.bool_value("prefs", "flag"), Some(false));
        assert!(store.set_bool("prefs", "flag", true));
        Ok(())
    }

    #[test]
    fn wrong_types_do_not_look_like_missing_owners_or_partially_valid_lists() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let path = sandbox.path().join("state.toml");
        fs::write(&path, "broken_owner = 7\n[prefs]\nlist = ['good', 2]\n")?;
        let mut store = StateStore::new(path);
        store.load()?;
        assert!(!store.owner_valid("broken_owner"));
        assert!(store.contains("prefs", "list"));
        assert_eq!(store.string_array_value("prefs", "list"), None);
        assert!(store.set_string("broken_owner", "recovered", "yes"));
        store.load()?;
        assert!(store.owner_valid("broken_owner"));
        assert_eq!(store.string_value("broken_owner", "recovered"), Some("yes"));
        Ok(())
    }

    #[test]
    fn failed_persistence_rolls_back_replacements_insertions_and_removals() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let path = sandbox.path().join("state.toml");
        fs::write(
            &path,
            "broken_owner = 7\n[prefs]\nflag = false\nname = 'saved'\nlist = ['saved']\n",
        )?;
        let mut store = StateStore::new(path.clone());
        store.load()?;
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        assert!(!store.set_bool("prefs", "flag", true));
        assert!(!store.set_bool("prefs", "new_flag", true));
        assert!(!store.set_string("prefs", "name", "unsaved"));
        assert!(!store.set_string_array("prefs", "list", &[]));
        assert!(!store.set_string("broken_owner", "name", "unsaved"));
        assert!(!store.set_string("new_owner", "name", "unsaved"));
        assert!(!store.clear_owner("prefs"));
        assert!(!store.owner_valid("broken_owner"));
        assert_eq!(store.bool_value("prefs", "flag"), Some(false));
        assert_eq!(store.string_value("prefs", "name"), Some("saved"));
        assert_eq!(
            store.string_array_value("prefs", "list"),
            Some(vec!["saved".to_owned()])
        );
        assert!(!store.contains("prefs", "new_flag"));

        fs::remove_dir(&path)?;
        assert!(store.set_bool("prefs", "flag", true));
        let saved = fs::read_to_string(path)?
            .parse::<Table>()
            .expect("valid persisted state");
        assert!(!saved.contains_key("new_owner"));
        assert_eq!(saved["broken_owner"].as_integer(), Some(7));
        Ok(())
    }

    #[test]
    fn load_tightens_permissions_and_persistence_preserves_the_symlink() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let target = sandbox.path().join("actual-state.toml");
        let link = sandbox.path().join("state.toml");
        fs::write(&target, "[prefs]\nflag = false\n")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
        symlink("actual-state.toml", &link)?;
        let mut store = StateStore::new(link.clone());
        store.load()?;
        assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o600);
        assert_eq!(store.bool_value("prefs", "flag"), Some(false));

        assert!(store.set_bool("prefs", "flag", true));
        assert_eq!(fs::read_link(&link)?, Path::new("actual-state.toml"));
        assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o600);
        store.load()?;
        assert_eq!(store.bool_value("prefs", "flag"), Some(true));
        Ok(())
    }

    #[test]
    fn skips_disk_write_on_identical_string_array_and_guards_clear_owner_and_oversized_load(
    ) -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let path = sandbox.path().join("state.toml");
        let mut store = StateStore::new(path.clone());
        let values = vec!["one".to_owned(), "two".to_owned()];
        assert!(store.set_string_array("prefs", "items", &values));
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        assert!(store.set_string_array("prefs", "items", &values));
        assert!(!store.set_string_array("prefs", "items", &["one".to_owned()]));
        fs::remove_dir(&path)?;

        fs::write(&path, "[prefs]\nbad = [\n")?;
        let mut broken = StateStore::new(path.clone());
        broken.load()?;
        assert!(!broken.parse_error().is_empty());
        assert!(!broken.clear_owner("prefs"));

        let dir_err = StateStore::new(sandbox.path().to_path_buf())
            .load()
            .expect_err("directory rejected");
        assert_eq!(dir_err.kind(), io::ErrorKind::InvalidInput);

        let oversized_path = sandbox.path().join("huge.toml");
        fs::write(&oversized_path, vec![b'a'; MAX_STATE_FILE_BYTES + 1])?;
        let mut oversized = StateStore::new(oversized_path);
        let size_err = oversized.load().expect_err("oversized rejected");
        assert_eq!(size_err.kind(), io::ErrorKind::InvalidData);
        assert!(!oversized.parse_error().is_empty());
        Ok(())
    }
}
