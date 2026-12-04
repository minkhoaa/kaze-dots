use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    color_spec::{ColorSpec, InvalidColorSpec},
    toml_util::Value,
};

pub type WidgetSettingStringMap = BTreeMap<String, String>;
pub type WidgetSettings = BTreeMap<String, WidgetSettingValue>;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum WidgetSettingValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Strings(Vec<String>),
    StringMap(WidgetSettingStringMap),
}

impl WidgetSettingValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            Self::Float(value) => {
                let rounded = value.round();
                ((i64::MIN as f64..-(i64::MIN as f64)).contains(&rounded)).then_some(rounded as i64)
            }
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Float(value) if value.is_finite() => Some(*value),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        let float = self.as_f64()?;
        (float.abs() <= f64::from(f32::MAX)).then_some(float as f32)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_strings(&self) -> Option<&[String]> {
        match self {
            Self::Strings(values) => Some(values),
            Self::String(value) => Some(std::slice::from_ref(value)),
            _ => None,
        }
    }

    pub fn as_string_map(&self) -> Option<&WidgetSettingStringMap> {
        match self {
            Self::StringMap(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_color_spec(&self) -> Result<Option<ColorSpec>, InvalidColorSpec> {
        self.as_str().map(str::parse).transpose()
    }
}

impl From<ColorSpec> for WidgetSettingValue {
    fn from(color: ColorSpec) -> Self {
        Self::String(color.to_string())
    }
}

pub fn read_widget_setting_value(value: &Value) -> Option<WidgetSettingValue> {
    Some(match value {
        Value::Boolean(value) => WidgetSettingValue::Bool(*value),
        Value::Integer(value) => WidgetSettingValue::Integer(*value),
        Value::Float(value) => WidgetSettingValue::Float(*value),
        Value::String(value) => WidgetSettingValue::String(value.clone()),
        Value::Array(values) => WidgetSettingValue::Strings(
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        ),
        Value::Table(values) => WidgetSettingValue::StringMap(
            values
                .iter()
                .map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect::<Option<_>>()?,
        ),
        Value::Datetime(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_integer_coercion_uses_rounding_and_checks_the_boundary() {
        assert_eq!(WidgetSettingValue::Float(-1.5).as_i64(), Some(-2));
        assert_eq!(
            WidgetSettingValue::Float(i64::MIN as f64).as_i64(),
            Some(i64::MIN)
        );
        assert_eq!(WidgetSettingValue::Float(i64::MAX as f64).as_i64(), None);
        assert_eq!(WidgetSettingValue::Float(f64::INFINITY).as_i64(), None);
    }

    #[test]
    fn settings_keep_supported_strings_from_arrays_but_reject_nonstring_map_values(
    ) -> Result<(), toml::de::Error> {
        let table: toml::Table =
            "array = ['first', 1, 'second']\nmap = { first = 'value', second = false }".parse()?;
        assert_eq!(
            read_widget_setting_value(&table["array"]),
            Some(WidgetSettingValue::Strings(vec![
                "first".into(),
                "second".into()
            ]))
        );
        assert_eq!(read_widget_setting_value(&table["map"]), None);
        Ok(())
    }
}
