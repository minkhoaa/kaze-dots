use toml::Value;

use super::engine::{range_violation, report_widget_issues, validate_value};
use super::{Diagnostics, Field, Range};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetSettingType {
    Bool,
    Int,
    Double,
    OptionalDouble,
    #[default]
    String,
    StringList,
    StringMap,
    Enum,
    Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSettingField {
    pub key: String,
    pub kind: WidgetSettingType,
    pub default_value: Value,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub step: Option<f64>,
    pub enum_values: Vec<String>,
    pub inherits_from_bar: bool,
    pub default_value_counts_as_override: bool,
}

impl Default for WidgetSettingField {
    fn default() -> Self {
        Self {
            key: String::new(),
            kind: WidgetSettingType::String,
            default_value: Value::String(String::new()),
            min_value: None,
            max_value: None,
            step: None,
            enum_values: Vec::new(),
            inherits_from_bar: false,
            default_value_counts_as_override: false,
        }
    }
}

pub type WidgetSettingSchema = Vec<WidgetSettingField>;

const TEXT: Field = Field::string("").hard();
const NUMBER_OR_AUTO: &[Field] = &[
    Field::float("").hard(),
    Field::exact_choices("", &["auto"]).hard(),
];

pub fn validate_widget_shape(
    value: &Value,
    kind: WidgetSettingType,
    range: Range,
    is_allowed: impl Fn(&str) -> bool,
    path: &str,
    owner_path: Option<&str>,
    diag: &mut Diagnostics,
) {
    use WidgetSettingType::*;

    let schema = match kind {
        Bool => Field::bool("").hard(),
        Int => Field::int("").hard(),
        Double => Field::float("").hard(),
        OptionalDouble => Field::one_of("", NUMBER_OR_AUTO).hard(),
        String => TEXT,
        StringList => Field::array("", &TEXT).hard(),
        StringMap => Field::named_table("", &[], &TEXT).hard(),
        Enum => {
            let value = match value {
                Value::String(value) => std::borrow::Cow::Borrowed(value.as_str()),
                Value::Integer(value) => std::borrow::Cow::Owned(value.to_string()),
                _ => {
                    if let Some(owner) = owner_path {
                        diag.component_error(path, owner, "expected a string or integer");
                    } else {
                        diag.error(path, "expected a string or integer");
                    }
                    return;
                }
            };
            if !is_allowed(value.as_ref()) {
                diag.warn(path, format!("{value:?} is not one of the allowed values"));
            }
            return;
        }
        Color => Field::color("", false),
    };
    let mut local = Diagnostics::default();
    validate_value(&schema, value, &mut path.to_owned(), &mut local);
    report_widget_issues(local, owner_path, diag);
    let number = match kind {
        Int => value.as_integer().map(|value| value as f64),
        Double | OptionalDouble => value
            .as_float()
            .or_else(|| value.as_integer().map(|value| value as f64)),
        _ => None,
    };
    if let Some(value) = number.filter(|number| number.is_finite()) {
        if let Some(message) = range_violation(range, value) {
            diag.warn(path, message);
        }
    }
}

pub fn validate_widget_value(
    value: &Value,
    field: &WidgetSettingField,
    path: &str,
    owner_path: Option<&str>,
    diag: &mut Diagnostics,
) {
    let range = Range {
        min: field.min_value,
        max: field.max_value,
        step: field.step,
    };
    validate_widget_shape(
        value,
        field.kind,
        range,
        |option| field.enum_values.iter().any(|allowed| allowed == option),
        path,
        owner_path,
        diag,
    );
}
