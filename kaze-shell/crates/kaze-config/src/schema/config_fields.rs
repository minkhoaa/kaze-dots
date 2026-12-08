use toml::{Table, Value};

use crate::config_merge::expand_config_path;
use crate::config_types::{is_text_key_chord, parse_key_chord_spec};

use super::{join_path, Diagnostics, Field};

pub(super) const CREDENTIAL_SOURCES: &[&str] = &["secret-service", "file"];

pub(super) const fn keybind(key: &'static str) -> Field {
    const CHORD: Field = Field::string("").checked(required_chord);
    const CHORDS: &[Field] = &[CHORD, Field::array("", &CHORD)];
    Field::one_of(key, CHORDS)
}

fn required_chord(value: &Value, path: &str, diagnostics: &mut Diagnostics) {
    if let Some(text) = value.as_str() {
        if parse_key_chord_spec(text).is_err() {
            diagnostics.warn(path, format!("invalid keybind chord {text:?}"));
        }
    }
}

pub(super) fn chord(value: &Value, path: &str, diagnostics: &mut Diagnostics) {
    if let Some(text) = value.as_str().filter(|text| !text.trim().is_empty()) {
        if parse_key_chord_spec(text).is_err() {
            diagnostics.warn(path, format!("invalid keybind chord {text:?}"));
        }
    }
}

pub(super) fn lockscreen_chord(value: &Value, path: &str, diagnostics: &mut Diagnostics) {
    let Some(text) = value.as_str().filter(|text| !text.trim().is_empty()) else {
        return;
    };
    match parse_key_chord_spec(text) {
        Ok(chord) if is_text_key_chord(&chord) => diagnostics.warn(
            path,
            format!("{text:?} types text into the password field; use a non-printable key or a Ctrl/Alt chord"),
        ),
        Err(_) => diagnostics.warn(path, format!("invalid keybind chord {text:?}")),
        _ => {}
    }
}

pub(super) fn string_at<'a>(table: &'a Table, key: &str) -> &'a str {
    table
        .get(key)
        .and_then(Value::as_str)
        .map_or("", |value| value)
}

pub(super) fn absolute_path(value: &str, parent: &str, key: &str, diag: &mut Diagnostics) {
    if !expand_config_path(value).is_absolute() {
        diag.error(
            join_path(parent, key),
            format!("{key} must resolve to an absolute path"),
        );
    }
}

pub(super) fn is_clock(text: &str) -> bool {
    let [h1, h2, b':', m1, m2] = text.trim().as_bytes() else {
        return false;
    };
    if ![h1, h2, m1, m2].into_iter().all(u8::is_ascii_digit) {
        return false;
    }
    (h1 - b'0') * 10 + (h2 - b'0') < 24 && *m1 < b'6'
}
