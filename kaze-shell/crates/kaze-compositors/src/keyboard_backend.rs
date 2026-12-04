use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct KeyboardLayoutState {
    pub names: Vec<String>,
    #[serde(alias = "current_idx")]
    pub current_index: usize,
}

impl KeyboardLayoutState {
    pub fn current_name(&self) -> Option<&str> {
        self.names
            .get(self.current_index)
            .map(String::as_str)
            .filter(|name| !name.is_empty())
    }

    pub(crate) fn from_json(value: &serde_json::Value) -> Option<Self> {
        let layout = Self::deserialize(value).ok()?;
        (layout.current_index < layout.names.len()).then_some(layout)
    }

    pub fn single(name: &str) -> Self {
        Self {
            names: vec![name.to_owned()],
            current_index: 0,
        }
    }
}
