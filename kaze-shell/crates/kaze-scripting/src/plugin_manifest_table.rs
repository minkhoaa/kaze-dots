use std::{cell::RefCell, collections::BTreeSet};
use toml::{Table, Value};

pub struct ManifestTable<'a> {
    table: &'a Table,
    context: String,
    read: RefCell<BTreeSet<String>>,
    problems: &'a RefCell<Vec<String>>,
}

impl<'a> ManifestTable<'a> {
    pub fn new(
        table: &'a Table,
        context: impl Into<String>,
        problems: &'a RefCell<Vec<String>>,
    ) -> Self {
        Self {
            table,
            context: context.into(),
            read: RefCell::default(),
            problems,
        }
    }

    pub fn child<'b>(
        &'b self,
        table: &'b Table,
        context: impl std::fmt::Display,
    ) -> ManifestTable<'b> {
        let context = if self.context.is_empty() {
            context.to_string()
        } else {
            format!("{} {context}", self.context)
        };
        ManifestTable::new(table, context, self.problems)
    }

    pub fn get(&self, key: &str) -> Option<&'a Value> {
        self.read.borrow_mut().insert(key.to_owned());
        self.table.get(key)
    }

    pub fn problem(&self, message: impl std::fmt::Display) {
        self.problems.borrow_mut().push(self.error(message));
    }

    pub fn error(&self, message: impl std::fmt::Display) -> String {
        if self.context.is_empty() {
            message.to_string()
        } else {
            format!("{}: {message}", self.context)
        }
    }

    pub fn report_unknown_keys(&self) {
        let read = self.read.borrow();
        for key in self.table.keys().filter(|key| !read.contains(*key)) {
            self.problem(format_args!("unknown key '{key}'"));
        }
    }

    pub fn typed<T>(
        &self,
        key: &str,
        convert: impl FnOnce(&'a Value) -> Option<T>,
        ty: &str,
    ) -> Option<T> {
        let value = self.get(key)?;
        convert(value).or_else(|| {
            self.problem(format_args!("{key} must be {ty}"));
            None
        })
    }

    pub fn string(&self, key: &str, default: &str) -> String {
        self.typed(key, Value::as_str, "a string")
            .unwrap_or(default)
            .to_owned()
    }

    pub fn boolean(&self, key: &str, default: bool) -> bool {
        self.typed(key, Value::as_bool, "a bool").unwrap_or(default)
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        self.typed(key, Value::as_array, "an array of strings")
            .into_iter()
            .flatten()
            .filter_map(|value| {
                value.as_str().map(str::to_owned).or_else(|| {
                    self.problem(format_args!("{key} must contain only strings"));
                    None
                })
            })
            .collect()
    }

    pub fn require_api(&self, key: &str, api: u32, minimum: u32) -> Result<(), String> {
        if self.get(key).is_some() && api < minimum {
            Err(self.error(format_args!("{key} requires plugin_api >= {minimum}")))
        } else {
            Ok(())
        }
    }

    pub fn strict<T>(
        &self,
        key: &str,
        convert: impl FnOnce(&'a Value) -> Option<T>,
        ty: &str,
    ) -> Result<Option<T>, String> {
        self.get(key)
            .map(|value| {
                convert(value).ok_or_else(|| self.error(format_args!("{key} must be {ty}")))
            })
            .transpose()
    }
}

pub fn finite_number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|v| v as f64))
        .filter(|v| v.is_finite())
}
