use toml::Value;

use super::{Diagnostics, Range};

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Any,
    Boolean,
    Integer,
    Float,
    String,
    Color {
        allow_empty: bool,
    },
    Length,
    Enum(&'static [&'static str]),
    Array(&'static Field),
    Table(&'static [Field]),
    NamedTable {
        fields: &'static [Field],
        entry: &'static Field,
    },
    OneOf(&'static [Field]),
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub kind: Kind,
    pub range: Option<Range>,
    pub(super) wrong_type: Issue,
    pub(super) invalid_value: Issue,
    pub(super) rule: Option<Rule>,
    matching: Matching,
}

type Rule = fn(&Value, &str, &mut Diagnostics);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Issue {
    Warning,
    Error,
    Fatal(&'static str),
}

impl Issue {
    pub(super) fn report(
        self,
        diagnostics: &mut Diagnostics,
        path: &str,
        message: impl Into<String>,
    ) {
        match self {
            Self::Warning => diagnostics.warn(path, message),
            Self::Error => diagnostics.error(path, message),
            Self::Fatal(code) => diagnostics.fatal_with_code(path, message, code),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Matching {
    Trimmed,
    Exact,
    IgnoreCase,
}

pub(super) const ANY_VALUE: Field = Field::new("", Kind::Any);
pub(super) const TEXT: Field = Field::string("");
const STRING_OR_STRINGS: &[Field] = &[TEXT, Field::strings("")];

impl Field {
    const fn new(key: &'static str, kind: Kind) -> Self {
        Self {
            key,
            kind,
            range: None,
            wrong_type: Issue::Warning,
            invalid_value: Issue::Warning,
            rule: None,
            matching: Matching::Trimmed,
        }
    }

    pub(super) const fn any(key: &'static str) -> Self {
        Self::new(key, Kind::Any)
    }

    pub(super) const fn bool(key: &'static str) -> Self {
        Self::new(key, Kind::Boolean)
    }

    pub(super) const fn int(key: &'static str) -> Self {
        Self::new(key, Kind::Integer)
    }

    pub(super) const fn float(key: &'static str) -> Self {
        Self::new(key, Kind::Float)
    }

    pub(super) const fn string(key: &'static str) -> Self {
        Self::new(key, Kind::String)
    }

    pub(super) const fn color(key: &'static str, allow_empty: bool) -> Self {
        Self::new(key, Kind::Color { allow_empty }).hard()
    }

    pub(super) const fn length(key: &'static str, percent_range: Range) -> Self {
        Self::new(key, Kind::Length).ranged(percent_range)
    }

    pub(super) const fn choices(key: &'static str, choices: &'static [&'static str]) -> Self {
        Self::new(key, Kind::Enum(choices))
    }

    pub(super) const fn exact_choices(key: &'static str, choices: &'static [&'static str]) -> Self {
        Self {
            matching: Matching::Exact,
            ..Self::choices(key, choices)
        }
    }

    pub(super) const fn insensitive_choices(
        key: &'static str,
        choices: &'static [&'static str],
    ) -> Self {
        Self {
            matching: Matching::IgnoreCase,
            ..Self::choices(key, choices)
        }
    }

    pub(super) const fn strings(key: &'static str) -> Self {
        Self::array(key, &TEXT)
    }

    pub(super) const fn string_map(key: &'static str) -> Self {
        Self::named_table(key, &[], &TEXT)
    }

    pub(super) const fn string_or_strings(key: &'static str) -> Self {
        Self::one_of(key, STRING_OR_STRINGS)
    }

    pub(super) const fn array(key: &'static str, entry: &'static Field) -> Self {
        Self::new(key, Kind::Array(entry))
    }

    pub(super) const fn table(key: &'static str, fields: &'static [Field]) -> Self {
        Self::new(key, Kind::Table(fields))
    }

    pub(super) const fn named_table(
        key: &'static str,
        fields: &'static [Field],
        entry: &'static Field,
    ) -> Self {
        Self::new(key, Kind::NamedTable { fields, entry })
    }

    pub(super) const fn one_of(key: &'static str, alternatives: &'static [Field]) -> Self {
        Self::new(key, Kind::OneOf(alternatives))
    }

    pub(super) const fn ranged(self, range: Range) -> Self {
        Self {
            range: Some(range),
            ..self
        }
    }

    pub(super) const fn hard(self) -> Self {
        Self {
            wrong_type: Issue::Error,
            invalid_value: Issue::Error,
            ..self
        }
    }

    pub(super) const fn hard_value(self) -> Self {
        Self {
            invalid_value: Issue::Error,
            ..self
        }
    }

    pub(super) const fn fatal_wrong_type(self, code: &'static str) -> Self {
        Self {
            wrong_type: Issue::Fatal(code),
            ..self
        }
    }

    pub(super) const fn checked(self, rule: Rule) -> Self {
        Self {
            rule: Some(rule),
            ..self
        }
    }

    pub(super) fn canonical_choice(&self, value: &str) -> Option<&'static str> {
        let Kind::Enum(choices) = self.kind else {
            return None;
        };
        choices.iter().copied().find(|choice| match self.matching {
            Matching::Trimmed => *choice == value.trim(),
            Matching::Exact => *choice == value,
            Matching::IgnoreCase => choice.eq_ignore_ascii_case(value.trim()),
        })
    }
}

pub(super) fn find_field(fields: &'static [Field], key: &str) -> Option<&'static Field> {
    fields.iter().find(|field| field.key == key)
}

pub(super) fn array_index(key: &str) -> Option<usize> {
    if key.bytes().all(|byte| byte.is_ascii_digit()) {
        key.parse().ok()
    } else {
        None
    }
}

impl Kind {
    pub(super) fn child(self, key: &str) -> Option<&'static Field> {
        match self {
            Self::Any => Some(&ANY_VALUE),
            Self::Table(fields) => find_field(fields, key),
            Self::NamedTable { fields, entry } => find_field(fields, key).or(Some(entry)),
            Self::Array(entry) => array_index(key).map(|_| entry),
            Self::OneOf(alternatives) => {
                alternatives.iter().find_map(|field| field.kind.child(key))
            }
            _ => None,
        }
    }

    pub(super) fn for_value(self, value: &Value) -> Option<Self> {
        match self {
            Self::OneOf(alternatives) => alternatives
                .iter()
                .find_map(|field| field.kind.for_value(value)),
            _ => self.accepts(value).then_some(self),
        }
    }

    pub(super) fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Any => true,
            Self::Boolean => value.is_bool(),
            Self::Integer => value.is_integer(),
            Self::Float => value.is_float() || value.is_integer(),
            Self::String | Self::Color { .. } | Self::Enum(_) => value.is_str(),
            Self::Length => value.is_integer() || value.is_str(),
            Self::Array(_) => value.is_array(),
            Self::Table(_) | Self::NamedTable { .. } => value.is_table(),
            Self::OneOf(alternatives) => alternatives.iter().any(|field| field.kind.accepts(value)),
        }
    }

    pub(super) fn accepts_table(self) -> bool {
        match self {
            Self::Table(_) | Self::NamedTable { .. } | Self::Any => true,
            Self::OneOf(choices) => choices.iter().any(|field| field.kind.accepts_table()),
            _ => false,
        }
    }

    pub(super) fn description(self) -> String {
        match self {
            Self::Any => "any value".into(),
            Self::Boolean => "a boolean".into(),
            Self::Integer => "an integer".into(),
            Self::Float => "a number".into(),
            Self::String => "a string".into(),
            Self::Color { .. } => "a color string".into(),
            Self::Length => "an integer or a percentage string".into(),
            Self::Enum(choices) => format!("one of {}", choices.join(", ")),
            Self::Array(_) => "an array".into(),
            Self::Table(_) | Self::NamedTable { .. } => "a table".into(),
            Self::OneOf(choices) => choices
                .iter()
                .map(|field| field.kind.description())
                .collect::<Vec<_>>()
                .join(" or "),
        }
    }
}
