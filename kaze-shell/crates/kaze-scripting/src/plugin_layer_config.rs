use crate::plugin_manifest_table::ManifestTable;
use serde::Deserialize;
use toml::Value;

pub const TOP: u32 = 1;
pub const BOTTOM: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
const MAX_EXTENT: i64 = 1 << 16;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PluginLayerLevel {
    Background,
    Bottom,
    #[default]
    Top,
    Overlay,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PluginLayerKeyboard {
    #[default]
    None,
    OnDemand,
    Exclusive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerMargins {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLayerConfig {
    pub layer: PluginLayerLevel,
    pub anchors: u32,
    pub width: u32,
    pub height: u32,
    pub margins: LayerMargins,
    pub exclusive_zone: Option<i32>,
    pub keyboard: PluginLayerKeyboard,
    pub click_through: bool,
    pub output: String,
}

impl Default for PluginLayerConfig {
    fn default() -> Self {
        Self {
            layer: PluginLayerLevel::Top,
            anchors: 0,
            width: 0,
            height: 0,
            margins: LayerMargins::default(),
            exclusive_zone: Some(0),
            keyboard: PluginLayerKeyboard::None,
            click_through: false,
            output: "all".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginLayerConfigPatch {
    pub layer: Option<PluginLayerLevel>,
    pub anchors: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub margins: Option<LayerMargins>,
    pub exclusive_zone: Option<Option<i32>>,
    pub keyboard: Option<PluginLayerKeyboard>,
    pub click_through: Option<bool>,
    pub output: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginLayerCommand {
    Show,
    Hide,
    Configure(PluginLayerConfigPatch),
}

impl PluginLayerConfig {
    pub fn apply(&mut self, patch: PluginLayerConfigPatch) {
        macro_rules! update { ($($field:ident),+) => { $(if let Some(value) = patch.$field { self.$field = value; })+ }; }
        update!(
            layer,
            anchors,
            width,
            height,
            margins,
            exclusive_zone,
            keyboard,
            click_through,
            output
        );
    }
}

pub fn parse_layer_patch(table: &ManifestTable<'_>) -> Result<PluginLayerConfigPatch, String> {
    fn integer(value: &Value, min: i64) -> Option<i64> {
        value
            .as_integer()
            .filter(|n| (min..=MAX_EXTENT).contains(n))
    }
    let anchors = table.strict(
        "anchors",
        |value| {
            value.as_array()?.iter().try_fold(0, |mask, value| {
                let flag = match value.as_str()? {
                    "top" => TOP,
                    "bottom" => BOTTOM,
                    "left" => LEFT,
                    "right" => RIGHT,
                    _ => return None,
                };
                (mask & flag == 0).then_some(mask | flag)
            })
        },
        "an array of distinct edge names",
    )?;
    let margins = table.strict(
        "margins",
        |value| {
            let mut margins = LayerMargins::default();
            for (key, value) in value.as_table()? {
                let n = integer(value, -MAX_EXTENT)? as i32;
                match key.as_str() {
                    "top" => margins.top = n,
                    "right" => margins.right = n,
                    "bottom" => margins.bottom = n,
                    "left" => margins.left = n,
                    _ => return None,
                }
            }
            Some(margins)
        },
        "a table of integer edge offsets",
    )?;
    Ok(PluginLayerConfigPatch {
        layer: table.strict(
            "layer",
            |v| v.clone().try_into().ok(),
            "background, bottom, top, or overlay",
        )?,
        anchors,
        width: table.strict(
            "width",
            |v| integer(v, 0).map(|n| n as u32),
            "an integer in [0, 65536]",
        )?,
        height: table.strict(
            "height",
            |v| integer(v, 0).map(|n| n as u32),
            "an integer in [0, 65536]",
        )?,
        margins,
        exclusive_zone: table.strict(
            "exclusive_zone",
            |v| {
                if v.as_str() == Some("auto") {
                    Some(None)
                } else {
                    integer(v, -1).map(|n| Some(n as i32))
                }
            },
            "auto or an integer in [-1, 65536]",
        )?,
        keyboard: table.strict(
            "keyboard",
            |v| v.clone().try_into().ok(),
            "none, on_demand, or exclusive",
        )?,
        click_through: table.strict("click_through", Value::as_bool, "a bool")?,
        output: table.strict(
            "output",
            |v| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            "a non-empty string",
        )?,
    })
}
