use toml::{Table, Value};

use super::field::{array_index, Issue};
use super::sections::{root_field, ROOT};
use super::{Diagnostics, Field, Kind, Range, Severity};
use crate::color_spec::color_spec_from_config_string;
use crate::config_types::parse_percent_length;

pub fn lookup(path: &[&str]) -> Option<&'static Field> {
    let (key, tail) = path.split_first()?;
    tail.iter()
        .try_fold(root_field(key)?, |parent, key| parent.kind.child(key))
}

pub fn get<'a>(table: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let (key, tail) = path.split_first()?;
    let mut field = root_field(key)?;
    let mut value = table.get(*key)?;
    for &key in tail {
        field = field.kind.for_value(value)?.child(key)?;
        value = match value {
            Value::Table(table) => table.get(key)?,
            Value::Array(array) => array.get(array_index(key)?)?,
            _ => return None,
        };
    }
    Some(value)
}

pub fn set(table: &mut Table, path: &[&str], value: Value) -> Result<(), Diagnostics> {
    let mut diagnostics = Diagnostics::default();
    let Some(field) = lookup(path) else {
        let key = if path.is_empty() {
            "config".into()
        } else {
            path.join(".")
        };
        diagnostics.error_with_code(key, "unknown setting", "config.unknown-setting");
        return Err(diagnostics);
    };
    let mut location = path.join(".");
    validate_value(field, &value, &mut location, &mut diagnostics);
    if !diagnostics.entries.is_empty() {
        return Err(diagnostics);
    }
    if let Err(prefix_len) = insert_table(table, Kind::Table(ROOT), path, value) {
        location.clear();
        for key in &path[..prefix_len] {
            push_key(&mut location, key);
        }
        diagnostics.error_with_code(
            location,
            "cannot write through this value",
            "config.path-conflict",
        );
        return Err(diagnostics);
    }
    Ok(())
}

fn insert_table(table: &mut Table, kind: Kind, path: &[&str], value: Value) -> Result<(), usize> {
    let [key, tail @ ..] = path else {
        return Err(0);
    };
    let field = kind.child(key).ok_or(1_usize)?;
    if tail.is_empty() {
        table.insert((*key).into(), value);
        return Ok(());
    }
    if let Some(current) = table.get_mut(*key) {
        return insert_value(current, field.kind, tail, value).map_err(|depth| depth + 1);
    }
    if !field.kind.accepts_table() {
        return Err(1);
    }
    let mut nested = Table::new();
    insert_table(&mut nested, field.kind, tail, value).map_err(|depth| depth + 1)?;
    table.insert((*key).into(), Value::Table(nested));
    Ok(())
}

fn insert_value(current: &mut Value, kind: Kind, path: &[&str], value: Value) -> Result<(), usize> {
    let kind = kind.for_value(current).ok_or(0_usize)?;
    match current {
        Value::Table(table) => insert_table(table, kind, path, value),
        Value::Array(array) => {
            let [key, tail @ ..] = path else {
                return Err(0);
            };
            let field = kind.child(key).ok_or(1_usize)?;
            let item = array_index(key)
                .and_then(|index| array.get_mut(index))
                .ok_or(1_usize)?;
            if tail.is_empty() {
                *item = value;
                Ok(())
            } else {
                insert_value(item, field.kind, tail, value).map_err(|depth| depth + 1)
            }
        }
        _ => Err(0),
    }
}

pub fn validate(table: &Table) -> Diagnostics {
    let mut diagnostics = Diagnostics::default();
    let mut path = String::new();
    for (key, value) in table {
        path.push_str(key);
        if let Some(field) = root_field(key) {
            validate_value(field, value, &mut path, &mut diagnostics);
        } else {
            diagnostics.warn_with_code(&path, "unknown section", "config.unknown-section");
        }
        path.clear();
    }
    diagnostics
}

