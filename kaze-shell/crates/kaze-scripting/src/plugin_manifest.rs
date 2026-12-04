use crate::{
    plugin_api::*,
    plugin_id::{is_valid_plugin_id, is_valid_plugin_id_segment},
    plugin_layer_config::{parse_layer_patch, PluginLayerConfig},
    plugin_manifest_table::{finite_number, ManifestTable},
    plugin_panel_shell::{
        inject_standard_panel_shell_settings, PluginPanelShellConfig, PANEL_FOCUS_MODES,
        PANEL_LAYERS, PANEL_POSITIONS,
    },
    plugin_source_paths::valid_relative_file,
};
use kaze_config::{
    config_types::parse_key_chord_spec,
    widget_setting_value::{WidgetSettingValue as Setting, WidgetSettings},
};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use toml::{Table, Value};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ManifestFieldType {
    Bool,
    Int,
    Double,
    #[default]
    String,
    StringList,
    StringMap,
    File,
    Folder,
    Glyph,
    Select,
    Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestSelectOption {
    pub value: String,
    pub label_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestVisibility {
    pub key: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ManifestField {
    pub key: String,
    pub label_key: String,
    pub description_key: String,
    pub kind: ManifestFieldType,
    pub default: Setting,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub options: Vec<ManifestSelectOption>,
    pub extensions: Vec<String>,
    pub advanced: bool,
    pub secret: bool,
    pub visible_when: Option<ManifestVisibility>,
}

impl Default for ManifestField {
    fn default() -> Self {
        Self {
            key: String::new(),
            label_key: String::new(),
            description_key: String::new(),
            kind: ManifestFieldType::String,
            default: Setting::String(String::new()),
            min: None,
            max: None,
            step: 1.0,
            options: Vec::new(),
            extensions: Vec::new(),
            advanced: false,
            secret: false,
            visible_when: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PluginEntryKind {
    #[default]
    Widget,
    Panel,
    Shortcut,
    DesktopWidget,
    LauncherProvider,
    Service,
    Layer,
}

impl PluginEntryKind {
    pub const ALL: [Self; 7] = [
        Self::Widget,
        Self::Panel,
        Self::Shortcut,
        Self::DesktopWidget,
        Self::LauncherProvider,
        Self::Service,
        Self::Layer,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Widget => "widget",
            Self::Panel => "panel",
            Self::Shortcut => "shortcut",
            Self::DesktopWidget => "desktop_widget",
            Self::LauncherProvider => "launcher_provider",
            Self::Service => "service",
            Self::Layer => "layer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PanelExtent {
    #[default]
    Default,
    Pixels(f64),
    Fill,
    Content {
        max: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelManifest {
    pub width: PanelExtent,
    pub height: PanelExtent,
    pub shell: PluginPanelShellConfig,
    pub dismiss_on_outside_click: bool,
    pub keyboard_focus: String,
    pub persistent: bool,
    pub capture_keys: Vec<String>,
}

impl Default for PanelManifest {
    fn default() -> Self {
        Self {
            width: PanelExtent::Default,
            height: PanelExtent::Default,
            shell: PluginPanelShellConfig::default(),
            dismiss_on_outside_click: true,
            keyboard_focus: "on_demand".into(),
            persistent: false,
            capture_keys: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManifestLauncherCategory {
    pub label: String,
    pub glyph: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherManifest {
    pub prefix: String,
    pub glyph: String,
    pub include_in_global_search: bool,
    pub debounce_ms: u32,
    pub categories: Vec<ManifestLauncherCategory>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginEntry {
    pub kind: PluginEntryKind,
    pub id: String,
    pub entry: PathBuf,
    pub settings: Vec<ManifestField>,
    pub widget_actions: Vec<(String, String)>,
    pub widget_hover_highlight: bool,
    pub launcher: LauncherManifest,
    pub panel: PanelManifest,
    pub layer: PluginLayerConfig,
    pub layer_visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub plugin_api_version: u32,
    pub author: String,
    pub license: String,
    pub deprecated: bool,
    pub tags: Vec<String>,
    pub dependencies: Vec<String>,
    pub icon: String,
    pub description: String,
    pub entries: Vec<PluginEntry>,
    pub settings: Vec<ManifestField>,
}

impl PluginManifest {
    pub fn find_entry(&self, id: &str) -> Option<&PluginEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn seed_settings(
        &self,
        entry: &PluginEntry,
        plugin: &WidgetSettings,
        instance: &WidgetSettings,
    ) -> WidgetSettings {
        let mut seeded = seed_entry_settings(entry, instance);
        for field in &self.settings {
            seeded
                .entry(field.key.clone())
                .or_insert_with(|| plugin.get(&field.key).unwrap_or(&field.default).clone());
        }
        seeded
    }
}

pub fn seed_entry_settings(entry: &PluginEntry, overrides: &WidgetSettings) -> WidgetSettings {
    entry
        .settings
        .iter()
        .map(|field| {
            (
                field.key.clone(),
                overrides.get(&field.key).unwrap_or(&field.default).clone(),
            )
        })
        .collect()
}

pub fn settings_equal(a: &WidgetSettings, b: &WidgetSettings) -> bool {
    a.len() == b.len()
        && a.iter().all(|(key, a)| {
            b.get(key).is_some_and(|b| {
                a == b || matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x == y)
            })
        })
}

pub fn is_valid_plugin_version(version: &str) -> bool {
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|p| {
            !p.is_empty()
                && (p.len() == 1 || !p.starts_with('0'))
                && p.bytes().all(|b| b.is_ascii_digit())
        })
    }) && parts.next().is_none()
}

pub fn parse_plugin_manifest(path: &Path) -> Result<PluginManifest, String> {
    let text = super::plugin_source_paths::read_bounded_text(path, 1024 * 1024)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    parse_manifest(&text)
        .map(|(manifest, _)| manifest)
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse_manifest(text: &str) -> Result<(PluginManifest, Vec<String>), String> {
    let raw = text.parse::<Table>().map_err(|e| e.to_string())?;
    let problems = RefCell::default();
    let root = ManifestTable::new(&raw, "", &problems);
    let id = root.string("id", "");
    if id.is_empty() {
        return Err("missing mandatory key 'id'".into());
    }
    if !is_valid_plugin_id(&id) {
        return Err("id must be author/plugin".into());
    }
    let name = root.string("name", "");
    if name.is_empty() {
        return Err("name must be a non-empty string".into());
    }
    let version = root.string("version", "");
    if !is_valid_plugin_version(&version) {
        return Err("invalid 'version' (expected MAJOR.MINOR.PATCH)".into());
    }
    let api = root
        .get("plugin_api")
        .and_then(Value::as_integer)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
        .ok_or("plugin_api must be a positive integer")?;
    let mut entries = Vec::new();
    let mut ids = BTreeSet::new();
    for kind in PluginEntryKind::ALL {
        let key = kind.as_str();
        for (index, value) in root
            .typed(key, Value::as_array, "an array of tables")
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(raw) = value.as_table() else {
                root.problem(format_args!("{key} #{} must be a table", index + 1));
                continue;
            };
            let entry = root.child(raw, format_args!("{key} #{}", index + 1));
            if let Some(entry) = parse_entry(&entry, kind, api)? {
                if !ids.insert(entry.id.clone()) {
                    return Err(format!("duplicate entry id '{}'", entry.id));
                }
                entries.push(entry);
            }
        }
    }
    let manifest = PluginManifest {
        id,
        name,
        version,
        plugin_api_version: api,
        entries,
        author: root.string("author", ""),
        license: root.string("license", "MIT"),
        deprecated: root.boolean("deprecated", false),
        tags: root.strings("tags"),
        dependencies: root.strings("dependencies"),
        icon: root.string("icon", ""),
        description: root.string("description", ""),
        settings: parse_settings(&root, api)?,
    };
    root.report_unknown_keys();
    Ok((manifest, problems.into_inner()))
}

fn parse_settings(owner: &ManifestTable<'_>, api: u32) -> Result<Vec<ManifestField>, String> {
    let mut fields: Vec<ManifestField> = Vec::new();
    for (index, raw) in owner
        .typed("setting", Value::as_array, "an array of tables")
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(raw) = raw.as_table() else {
            owner.problem(format_args!("setting #{} must be a table", index + 1));
            continue;
        };
        let table = owner.child(raw, format_args!("setting #{}", index + 1));
        let key = table.string("key", "");
        if key.is_empty() {
            table.problem("key must be a non-empty string");
            continue;
        }
        if fields.iter().any(|field| field.key == key) {
            table.problem(format_args!("duplicate setting key '{key}'"));
        }
        fields.push(parse_field(&table, key, api)?);
        table.report_unknown_keys();
    }
    Ok(fields)
}

fn parse_field(table: &ManifestTable<'_>, key: String, api: u32) -> Result<ManifestField, String> {
    use ManifestFieldType as Kind;
    let type_name = table.string("type", "string");
    let canonical = match type_name.as_str() {
        "boolean" => "bool",
        "integer" => "int",
        "number" | "float" => "double",
        "enum" => "select",
        other => other,
    };
    if canonical != type_name {
        table.problem(format_args!(
            "type '{type_name}' is an alias; use '{canonical}'"
        ));
    }
    let kind = match canonical {
        "bool" => Kind::Bool,
        "int" => Kind::Int,
        "double" => Kind::Double,
        "string_list" => Kind::StringList,
        "string_map" => Kind::StringMap,
        "file" => Kind::File,
        "folder" => Kind::Folder,
        "glyph" => Kind::Glyph,
        "select" => Kind::Select,
        "color" => Kind::Color,
        "string" => Kind::String,
        other => {
            table.problem(format_args!("unknown type '{other}'"));
            Kind::String
        }
    };
    if kind == Kind::StringMap && api < STRING_MAP_SETTING_PLUGIN_API_VERSION {
        return Err(format!(
            "setting '{key}' type 'string_map' requires plugin_api >= 6"
        ));
    }
    table.require_api("secret", api, SECRET_SETTING_PLUGIN_API_VERSION)?;
    let secret = table.boolean("secret", false);
    if secret && !matches!(kind, Kind::String | Kind::StringList | Kind::StringMap) {
        return Err(table.error("secret requires string, string_list, or string_map"));
    }
    for legacy in ["label", "description"] {
        if table.get(legacy).is_some() {
            return Err(format!("setting '{key}' uses '{legacy}'; use '{legacy}_key' that points to translation key instead"));
        }
    }
    let label_key = table.string("label_key", "");
    if label_key.is_empty() {
        return Err(format!("setting '{key}' is missing 'label_key'"));
    }
    let node = table.get("default");
    if node.is_none() && !matches!(kind, Kind::File | Kind::Folder) {
        table.problem("default is required");
    }
    let default = match kind {
        Kind::Bool => Setting::Bool(table.boolean("default", false)),
        Kind::Int => Setting::Integer(
            node.and_then(Value::as_integer)
                .ok_or_else(|| format!("setting '{key}' int default must be an integer"))?,
        ),
        Kind::Double => Setting::Float(
            node.and_then(finite_number)
                .ok_or_else(|| format!("setting '{key}' double default must be a finite number"))?,
        ),
        Kind::StringList => Setting::Strings(table.strings("default")),
        Kind::StringMap => Setting::StringMap(match node {
            None => Default::default(),
            Some(value) => value
                .as_table()
                .ok_or_else(|| format!("setting '{key}' string_map default must be a table"))?
                .iter()
                .map(|(k, v)| {
                    v.as_str()
                        .map(|value| (k.clone(), value.to_owned()))
                        .ok_or_else(|| {
                            format!("setting '{key}' string_map default values must be strings")
                        })
                })
                .collect::<Result<_, String>>()?,
        }),
        _ => {
            let value = table.string("default", "");
            if value.is_empty() && matches!(kind, Kind::Glyph | Kind::Color) {
                table.problem("default must not be empty");
            }
            Setting::String(value)
        }
    };
    let numeric = |bound: &str| {
        let Some(value) = table.get(bound) else {
            return Ok(None);
        };
        if !matches!(kind, Kind::Int | Kind::Double) {
            return Err(format!(
                "setting '{key}' {bound} is only valid for int or double"
            ));
        }
        let number = match kind {
            Kind::Int => value
                .as_integer()
                .map(|number| number as f64)
                .ok_or_else(|| format!("setting '{key}' {bound} must be an integer"))?,
            Kind::Double => finite_number(value)
                .ok_or_else(|| format!("setting '{key}' {bound} must be a finite number"))?,
            _ => {
                return Err(format!(
                    "setting '{key}' {bound} is only valid for int or double"
                ))
            }
        };
        Ok(Some(number))
    };
    let min = numeric("min")?;
    let max = numeric("max")?;
    let step = numeric("step")?.unwrap_or(1.0);
    if step <= 0.0
        || default
            .as_f64()
            .is_some_and(|n| min.is_some_and(|m| n < m) || max.is_some_and(|m| n > m))
    {
        return Err(if step <= 0.0 {
            format!("setting '{key}' step must be greater than zero")
        } else if default.as_f64().is_some_and(|n| min.is_some_and(|m| n < m)) {
            format!("setting '{key}' default must be greater than or equal to min")
        } else {
            format!("setting '{key}' default must be less than or equal to max")
        });
    }
    let mut options = Vec::new();
    if let Some(raw) = table.typed("options", Value::as_array, "an array of tables") {
        if kind != Kind::Select {
            table.problem("options is only valid for select settings");
        }
        for (i, value) in raw.iter().enumerate() {
            let raw = value
                .as_table()
                .ok_or_else(|| table.error("option must be a table"))?;
            let option = table.child(raw, format_args!("option #{}", i + 1));
            let value = option.string("value", "");
            let label_key = option.string("label_key", "");
            if value.is_empty() || label_key.is_empty() || option.get("label").is_some() {
                return Err(option.error("option requires value and label_key, not label"));
            }
            option.report_unknown_keys();
            options.push(ManifestSelectOption { value, label_key });
        }
    }
    if kind == Kind::Select {
        if options.is_empty() {
            table.problem("select settings require options");
        } else if default
            .as_str()
            .is_some_and(|value| !options.iter().any(|opt| opt.value == value))
        {
            table.problem("default is not one of the option values");
        }
    }
    let extensions = table.strings("extensions");
    if kind != Kind::File && table.get("extensions").is_some() {
        table.problem("extensions is only valid for file settings");
    }
    let visible_when = table
        .typed("visible_when", Value::as_table, "a table")
        .and_then(|raw| {
            let visible = table.child(raw, "visible_when");
            let key = visible.string("key", "");
            let values: Vec<_> = visible
                .typed("values", Value::as_array, "an array")
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .or_else(|| v.as_bool().map(|b| b.to_string()))
                        .or_else(|| {
                            visible.problem("values must contain only strings or bools");
                            None
                        })
                })
                .collect();
            visible.report_unknown_keys();
            if key.is_empty() || values.is_empty() {
                visible.problem("key and values must be non-empty");
                None
            } else {
                Some(ManifestVisibility { key, values })
            }
        });
    Ok(ManifestField {
        key,
        label_key,
        description_key: table.string("description_key", ""),
        kind,
        default,
        min,
        max,
        step,
        options,
        extensions,
        advanced: table.boolean("advanced", false),
        secret,
        visible_when,
    })
}

fn parse_entry(
    table: &ManifestTable<'_>,
    kind: PluginEntryKind,
    api: u32,
) -> Result<Option<PluginEntry>, String> {
    let id = table.string("id", "");
    if !is_valid_plugin_id_segment(&id) {
        table.problem("invalid entry id");
        return Ok(None);
    }
    let entry = table.string("entry", "");
    if !valid_relative_file(&entry) || !entry.ends_with(".luau") {
        table.problem("entry must name a relative .luau file");
    }
    if !matches!(
        kind,
        PluginEntryKind::Panel | PluginEntryKind::Widget | PluginEntryKind::DesktopWidget
    ) && table.get("setting").is_some_and(Value::is_array)
    {
        return Err(table.error("use plugin-level settings for singleton entries"));
    }
    let mut entry = PluginEntry {
        kind,
        id,
        entry: entry.into(),
        settings: parse_settings(table, api)?,
        widget_actions: Vec::new(),
        widget_hover_highlight: true,
        launcher: LauncherManifest::default(),
        panel: PanelManifest::default(),
        layer: PluginLayerConfig::default(),
        layer_visible: false,
    };
    match kind {
        PluginEntryKind::Panel => {
            entry.panel = parse_panel(table, api)?;
            inject_standard_panel_shell_settings(&mut entry);
        }
        PluginEntryKind::Widget => {
            table.require_api("actions", api, WIDGET_GESTURE_ACTIONS_PLUGIN_API_VERSION)?;
            table.require_api(
                "hover_highlight",
                api,
                WIDGET_HOVER_HIGHLIGHT_PLUGIN_API_VERSION,
            )?;
            for (key, action) in table
                .strict("actions", Value::as_table, "a table")?
                .into_iter()
                .flatten()
            {
                entry.widget_actions.push((
                    key.clone(),
                    action
                        .as_str()
                        .ok_or_else(|| table.error(format_args!("actions.{key} must be a string")))?
                        .to_owned(),
                ));
            }
            entry.widget_hover_highlight = table
                .strict("hover_highlight", Value::as_bool, "a bool")?
                .unwrap_or(true);
        }
        PluginEntryKind::Layer => {
            if api < LAYER_ENTRY_PLUGIN_API_VERSION {
                return Err(table.error("layer entries require plugin_api >= 36"));
            }
            entry.layer.apply(parse_layer_patch(table)?);
            entry.layer_visible = table
                .strict("visible", Value::as_bool, "a bool")?
                .unwrap_or(false);
        }
        PluginEntryKind::LauncherProvider => {
            entry.launcher.prefix = table.string("prefix", "");
            entry.launcher.glyph = table.string("glyph", "");
            entry.launcher.include_in_global_search =
                table.boolean("include_in_global_search", false);
            entry.launcher.debounce_ms = table
                .typed(
                    "debounce_ms",
                    |v| u32::try_from(v.as_integer()?).ok(),
                    "a non-negative integer",
                )
                .unwrap_or_default();
            for (i, category) in table
                .typed("category", Value::as_array, "an array of tables")
                .into_iter()
                .flatten()
                .enumerate()
            {
                let Some(raw) = category.as_table() else {
                    table.problem("category must be a table");
                    continue;
                };
                let category = table.child(raw, format_args!("category #{}", i + 1));
                let label = category.string("label", "");
                let glyph = category.string("glyph", "");
                category.report_unknown_keys();
                if label.is_empty() {
                    category.problem("label must not be empty");
                } else {
                    entry
                        .launcher
                        .categories
                        .push(ManifestLauncherCategory { label, glyph });
                }
            }
        }
        _ => {}
    }
    table.report_unknown_keys();
    Ok(Some(entry))
}

fn parse_panel(table: &ManifestTable<'_>, api: u32) -> Result<PanelManifest, String> {
    for (key, min) in [
        ("layer", PANEL_LAYER_PLUGIN_API_VERSION),
        (
            "dismiss_on_outside_click",
            PANEL_DISMISS_ON_OUTSIDE_CLICK_PLUGIN_API_VERSION,
        ),
        ("keyboard_focus", PANEL_KEYBOARD_FOCUS_PLUGIN_API_VERSION),
        ("persistent", PERSISTENT_PANEL_PLUGIN_API_VERSION),
        ("capture_keys", PANEL_CAPTURE_KEYS_PLUGIN_API_VERSION),
    ] {
        table.require_api(key, api, min)?;
    }
    let positive = |v: &Value| finite_number(v).filter(|n| *n > 0.0);
    let extent = |key| {
        table
            .strict(
                key,
                |v| {
                    if v.as_str() == Some("fill") {
                        Some(PanelExtent::Fill)
                    } else {
                        positive(v).map(PanelExtent::Pixels)
                    }
                },
                "fill or a positive number",
            )
            .map(Option::unwrap_or_default)
    };
    let width = extent("width")?;
    let max = table.strict("max_height", positive, "a positive number")?;
    let height = if table.get("height").and_then(Value::as_str) == Some("content") {
        table.require_api("height", api, PANEL_CONTENT_HEIGHT_PLUGIN_API_VERSION)?;
        PanelExtent::Content {
            max: max.ok_or_else(|| table.error("content height requires max_height"))?,
        }
    } else {
        if max.is_some() {
            return Err(table.error("max_height requires content height"));
        }
        extent("height")?
    };
    let placement = table.string("placement", "floating");
    if !matches!(placement.as_str(), "floating" | "attached") {
        table.problem("invalid placement");
    }
    if (width == PanelExtent::Fill || height == PanelExtent::Fill) && placement != "floating" {
        return Err(table.error("fill requires floating placement"));
    }
    let position = table.string("position", "auto");
    if !PANEL_POSITIONS.contains(&position.as_str()) {
        table.problem("invalid position");
    }
    let layer = table.strict(
        "layer",
        |v| v.as_str().filter(|v| PANEL_LAYERS.contains(v)),
        "follow, top, or overlay",
    )?;
    if layer == Some("follow") {
        table.require_api("layer", api, PANEL_LAYER_FOLLOW_PLUGIN_API_VERSION)?;
    }
    let dismiss_on_outside_click = table
        .strict("dismiss_on_outside_click", Value::as_bool, "a bool")?
        .unwrap_or(true);
    let keyboard_focus = table
        .strict(
            "keyboard_focus",
            |v| v.as_str().filter(|s| PANEL_FOCUS_MODES.contains(s)),
            "on_demand, exclusive, or none",
        )?
        .unwrap_or("on_demand")
        .to_owned();
    let persistent = table
        .strict("persistent", Value::as_bool, "a bool")?
        .unwrap_or(false);
    if dismiss_on_outside_click && (persistent || keyboard_focus == "none") {
        return Err(table.error("persistent or unfocused panels cannot dismiss on outside click"));
    }
    if persistent
        && (keyboard_focus == "exclusive"
            || placement == "attached"
            || matches!(height, PanelExtent::Content { .. }))
    {
        return Err(table.error("persistent panels require floating placement, non-exclusive focus, and fixed or fill height"));
    }
    let capture_keys = table.strict("capture_keys", Value::as_array, "an array")?;
    if capture_keys.is_some() && keyboard_focus == "none" {
        return Err(table.error("capture_keys requires keyboard focus"));
    }
    let capture_keys = capture_keys
        .into_iter()
        .flatten()
        .map(|v| {
            let chord = v
                .as_str()
                .ok_or_else(|| table.error("capture_keys must contain only strings"))?;
            parse_key_chord_spec(chord)
                .map_err(|e| table.error(format_args!("invalid chord '{chord}': {e:?}")))?;
            Ok::<_, String>(chord.to_owned())
        })
        .collect::<Result<_, _>>()?;
    Ok(PanelManifest {
        width,
        height,
        shell: PluginPanelShellConfig {
            placement,
            position,
            layer: layer.unwrap_or("follow").to_owned(),
            open_near_click: table.boolean("open_near_click", false),
        },
        dismiss_on_outside_click,
        keyboard_focus,
        persistent,
        capture_keys,
    })
}
