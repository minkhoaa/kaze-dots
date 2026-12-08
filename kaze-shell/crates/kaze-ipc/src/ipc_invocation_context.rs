use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcInvocationContext {
    pub widget_name: String,
    pub widget_type: String,
    pub bar_name: String,
    pub output_id: Option<u64>,
}
