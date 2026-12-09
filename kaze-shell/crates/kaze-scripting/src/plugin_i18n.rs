use crate::plugin_source_paths::{confined_file, read_bounded_text};
use serde_json::Value;
use std::{collections::BTreeMap, io, path::Path};

#[derive(Clone, Debug, Default)]
pub struct PluginTranslationCatalog {
    values: BTreeMap<String, String>,
}

impl PluginTranslationCatalog {
    pub fn load(plugin_dir: &Path, language: &str) -> (Self, Vec<String>) {
        let mut catalog = Self::default();
        let mut errors = Vec::new();
        let locales = [
            Some("en"),
            (language != "en"
                && !language.is_empty()
                && language
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')))
            .then_some(language),
        ];
        for language in locales.into_iter().flatten() {
            let path = format!("translations/{language}.json");
            match confined_file(plugin_dir, Path::new(&path))
                .and_then(|p| read_bounded_text(&p, 1024 * 1024))
                .and_then(|body| serde_json::from_str::<Value>(&body).map_err(io::Error::other))
            {
                Ok(value) => catalog.merge("", value),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => errors.push(format!("{path}: {e}")),
            }
        }
        (catalog, errors)
    }

    fn merge(&mut self, prefix: &str, value: Value) {
        match value {
            Value::Object(values) => {
                for (key, value) in values {
                    let key = if prefix.is_empty() {
                        key
                    } else {
                        format!("{prefix}.{key}")
                    };
                    self.merge(&key, value);
                }
            }
            Value::String(value) if !prefix.is_empty() => {
                self.values.insert(prefix.to_owned(), value);
            }
            _ => {}
        }
    }
    pub fn has(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }
    pub fn translate(&self, key: &str, subst: &BTreeMap<String, String>) -> String {
        let Some(value) = self.values.get(key) else {
            return key.to_owned();
        };
        if subst.is_empty() {
            return value.clone();
        }
        const MAX_TRANSLATION_OUTPUT_BYTES: usize = 1024 * 1024;
        let mut rest = value.as_str();
        let mut output = String::with_capacity(rest.len());
        while let Some((prefix, tail)) = rest.split_once('{') {
            let Some((name, next)) = tail.split_once('}') else {
                break;
            };
            if output.len().saturating_add(prefix.len()) > MAX_TRANSLATION_OUTPUT_BYTES {
                return output;
            }
            output.push_str(prefix);
            if let Some(value) = subst.get(name) {
                if output.len().saturating_add(value.len()) > MAX_TRANSLATION_OUTPUT_BYTES {
                    return output;
                }
                output.push_str(value);
            } else {
                if output.len().saturating_add(name.len()).saturating_add(2)
                    > MAX_TRANSLATION_OUTPUT_BYTES
                {
                    return output;
                }
                output.push('{');
                output.push_str(name);
                output.push('}');
            }
            rest = next;
        }
        if output.len().saturating_add(rest.len()) <= MAX_TRANSLATION_OUTPUT_BYTES {
            output.push_str(rest);
        }
        output
    }
}
