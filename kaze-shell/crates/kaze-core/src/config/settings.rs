use super::{Config, SettingsStore};
use crate::theme::write_atomic_bytes;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use toml::{Table, Value};
use toml_edit::{Decor, DocumentMut, Item, Key, RawString, TableLike};

#[derive(Debug, Clone, PartialEq)]
pub struct SettingEdit {
    pub key: Vec<String>,
    pub value: Option<Value>,
}

impl SettingEdit {
    pub fn preview(&self, config: &Config) -> Result<Config, String> {
        let Some(value) = &self.value else {
            return Err("a reset must read the base config".into());
        };
        let mut table = Table::try_from(config).map_err(|err| err.to_string())?;
        let (key, parents) = self.key.split_last().ok_or("empty setting path")?;
        let mut target = &mut table;
        for segment in parents {
            target = target
                .get_mut(segment)
                .and_then(Value::as_table_mut)
                .ok_or("unknown setting table")?;
        }
        target.insert(key.clone(), value.clone());
        let mut config: Config = table
            .try_into()
            .map_err(|err: toml::de::Error| err.to_string())?;
        config.validate()?;
        Ok(config)
    }
}

pub struct SettingsUndo {
    key: Vec<String>,
    before: Option<Value>,
    after: Option<Value>,
}

impl SettingsStore {
    pub fn edit(
        config: &Path,
        path: &Path,
        change: SettingEdit,
    ) -> Result<Option<SettingsUndo>, String> {
        let SettingEdit { key, value } = change;
        let before = update(config, path, &key, value.as_ref(), None)?;
        Ok((before != value).then_some(SettingsUndo {
            key,
            before,
            after: value,
        }))
    }

    pub fn undo(config: &Path, path: &Path, change: &SettingsUndo) -> Result<(), String> {
        update(
            config,
            path,
            &change.key,
            change.before.as_ref(),
            Some(change.after.as_ref()),
        )?;
        Ok(())
    }
}

fn read_settings(path: &Path) -> Result<(String, u32), String> {
    const LIMIT: u64 = 1024 * 1024;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok((String::new(), 0o600)),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let metadata = file.metadata().map_err(|err| err.to_string())?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("settings must be a regular file within 1 MiB".into());
    }
    let mut text = String::new();
    file.take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|err| err.to_string())?;
    if text.len() as u64 > LIMIT {
        return Err("settings must be a regular file within 1 MiB".into());
    }
    Ok((text, metadata.permissions().mode() & 0o777))
}

fn update(
    config: &Path,
    path: &Path,
    key: &[String],
    value: Option<&Value>,
    expected: Option<Option<&Value>>,
) -> Result<Option<Value>, String> {
    if key.is_empty() || key.iter().any(|part| part.is_empty()) {
        return Err("empty setting path".into());
    }
    if config == path
        || fs::canonicalize(config)
            .is_ok_and(|base| fs::canonicalize(path).is_ok_and(|target| target == base))
    {
        return Err("settings path points to config.toml".into());
    }
    let (raw, mode) = read_settings(path)?;
    let values: Table = raw.parse::<Table>().map_err(|err| err.to_string())?;
    let before = key[1..].iter().fold(values.get(&key[0]), |value, part| {
        value.and_then(|value| value.get(part))
    });
    if expected.is_some_and(|expected| expected != before) {
        return Err("cannot undo: the setting was edited outside this window".into());
    }
    if value == before {
        return Ok(before.cloned());
    }
    let mut doc = raw.parse::<DocumentMut>().map_err(|err| err.to_string())?;
    let mut comments = String::new();
    let item = value
        .map(|value| value.to_string().parse::<toml_edit::Value>())
        .transpose()
        .map_err(|err| err.to_string())?
        .map(Item::Value);
    edit_item(doc.as_table_mut(), key, item, &mut comments)?;
    if !comments.is_empty() {
        comments.push_str(doc.trailing().as_str().unwrap_or_default());
        doc.set_trailing(comments);
    }
    let next = doc.to_string();
    Config::with_settings(config, Some(&next))?;
    if read_settings(path)? != (raw, mode) {
        return Err("settings changed on disk; please try again".into());
    }
    write_atomic_bytes(path, next.as_bytes(), Some(mode))?;
    Ok(before.cloned())
}

fn edit_item(
    table: &mut dyn TableLike,
    path: &[String],
    new: Option<Item>,
    comments: &mut String,
) -> Result<(), String> {
    let (head, tail) = path.split_first().ok_or("empty setting path")?;
    if !tail.is_empty() {
        if !table.contains_key(head) {
            let mut parent = toml_edit::Table::new();
            parent.set_implicit(true);
            table.insert(head, Item::Table(parent));
        }
        let parent = table
            .get_mut(head)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| format!("setting table {head} is not editable"))?;
        return edit_item(parent, tail, new, comments);
    }
    if let Some(mut new) = new {
        if let Some(old) = table.get_mut(head) {
            if let (Some(new_value), Some(old_value)) = (new.as_value_mut(), old.as_value()) {
                *new_value.decor_mut() = old_value.decor().clone();
                value_comments(old_value, false, comments);
            } else {
                item_comments(old, comments);
            }
            *old = new;
        } else {
            table.insert(head, new);
        }
    } else {
        if let Some(key) = table.key(head) {
            key_comments(key, comments);
        }
        if let Some(item) = table.remove(head) {
            item_comments(&item, comments);
        }
    }
    Ok(())
}

