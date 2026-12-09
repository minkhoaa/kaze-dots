use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

use serde_json::{Map, Value};

use super::language_tag::{catalog_language_candidates, is_rtl_language, normalize_language_tag};
use crate::core::log::Logger;
use crate::util::file_utils::read_regular_file_bounded;

pub type Catalog = HashMap<String, String>;

const LOG: Logger<'static> = Logger::new("i18n");

const STATIC_EN: &[(&str, &str)] = &[
    (
        "auth.fingerprint.disconnected",
        "Fingerprint reader disconnected",
    ),
    ("auth.fingerprint.error", "Fingerprint error"),
    ("auth.fingerprint.no-match", "Fingerprint not recognized"),
    (
        "auth.fingerprint.not-centered",
        "Center your finger on the sensor",
    ),
    ("auth.fingerprint.present", "Reading fingerprint..."),
    ("auth.fingerprint.ready", "Touch fingerprint sensor"),
    (
        "auth.fingerprint.remove-and-retry",
        "Remove finger and try again",
    ),
    ("auth.fingerprint.retry", "Try scanning again"),
    ("auth.fingerprint.swipe-too-short", "Swipe was too short"),
    (
        "auth.fingerprint.too-many-attempts",
        "Too many fingerprint attempts",
    ),
    ("control-center.home.uptime", "Up {uptime}"),
    ("settings.schema.templates.dynamic-output", "Dynamic output"),
    ("time.duration.less-than-minute", "less than a minute"),
    ("time.duration.three-parts", "{first}, {second}, {third}"),
    ("time.duration.two-parts", "{first}, {second}"),
    ("time.file.unknown", "Unknown"),
    ("time.relative.days-ago", "{count} day ago"),
    ("time.relative.days-ago-plural", "{count} days ago"),
    ("time.relative.hours-ago", "{count} hour ago"),
    ("time.relative.hours-ago-plural", "{count} hours ago"),
    ("time.relative.just-now", "Just now"),
    ("time.relative.minutes-ago", "{count} minute ago"),
    ("time.relative.minutes-ago-plural", "{count} minutes ago"),
    ("time.units.day", "{count} day"),
    ("time.units.day-plural", "{count} days"),
    ("time.units.hour", "{count} hour"),
    ("time.units.hour-plural", "{count} hours"),
    ("time.units.minute", "{count} minute"),
    ("time.units.minute-plural", "{count} minutes"),
];

fn static_en_lookup(key: &str) -> Option<&'static str> {
    STATIC_EN
        .binary_search_by_key(&key, |&(k, _)| k)
        .ok()
        .map(|idx| STATIC_EN[idx].1)
}

#[derive(Default)]
pub struct Service {
    active: Catalog,
    fallback: Catalog,
    language: String,
    requested_language: String,
    rtl: bool,
    root: Option<PathBuf>,
}

static INSTANCE: LazyLock<RwLock<Service>> = LazyLock::new(|| RwLock::new(Service::default()));

impl Service {
    pub fn instance() -> &'static RwLock<Self> {
        &INSTANCE
    }

    pub fn with_asset_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
            ..Self::default()
        }
    }

    pub fn init(&mut self, preferred_language: &str) {
        self.init_resolved(resolve_requested_language(preferred_language));
    }

    fn init_resolved(&mut self, candidate: String) {
        let Some(root) = self.root.clone() else {
            self.active.clear();
            self.fallback.clear();
            self.language = "en".into();
            self.rtl = false;
            self.requested_language = candidate;
            return;
        };
        if let Some(english) = load_catalog(&root, "en") {
            self.fallback = english;
        } else {
            LOG.warn(format_args!("could not load English fallback catalog"));
        }

        for lang in catalog_language_candidates(&candidate)
            .into_iter()
            .filter(|_| candidate != "en")
        {
            if let Some(catalog) = load_catalog(&root, &lang) {
                if lang == candidate {
                    LOG.info(format_args!("language: {lang}"));
                } else {
                    LOG.info(format_args!("language: {lang} (from {candidate})"));
                }
                self.active = catalog;
                self.rtl = is_rtl_language(&lang);
                self.language = lang;
                self.requested_language = candidate;
                return;
            }
        }
        if candidate.is_empty() || candidate == "en" {
            LOG.info(format_args!("language: en"));
        } else {
            LOG.warn(format_args!(
                "no catalog for '{candidate}', falling back to English"
            ));
        }
        self.active.clear();
        self.language = "en".into();
        self.rtl = false;
        self.requested_language = candidate;
    }

    pub fn set_language(&mut self, language: &str) {
        let candidate = resolve_requested_language(language);
        if candidate != self.requested_language {
            self.init_resolved(candidate);
        }
    }

    pub fn language(&self) -> &str {
        &self.language
    }
    pub fn requested_language(&self) -> &str {
        &self.requested_language
    }
    pub fn rtl(&self) -> bool {
        self.rtl
    }

    pub fn lookup(&self, dotted_key: &str) -> &str {
        self.active
            .get(dotted_key)
            .or_else(|| self.fallback.get(dotted_key))
            .map(String::as_str)
            .or_else(|| {
                self.root
                    .is_none()
                    .then(|| static_en_lookup(dotted_key))
                    .flatten()
            })
            .unwrap_or("")
    }
}