pub(super) fn validate_value(
    field: &Field,
    value: &Value,
    path: &mut String,
    diag: &mut Diagnostics,
) {
    if !field.kind.accepts(value) {
        field.wrong_type.report(
            diag,
            path,
            format!(
                "expected {}, found {}",
                field.kind.description(),
                value.type_str()
            ),
        );
        return;
    }
    match (field.kind, value) {
        (Kind::Float, Value::Float(number)) if !number.is_finite() => {
            field
                .invalid_value
                .report(diag, path, "expected a finite number");
        }
        (Kind::Integer | Kind::Float, Value::Integer(number)) => {
            check_range(field, *number as f64, path, diag);
        }
        (Kind::Float, Value::Float(number)) => check_range(field, *number, path, diag),
        (Kind::Color { allow_empty }, Value::String(text)) => {
            if !(allow_empty && text.trim().is_empty()) {
                if let Err(error) = color_spec_from_config_string(text) {
                    field.invalid_value.report(diag, path, error.to_string());
                }
            }
        }
        (Kind::Length, Value::String(text)) => {
            if let Some(length) = parse_percent_length(text) {
                check_range(field, f64::from(length.value), path, diag);
            } else {
                field.invalid_value.report(
                    diag,
                    path,
                    format!("expected a percentage like \"10%\", found {text:?}"),
                );
            }
        }
        (Kind::Enum(choices), Value::String(text)) => {
            if field.canonical_choice(text).is_none() {
                field.invalid_value.report(
                    diag,
                    path,
                    format!(
                        "unknown value {text:?}; expected one of {}",
                        choices.join(", ")
                    ),
                );
            }
        }
        (Kind::Array(entry), Value::Array(array)) => {
            for (index, value) in array.iter().enumerate() {
                let prefix = path.len();
                push_index(path, index);
                validate_value(entry, value, path, diag);
                path.truncate(prefix);
            }
        }
        (kind @ (Kind::Table(_) | Kind::NamedTable { .. }), Value::Table(table)) => {
            for (key, value) in table {
                let prefix = path.len();
                push_key(path, key);
                if let Some(child) = kind.child(key) {
                    validate_value(child, value, path, diag);
                } else {
                    diag.warn_with_code(path.as_str(), "unknown setting", "config.unknown-setting");
                }
                path.truncate(prefix);
            }
        }
        (Kind::OneOf(alternatives), _) => {
            if let Some(alternative) = alternatives.iter().find(|field| field.kind.accepts(value)) {
                validate_value(alternative, value, path, diag);
            }
        }
        _ => {}
    }
    if let Some(rule) = field.rule {
        rule(value, path, diag);
    }
}

fn check_range(field: &Field, number: f64, path: &str, diag: &mut Diagnostics) {
    if let Some(range) = field.range {
        if let Some(message) = range_violation(range, number) {
            field.invalid_value.report(diag, path, message);
        }
    }
}

pub(super) fn range_violation(range: Range, number: f64) -> Option<String> {
    let bound = range.limit(number)?;
    let relation = if number < bound {
        "below minimum"
    } else {
        "above maximum"
    };
    Some(format!("{relation} {bound}"))
}

pub fn normalize(table: &mut Table) {
    table.retain(|key, value| root_field(key).is_none_or(|field| normalize_value(field, value)));
}

fn normalize_value(field: &Field, value: &mut Value) -> bool {
    if !field.kind.accepts(value) {
        return field.wrong_type != Issue::Warning;
    }
    match field.kind {
        Kind::Float => match value {
            Value::Float(number) => {
                if !number.is_finite() {
                    return field.invalid_value != Issue::Warning;
                }
                if let Some(bound) = field.range.and_then(|range| range.limit(*number)) {
                    *number = bound;
                }
            }
            Value::Integer(number) => {
                let number = *number as f64;
                *value = Value::Float(
                    field
                        .range
                        .and_then(|range| range.limit(number))
                        .unwrap_or(number),
                );
            }
            _ => {}
        },
        Kind::Integer => {
            if let Value::Integer(number) = value {
                if let Some(bound) = field.range.and_then(|range| range.limit(*number as f64)) {
                    *number = bound as i64;
                }
            }
        }
        Kind::Length => {
            if let Value::String(text) = value {
                let Some(length) = parse_percent_length(text) else {
                    return field.invalid_value != Issue::Warning;
                };
                if let Some(bound) = field
                    .range
                    .and_then(|range| range.limit(f64::from(length.value)))
                {
                    *text = format!("{}%", bound as i32);
                }
            }
        }
        Kind::Enum(_) => {
            if let Value::String(text) = value {
                let Some(choice) = field.canonical_choice(text) else {
                    return field.invalid_value != Issue::Warning;
                };
                if *text != choice {
                    text.clear();
                    text.push_str(choice);
                }
            }
        }
        Kind::Array(entry) => {
            if let Value::Array(array) = value {
                array.retain_mut(|value| normalize_value(entry, value));
            }
        }
        kind @ (Kind::Table(_) | Kind::NamedTable { .. }) => {
            if let Value::Table(table) = value {
                table.retain(|key, value| {
                    kind.child(key)
                        .is_none_or(|child| normalize_value(child, value))
                });
            }
        }
        Kind::OneOf(alternatives) => {
            if let Some(alternative) = alternatives.iter().find(|field| field.kind.accepts(value)) {
                return normalize_value(alternative, value);
            }
        }
        _ => {}
    }
    true
}

fn push_key(path: &mut String, key: &str) {
    if !path.is_empty() {
        path.push('.');
    }
    path.push_str(key);
}

fn push_index(path: &mut String, index: usize) {
    use std::fmt::Write;
    let _ = write!(path, "[{index}]");
}

pub(super) fn report_widget_issues(
    source: Diagnostics,
    owner_path: Option<&str>,
    target: &mut Diagnostics,
) {
    target
        .entries
        .extend(source.entries.into_iter().map(|mut entry| {
            if entry.severity == Severity::Error {
                if let Some(owner) = owner_path {
                    entry.recovery_scope = super::RecoveryScope::Component;
                    entry.code = "config.invalid-component".into();
                    entry.owner_path = owner.into();
                }
            }
            entry
        }));
}
