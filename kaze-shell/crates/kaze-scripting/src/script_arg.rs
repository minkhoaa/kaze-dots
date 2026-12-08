use kaze_config::widget_setting_value::WidgetSettingValue;
use mlua::{IntoLua, Lua, Value};
use serde_json::{Map, Number};
use std::collections::HashSet;

pub type ScriptArg = serde_json::Value;
pub type ScriptArgs = Vec<ScriptArg>;

#[derive(Debug)]
pub enum ScriptCallbackArgs {
    Json(ScriptArgs),
    Bytes(Vec<u8>),
    Released,
    File(Result<Vec<u8>, String>),
    Process(kaze_system::process::RunResult),
}

impl ScriptCallbackArgs {
    pub fn into_lua_args(self, lua: &Lua) -> mlua::Result<mlua::MultiValue> {
        match self {
            Self::Json(args) => callback_args(lua, &args),
            Self::Released => Ok(mlua::MultiValue::new()),
            Self::Bytes(bytes) => Ok([Value::String(lua.create_string(bytes)?)]
                .into_iter()
                .collect()),
            Self::File(Ok(bytes)) => Ok([Value::String(lua.create_string(bytes)?), Value::Nil]
                .into_iter()
                .collect()),
            Self::File(Err(error)) => Ok([Value::Nil, Value::String(lua.create_string(error)?)]
                .into_iter()
                .collect()),
            Self::Process(result) => {
                let table = lua.create_table()?;
                table.raw_set("exitCode", result.exit_code)?;
                table.raw_set("stdout", lua.create_string(result.out)?)?;
                table.raw_set("stderr", lua.create_string(result.err)?)?;
                table.raw_set("timedOut", result.timed_out)?;
                table.raw_set("stdoutTruncated", result.out_truncated)?;
                table.raw_set("stderrTruncated", result.err_truncated)?;
                Ok([Value::Table(table)].into_iter().collect())
            }
        }
    }
}

pub fn callback_args(lua: &Lua, args: &ScriptArgs) -> mlua::Result<mlua::MultiValue> {
    if args.len() > 128 {
        return Err(runtime_error("too many callback arguments"));
    }
    args.iter().map(|arg| json_to_lua(lua, arg)).collect()
}
const MAX_DEPTH: usize = 32;
const MAX_ITEMS: usize = 16_384;
const MAX_TEXT: usize = 4 * 1024 * 1024;

pub fn runtime_error(message: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::RuntimeError(message.to_string())
}

pub fn setting_to_lua(lua: &Lua, value: &WidgetSettingValue) -> mlua::Result<Value> {
    match value {
        WidgetSettingValue::Bool(v) => v.into_lua(lua),
        WidgetSettingValue::Integer(v) => v.into_lua(lua),
        WidgetSettingValue::Float(v) => v.into_lua(lua),
        WidgetSettingValue::String(v) => v.as_str().into_lua(lua),
        WidgetSettingValue::Strings(v) => lua
            .create_sequence_from(v.iter().map(String::as_str))
            .map(Value::Table),
        WidgetSettingValue::StringMap(v) => lua
            .create_table_from(v.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .map(Value::Table),
    }
}

pub fn json_to_lua(lua: &Lua, value: &ScriptArg) -> mlua::Result<Value> {
    fn convert(
        lua: &Lua,
        value: &ScriptArg,
        depth: usize,
        items: &mut usize,
    ) -> mlua::Result<Value> {
        check_size(depth, items)?;
        match value {
            ScriptArg::Null => Ok(Value::Nil),
            ScriptArg::Bool(b) => b.into_lua(lua),
            ScriptArg::Number(n) => {
                if let Some(i) = n.as_i64() {
                    i.into_lua(lua)
                } else {
                    n.as_f64().into_lua(lua)
                }
            }
            ScriptArg::String(s) => s.as_str().into_lua(lua),
            ScriptArg::Array(values) => {
                let table = lua.create_table()?;
                for (index, value) in values.iter().enumerate() {
                    table.raw_set(index + 1, convert(lua, value, depth + 1, items)?)?;
                }
                Ok(Value::Table(table))
            }
            ScriptArg::Object(values) => {
                let table = lua.create_table()?;
                for (key, value) in values {
                    table.raw_set(key.as_str(), convert(lua, value, depth + 1, items)?)?;
                }
                Ok(Value::Table(table))
            }
        }
    }
    convert(lua, value, 0, &mut 0)
}

fn check_size(depth: usize, items: &mut usize) -> mlua::Result<()> {
    *items += 1;
    if depth >= MAX_DEPTH || *items > MAX_ITEMS {
        return Err(runtime_error("value exceeds nesting or item limit"));
    }
    Ok(())
}

pub fn lua_to_json(value: Value) -> mlua::Result<ScriptArg> {
    #[derive(Default)]
    struct Budget {
        active: HashSet<*const std::ffi::c_void>,
        items: usize,
        bytes: usize,
    }
    impl Budget {
        fn text(&mut self, value: &mlua::String) -> mlua::Result<String> {
            self.bytes = self.bytes.saturating_add(value.as_bytes().len());
            if self.bytes > MAX_TEXT {
                return Err(runtime_error("value exceeds string byte limit"));
            }
            Ok(value.to_str()?.to_owned())
        }
        fn convert(&mut self, value: Value, depth: usize) -> mlua::Result<ScriptArg> {
            check_size(depth, &mut self.items)?;
            Ok(match value {
                Value::Nil => ScriptArg::Null,
                Value::Boolean(v) => ScriptArg::Bool(v),
                Value::Integer(v) => ScriptArg::Number(v.into()),
                Value::Number(v) => ScriptArg::Number(
                    Number::from_f64(v).ok_or_else(|| runtime_error("non-finite number"))?,
                ),
                Value::String(v) => ScriptArg::String(self.text(&v)?),
                Value::Table(table) => {
                    let id = table.to_pointer();
                    if !self.active.insert(id) {
                        return Err(runtime_error("cyclic table"));
                    }
                    let mut array = Vec::new();
                    let mut object = Map::new();
                    for pair in table.pairs::<Value, Value>() {
                        let (key, value) = pair?;
                        match key {
                            Value::Integer(i) if i > 0 => {
                                array.push((i, self.convert(value, depth + 1)?))
                            }
                            Value::String(key) => {
                                object.insert(self.text(&key)?, self.convert(value, depth + 1)?);
                            }
                            _ => {
                                return Err(runtime_error(
                                    "table keys must be strings or positive integers",
                                ))
                            }
                        }
                    }
                    self.active.remove(&id);
                    if array.is_empty() {
                        ScriptArg::Object(object)
                    } else {
                        array.sort_by_key(|(i, _)| *i);
                        if !object.is_empty()
                            || !array
                                .iter()
                                .enumerate()
                                .all(|(index, (key, _))| index as i64 + 1 == *key)
                        {
                            return Err(runtime_error("table must be an object or a dense array"));
                        }
                        ScriptArg::Array(array.into_iter().map(|(_, value)| value).collect())
                    }
                }
                _ => return Err(runtime_error("value cannot be represented as JSON")),
            })
        }
    }
    Budget::default().convert(value, 0)
}
