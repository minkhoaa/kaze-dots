use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs};

fn catalog(path: &str) -> BTreeMap<String, String> {
    println!("cargo:rerun-if-changed={path}");
    let text = fs::read_to_string(path).unwrap_or_else(|err| panic!("{path}: {err}"));
    let mut entries = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        let (key, message) = line.split_once('\t').unwrap_or_else(|| {
            panic!("{path}:{line_no}: expected a key and a tab-separated message")
        });
        assert!(
            key.starts_with(|ch: char| ch.is_ascii_uppercase())
                && key.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && !message.trim().is_empty()
                && !message.contains('\t'),
            "{path}:{line_no}: invalid key or message"
        );
        assert!(
            entries.insert(key.into(), message.into()).is_none(),
            "{path}:{line_no}: duplicate key {key}"
        );
    }
    entries
}

fn main() {
    let en = catalog("locales/en.tsv");
    let vi = catalog("locales/vi.tsv");
    assert!(
        !en.is_empty() && en.keys().eq(vi.keys()),
        "i18n catalog keys must match"
    );

    let mut code =
        String::from("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\npub enum I18nKey {\n");
    for key in en.keys() {
        writeln!(code, "{key},").expect("write message key");
    }
    code.push_str("}\nimpl I18nKey {\npub const ALL: &'static [Self] = &[\n");
    for key in en.keys() {
        writeln!(code, "Self::{key},").expect("write message list");
    }
    code.push_str("    ];\n}\npub fn t(locale: Locale, key: I18nKey) -> &'static str {\nlet (en, vi) = match key {\n");
    for (key, text) in &en {
        writeln!(code, "I18nKey::{key} => ({text:?}, {:?}),", vi[key]).expect("write message");
    }
    code.push_str("};\nmatch locale { Locale::En => en, Locale::Vi => vi }\n}\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build output directory"));
    fs::write(out.join("catalog.rs"), code).expect("write i18n catalog");
}
