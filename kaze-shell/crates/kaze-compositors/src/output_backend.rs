use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputState {
    pub focused: Option<String>,
    pub power: BTreeMap<String, bool>,
}
