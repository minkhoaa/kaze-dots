use crate::{
    plugin_api::UI_CALLBACK_CLOSURE_PLUGIN_API_VERSION, script_arg::runtime_error,
    ui_handler_table::UiHandlerTable,
};
use mlua::{Table, Value};
use std::collections::{BTreeMap, BTreeSet};

const NODE_LIMIT: usize = 4096;
const DEPTH_LIMIT: usize = 32;
const CHILD_LIMIT: usize = 256;
const PROP_LIMIT: usize = 256;
const ARRAY_LIMIT: usize = 8192;
const TEXT_LIMIT: usize = 4 * 1024 * 1024;

pub const NODE_TYPES: &[&str] = &[
    "column",
    "row",
    "box",
    "label",
    "fill_label",
    "glyph",
    "image",
    "color_picker",
    "pixel_stream",
    "separator",
    "spacer",
    "progress",
    "ring",
    "button",
    "graph",
    "input",
    "markdown",
    "select",
    "segmented",
    "slider",
    "toggle",
    "scroll",
    "drag_source",
    "drop_zone",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiOption {
    pub label: String,
    pub glyph: String,
    pub tooltip: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiTreeValue {
    Bool(bool),
    Number(f64),
    String(String),
    Numbers(Vec<f64>),
    Strings(Vec<String>),
    Options(Vec<UiOption>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiTreeNode {
    pub kind: String,
    pub key: String,
    pub props: BTreeMap<String, UiTreeValue>,
    pub children: Vec<Self>,
}

pub fn read_ui_tree(
    root: Table,
    api: u32,
    handlers: &mut UiHandlerTable,
) -> mlua::Result<UiTreeNode> {
    let mut parser = TreeParser {
        api,
        handlers: UiHandlerTable::default(),
        nodes: 0,
        text_bytes: 0,
        array_items: 0,
    };
    let tree = parser.node(root, 0, "", 0)?;
    *handlers = parser.handlers;
    Ok(tree)
}

struct TreeParser {
    api: u32,
    handlers: UiHandlerTable,
    nodes: usize,
    text_bytes: usize,
    array_items: usize,
}

impl TreeParser {
    fn string(&mut self, value: mlua::String) -> mlua::Result<String> {
        self.text_bytes = self.text_bytes.saturating_add(value.as_bytes().len());
        if self.text_bytes > TEXT_LIMIT {
            return Err(runtime_error("UI tree exceeds string byte limit"));
        }
        Ok(value.to_str()?.to_owned())
    }
    fn node(
        &mut self,
        table: Table,
        depth: usize,
        parent: &str,
        position: usize,
    ) -> mlua::Result<UiTreeNode> {
        self.nodes += 1;
        if self.nodes > NODE_LIMIT || depth >= DEPTH_LIMIT {
            return Err(runtime_error("UI tree exceeds node or depth limit"));
        }
        let kind = self.string(table.raw_get("type")?)?;
        if !NODE_TYPES.contains(&kind.as_str()) {
            return Err(runtime_error(format_args!("unknown UI node '{kind}'")));
        }
        let raw_props = table.raw_get::<Option<Table>>("props")?;
        let key = raw_props
            .as_ref()
            .map(|props| props.raw_get::<Option<mlua::String>>("key"))
            .transpose()?
            .flatten()
            .map(|key| self.string(key))
            .transpose()?
            .unwrap_or_default();
        if key.len() > 256 {
            return Err(runtime_error("UI node key is too long"));
        }
        let path = if key.is_empty() {
            format!("{parent}/{kind}:i{position}")
        } else {
            format!("{parent}/{kind}:k{}:{key}", key.len())
        };
        let mut props = BTreeMap::new();
        if let Some(table) = raw_props {
            for (index, pair) in table.pairs::<mlua::String, Value>().enumerate() {
                if index == PROP_LIMIT {
                    return Err(runtime_error("too many UI node properties"));
                }
                let (name, value) = pair?;
                let name = self.string(name)?;
                if name != "key" {
                    if let Some(value) = self.prop(&kind, &path, &name, value)? {
                        props.insert(name, value);
                    }
                }
            }
        }
        let mut children = Vec::new();
        let mut keys = BTreeSet::new();
        if let Some(table) = table.raw_get::<Option<Table>>("children")? {
            if table.raw_len() > CHILD_LIMIT {
                return Err(runtime_error("too many UI children"));
            }
            for (index, child) in table.sequence_values::<Table>().enumerate() {
                let child = self.node(child?, depth + 1, &path, index)?;
                if !child.key.is_empty() && !keys.insert(child.key.clone()) {
                    return Err(runtime_error("duplicate sibling key"));
                }
                children.push(child);
            }
        }
        Ok(UiTreeNode {
            kind,
            key,
            props,
            children,
        })
    }

    fn prop(
        &mut self,
        kind: &str,
        path: &str,
        name: &str,
        value: Value,
    ) -> mlua::Result<Option<UiTreeValue>> {
        Ok(Some(match value {
            Value::Boolean(value) => UiTreeValue::Bool(value),
            Value::Integer(value) => UiTreeValue::Number(value as f64),
            Value::Number(value) if value.is_finite() => UiTreeValue::Number(value),
            Value::String(value) => UiTreeValue::String(self.string(value)?),
            Value::Function(value) => {
                if self.api < UI_CALLBACK_CLOSURE_PLUGIN_API_VERSION {
                    return Err(runtime_error(
                        "UI callback closures require plugin_api >= 9",
                    ));
                }
                UiTreeValue::String(self.handlers.register(path, name, value))
            }
            Value::Table(table) => self.array(
                table,
                kind == "segmented" && name == "options",
                name == "accepts",
            )?,
            _ => return Ok(None),
        }))
    }

    fn array(
        &mut self,
        table: Table,
        options: bool,
        prefer_strings: bool,
    ) -> mlua::Result<UiTreeValue> {
        let mut result = if options {
            UiTreeValue::Options(Vec::new())
        } else if matches!(table.raw_get::<Value>(1)?, Value::String(_))
            || (prefer_strings && table.raw_len() == 0)
        {
            UiTreeValue::Strings(Vec::new())
        } else {
            UiTreeValue::Numbers(Vec::new())
        };
        for value in table.sequence_values::<Value>() {
            self.array_items += 1;
            if self.array_items > ARRAY_LIMIT {
                return Err(runtime_error("UI tree exceeds array item limit"));
            }
            match (&mut result, value?) {
                (UiTreeValue::Numbers(out), Value::Integer(v)) => out.push(v as f64),
                (UiTreeValue::Numbers(out), Value::Number(v)) if v.is_finite() => out.push(v),
                (UiTreeValue::Strings(out), Value::String(v)) => out.push(self.string(v)?),
                (UiTreeValue::Options(out), Value::String(v)) => {
                    let value = self.string(v)?;
                    if value.is_empty() {
                        return Err(runtime_error("invalid segmented option"));
                    }
                    out.push(UiOption {
                        label: value.clone(),
                        value,
                        ..UiOption::default()
                    });
                }
                (UiTreeValue::Options(out), Value::Table(v)) => {
                    let mut read = |key| match v.raw_get::<Value>(key)? {
                        Value::Nil => Ok(None),
                        Value::String(s) => self.string(s).map(Some),
                        _ => Err(runtime_error("segmented option fields must be strings")),
                    };
                    let label = read("label")?.unwrap_or_default();
                    let value = read("value")?.unwrap_or_else(|| label.clone());
                    let glyph = read("glyph")?.unwrap_or_default();
                    let tooltip = read("tooltip")?.unwrap_or_default();
                    if label.is_empty()
                        && (value.is_empty() || glyph.is_empty() || tooltip.is_empty())
                    {
                        return Err(runtime_error("invalid segmented option"));
                    }
                    out.push(UiOption {
                        label,
                        value,
                        glyph,
                        tooltip,
                    });
                }
                _ => return Err(runtime_error("invalid UI array item")),
            }
        }
        Ok(result)
    }
}