// Comments on a removed key or collection survive as standalone lines.
fn collect(raw: Option<&RawString>, dest: &mut String) {
    if let Some(raw) = raw.and_then(RawString::as_str) {
        for line in raw
            .lines()
            .filter(|line| line.trim_start().starts_with('#'))
        {
            dest.push_str(line);
            dest.push('\n');
        }
    }
}

fn decor_comments(decor: &Decor, dest: &mut String) {
    collect(decor.prefix(), dest);
    collect(decor.suffix(), dest);
}

fn key_comments(key: &Key, dest: &mut String) {
    decor_comments(key.leaf_decor(), dest);
    decor_comments(key.dotted_decor(), dest);
}

fn table_comments(table: &dyn TableLike, dest: &mut String) {
    for (name, item) in table.iter() {
        if let Some(key) = table.key(name) {
            key_comments(key, dest);
        }
        item_comments(item, dest);
    }
}

fn item_comments(item: &Item, dest: &mut String) {
    match item {
        Item::Value(value) => value_comments(value, true, dest),
        Item::Table(table) => {
            decor_comments(table.decor(), dest);
            table_comments(table, dest);
        }
        Item::ArrayOfTables(tables) => {
            for table in tables.iter() {
                decor_comments(table.decor(), dest);
                table_comments(table, dest);
            }
        }
        Item::None => {}
    }
}

fn value_comments(value: &toml_edit::Value, outer: bool, dest: &mut String) {
    if outer {
        decor_comments(value.decor(), dest);
    }
    if let Some(items) = value.as_array() {
        for value in items.iter() {
            value_comments(value, true, dest);
        }
        collect(Some(items.trailing()), dest);
    } else if let Some(table) = value.as_inline_table() {
        table_comments(table, dest);
        collect(Some(table.trailing()), dest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(key: &[&str], value: Option<Value>) -> SettingEdit {
        SettingEdit {
            key: key.iter().map(|part| (*part).into()).collect(),
            value,
        }
    }

    #[test]
    fn validates_only_the_overlay_preserves_comments_and_undoes_only_its_key() {
        let dir = std::env::temp_dir().join(format!("kaze-settings-{}", std::process::id()));
        fs::create_dir(&dir).expect("test isolation directory");
        let config = dir.join("config.toml");
        let path = dir.join("settings.toml");
        let base = "[bar]\nthickness = 56\n";
        fs::write(&config, base).expect("base config");
        let initial = "# preserved\n[bar] # header\n# thickness\nthickness = 52 # actual\nend_slots = [\n  # slots\n  'clock',\n]\n";
        fs::write(&path, initial).expect("initial settings");
        assert!(
            SettingsStore::edit(&config, &path, edit(&["bar", "thickness"], Some(7.into())))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).expect("reject invalid"), initial);
        let thickness = edit(&["bar", "thickness"], Some(80.into()));
        let undo = SettingsStore::edit(&config, &path, thickness)
            .expect("edit")
            .expect("undo receipt");
        assert!(fs::read_to_string(&path)
            .expect("updated")
            .contains("thickness = 80 # actual"));
        SettingsStore::edit(
            &config,
            &path,
            edit(
                &["bar", "end_slots"],
                Some(Value::Array(vec!["volume".into()])),
            ),
        )
        .expect("list edit");
        SettingsStore::undo(&config, &path, &undo).expect("undo one key");
        let config_now = Config::load_layered(&config, Some(&path)).expect("valid file");
        assert_eq!(config_now.bar.thickness, 52);
        assert_eq!(config_now.bar.end_slots, ["volume"]);
        assert!(SettingsStore::undo(&config, &path, &undo).is_err());
        SettingsStore::edit(&config, &path, edit(&["bar", "thickness"], None)).expect("reset");
        assert_eq!(
            Config::load_layered(&config, Some(&path))
                .expect("valid reset")
                .bar
                .thickness,
            56
        );
        let final_raw = fs::read_to_string(&path).expect("updated");
        for text in [
            "# preserved",
            "# header",
            "# thickness",
            "# actual",
            "# slots",
        ] {
            assert_eq!(final_raw.matches(text).count(), 1, "{final_raw}");
        }
        assert_eq!(fs::read_to_string(config).expect("base still exists"), base);
        fs::remove_dir_all(dir).expect("test cleanup");
    }
}
