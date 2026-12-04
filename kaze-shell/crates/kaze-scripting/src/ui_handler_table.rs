use mlua::Function;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub struct UiHandlerTable {
    functions: BTreeMap<String, Function>,
}

impl UiHandlerTable {
    pub fn register(&mut self, path: &str, property: &str, function: Function) -> String {
        let key = format!("@ui:{path}#{}:{property}", property.len());
        self.functions.insert(key.clone(), function);
        key
    }
    pub fn get(&self, name: &str) -> Option<Function> {
        self.functions.get(name).cloned()
    }
}