fn detect_system_language(getenv: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| getenv(name).filter(|value| !value.is_empty()))
        .map_or_else(String::new, |value| normalize_language_tag(&value))
}

fn resolve_requested_language(preferred: &str) -> String {
    if preferred.is_empty() {
        detect_system_language(|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        })
    } else {
        normalize_language_tag(preferred)
    }
}

fn load_catalog(root: &Path, lang: &str) -> Option<Catalog> {
    let path = root.join(format!("translations/{lang}.json"));
    let bytes = read_regular_file_bounded(&path, 4 * 1024 * 1024, false).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(value)) => {
            let mut catalog = Catalog::new();
            flatten(value, "", &mut catalog, 0);
            Some(catalog)
        }
        Ok(_) => {
            LOG.warn(format_args!(
                "catalog {} is not a JSON object",
                path.display()
            ));
            None
        }
        Err(error) => {
            LOG.error(format_args!("failed to parse {}: {error}", path.display()));
            None
        }
    }
}

fn flatten(object: Map<String, Value>, prefix: &str, catalog: &mut Catalog, depth: usize) {
    if depth >= 64 {
        return;
    }
    for (key, value) in object {
        let path = if prefix.is_empty() {
            key
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            Value::Object(value) => flatten(value, &path, catalog, depth + 1),
            Value::String(value) => {
                catalog.insert(path, value);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io};

    #[test]
    fn selects_one_active_catalog_then_english_and_keeps_last_good_english() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("translations");
        fs::create_dir(&path)?;
        fs::write(
            path.join("en.json"),
            r#"{"a":{"b":"en","blank":"English"},"n":1,"fallback":"yes"}"#,
        )?;
        fs::write(path.join("zh-Hant-TW.json"), "[]")?;
        fs::write(path.join("zh-TW.json"), "{invalid")?;
        fs::write(
            path.join("zh-Hant.json"),
            r#"{"a":{"b":"regional","blank":""}}"#,
        )?;
        fs::write(path.join("zh.json"), r#"{"other":"base"}"#)?;
        fs::write(path.join("ar.json"), r#"{"a":{"b":"arabic"}}"#)?;
        let mut service = Service::with_asset_root(root.path());
        service.init("zh_TW");
        assert_eq!(service.language(), "zh-Hant");
        assert_eq!(service.requested_language(), "zh-TW");
        assert_eq!(service.lookup("a.b"), "regional");
        assert_eq!(service.lookup("a.blank"), "");
        assert_eq!(service.lookup("fallback"), "yes");
        assert_eq!(service.lookup("n"), "");
        assert_eq!(service.lookup("other"), "");
        fs::write(path.join("zh-TW.json"), r#"{"a":{"b":"do not reload"}}"#)?;
        service.set_language("zh_TW.UTF-8");
        assert_eq!(service.lookup("a.b"), "regional");
        fs::remove_file(path.join("en.json"))?;
        service.set_language("ar-EG");
        assert!(service.rtl());
        assert_eq!(service.lookup("fallback"), "yes");
        service.set_language("xx");
        assert_eq!(service.language(), "en");
        assert!(!service.rtl());
        assert_eq!(service.lookup("a.b"), "en");
        Ok(())
    }

    #[test]
    fn respects_locale_precedence_even_for_c_locale() {
        assert_eq!(
            detect_system_language(|key| Some(
                match key {
                    "LC_ALL" => "C",
                    _ => "en_US",
                }
                .into()
            )),
            ""
        );
        assert_eq!(
            detect_system_language(|key| (key == "LC_MESSAGES").then(|| "sr_RS@latin".into())),
            "sr-RS"
        );
    }

    #[test]
    fn load_catalog_rejects_fifo_without_blocking() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let translations = root.path().join("translations");
        fs::create_dir(&translations)?;
        let fifo = translations.join("en.json");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("cstr");
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(load_catalog(root.path(), "en").is_none());
        Ok(())
    }
}
