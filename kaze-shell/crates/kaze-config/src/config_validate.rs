use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::config_merge::{deep_merge, expand_config_path, merge_sources, MergeResult};
use crate::config_migrations::{
    apply_pending_config_migrations, normalize_legacy_config, normalize_with_sidecar_times,
    sidecar_sets_times, stored_config_version, LegacyConfigIssues, CONFIG_VERSION_KEY,
};
use crate::config_origins::{load_config, ConfigOriginIndex};
use crate::config_types::is_valid_plugin_source_name;
use crate::schema::{self, Diagnostics, Range, WidgetSettingField, WidgetSettingType};
use crate::widget_config::builtin_widget_type;

pub fn validate_config_sources(
    config_dir: &Path,
    system_dirs: &[PathBuf],
    settings_path: &Path,
) -> Diagnostics {
    let mut include_diag = Diagnostics::default();
    let MergeResult {
        mut merged,
        mut origins,
        first_error,
        ..
    } = merge_sources(config_dir, system_dirs, Some(&mut include_diag));
    let mut diag = Diagnostics::default();
    if let Some((origin, message)) = first_error {
        diag.fatal_at(origin, "syntax", message, "config.syntax");
    }
    let mut has_sidecar_times = false;
    if !settings_path.as_os_str().is_empty() && !matches!(settings_path.try_exists(), Ok(false)) {
        match load_config(settings_path) {
            Ok(parsed) => {
                let mut sidecar = parsed.table;
                origins.extend(parsed.origins);
                if let Some(version) = stored_config_version(&sidecar, &mut diag) {
                    apply_pending_config_migrations(&mut sidecar, &merged, version, &mut diag);
                }
                has_sidecar_times = sidecar_sets_times(Some(&sidecar));
                deep_merge(&mut merged, sidecar);
            }
            Err((origin, message)) => diag.fatal_at(origin, "syntax", message, "config.syntax"),
        }
    }
    merged.remove(CONFIG_VERSION_KEY);
    let mut issues = LegacyConfigIssues::new();
    normalize_with_sidecar_times(&mut merged, &mut issues, has_sidecar_times);
    append_legacy(&mut diag, issues);
    diag.entries.append(&mut include_diag.entries);
    append_validation(&merged, &mut diag);
    origins.annotate(&mut diag);
    diag
}

pub fn validate_config_file(path: &Path) -> Diagnostics {
    let mut diag = Diagnostics::default();
    match load_config(path) {
        Ok(parsed) => {
            let mut table = parsed.table;
            let mut issues = LegacyConfigIssues::new();
            normalize_legacy_config(&mut table, &mut issues, None);
            append_legacy(&mut diag, issues);
            append_validation(&table, &mut diag);
            parsed.origins.annotate(&mut diag);
        }
        Err((origin, message)) => diag.fatal_at(origin, "syntax", message, "config.syntax"),
    }
    diag
}

pub fn validate_merged_config(merged: &Table, origins: &ConfigOriginIndex) -> Diagnostics {
    let mut diag = Diagnostics::default();
    append_validation(merged, &mut diag);
    origins.annotate(&mut diag);
    diag
}

fn append_legacy(diag: &mut Diagnostics, issues: LegacyConfigIssues) {
    for issue in issues {
        diag.warn(issue.path, issue.message);
    }
}

fn append_validation(root: &Table, diag: &mut Diagnostics) {
    diag.entries.extend(schema::validate(root).entries);
    validate_launcher_providers(root, diag);
    let mut catalog = ValidationCatalog::new(root);
    validate_bar_widgets(root, &mut catalog, diag);
    validate_plugin_settings(root, &mut catalog, diag);
    validate_placed_widgets(root, "desktop_widgets", "desktop", &mut catalog, diag);
    validate_placed_widgets(root, "lockscreen_widgets", "lockscreen", &mut catalog, diag);
}

fn table<'a>(parent: &'a Table, key: &str) -> Option<&'a Table> {
    parent.get(key).and_then(Value::as_table)
}

fn text<'a>(parent: &'a Table, key: &str) -> Option<&'a str> {
    parent.get(key).and_then(Value::as_str)
}

fn entries(array: Option<&Value>) -> impl Iterator<Item = &Table> {
    array
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
}

fn enabled_plugins(section: Option<&Table>) -> impl Iterator<Item = &str> {
    section
        .and_then(|plugins| plugins.get("enabled"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn validate_launcher_providers(root: &Table, diag: &mut Diagnostics) {
    let Some(launcher) = table(root, "shell").and_then(|shell| table(shell, "launcher")) else {
        return;
    };
    if text(launcher, "provider_prefix") == Some("") {
        diag.warn(
            "shell.launcher.provider_prefix",
            "is empty, falling back to '/'",
        );
    }
    let Some(providers) = table(launcher, "providers") else {
        return;
    };
    let mut prefixes = BTreeMap::new();
    for (name, value) in providers {
        let Some(provider) = value.as_table() else {
            continue;
        };
        let canonical = name.to_ascii_lowercase();
        match canonical.as_str() {
            "applications" => {
                diag.warn(
                    "shell.launcher.providers.applications",
                    "custom settings are not allowed (Applications is always global)",
                );
                continue;
            }
            "calculator" | "emoji" | "panels" | "session" | "wallpaper" | "windows" => {}
            _ => {
                let Some((plugin, _)) = plugin_entry_id(&canonical) else {
                    diag.warn(
                        format!("shell.launcher.providers.{canonical}"),
                        "provider is nonexistent",
                    );
                    continue;
                };
                if !enabled_plugins(table(root, "plugins"))
                    .any(|id| id.eq_ignore_ascii_case(plugin))
                {
                    diag.warn(
                        format!("shell.launcher.providers.{canonical}"),
                        format!("plugin '{plugin}' is not enabled"),
                    );
                    continue;
                }
            }
        }
        if let Some(prefix) = text(provider, "prefix").filter(|prefix| !prefix.is_empty()) {
            match prefixes.entry(prefix) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(name);
                }
                std::collections::btree_map::Entry::Occupied(entry) => diag.warn(
                    format!("shell.launcher.providers.{name}.prefix"),
                    format!(
                        "duplicates the prefix of '{}'; only one provider will be reachable by it",
                        entry.get()
                    ),
                ),
            }
        }
    }
}

fn valid_plugin_id(id: &str) -> bool {
    id.split_once('/').is_some_and(|(author, plugin)| {
        is_valid_plugin_source_name(author) && is_valid_plugin_source_name(plugin)
    })
}

fn plugin_entry_id(id: &str) -> Option<(&str, &str)> {
    let (plugin, entry) = id.split_once(':')?;
    (valid_plugin_id(plugin) && is_valid_plugin_source_name(entry)).then_some((plugin, entry))
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum EntryKind {
    Bar,
    Desktop,
    Panel,
    Other,
}

struct PluginEntry {
    kind: EntryKind,
    settings: Vec<WidgetSettingField>,
}

struct PluginManifest {
    settings: Vec<WidgetSettingField>,
    entries: BTreeMap<String, PluginEntry>,
}

struct ValidationCatalog<'a> {
    plugins: Option<&'a Table>,
    manifests: Option<BTreeMap<String, PluginManifest>>,
}

impl<'a> ValidationCatalog<'a> {
    fn new(root: &'a Table) -> Self {
        Self {
            plugins: table(root, "plugins"),
            manifests: None,
        }
    }

    fn manifest(&mut self, id: &str) -> Option<&PluginManifest> {
        let plugins = self.plugins;
        self.manifests
            .get_or_insert_with(|| load_manifests(plugins))
            .get(id)
    }

    fn entry(&mut self, id: &str, kind: EntryKind) -> Option<&PluginEntry> {
        let (plugin, id) = plugin_entry_id(id)?;
        self.manifest(plugin)?
            .entries
            .get(id)
            .filter(|entry| entry.kind == kind)
    }
}

fn app_directory(override_var: &str, xdg_var: &str, home_suffix: &str) -> Option<PathBuf> {
    let value = |name: &str| env::var_os(name).filter(|value| !value.is_empty());
    value(override_var)
        .or_else(|| value(xdg_var))
        .map(PathBuf::from)
        .or_else(|| value("HOME").map(|home| PathBuf::from(home).join(home_suffix)))
        .map(|path| path.join("kaze-shell"))
}

fn load_manifests(plugins: Option<&Table>) -> BTreeMap<String, PluginManifest> {
    let enabled: HashSet<_> = enabled_plugins(plugins)
        .filter(|id| valid_plugin_id(id))
        .collect();
    if enabled.is_empty() {
        return BTreeMap::new();
    }
    let state = app_directory("KAZE_SHELL_STATE_HOME", "XDG_STATE_HOME", ".local/state")
        .map(|path| path.join("plugins/materialized"));
    let mut manifests = BTreeMap::new();
    if let Some(sources) = plugins
        .and_then(|plugins| plugins.get("source"))
        .and_then(Value::as_array)
    {
        let mut seen = HashSet::new();
        for source in sources.iter().filter_map(Value::as_table) {
            let Some(name) = text(source, "name").filter(|name| is_valid_plugin_source_name(name))
            else {
                continue;
            };
            if !seen.insert(name) || source.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let dir = if text(source, "kind").is_some_and(|kind| kind.eq_ignore_ascii_case("path"))
            {
                text(source, "location")
                    .filter(|path| !path.is_empty())
                    .map(expand_config_path)
            } else {
                state.as_ref().map(|path| path.join(name))
            };
            if let Some(dir) = dir.filter(|dir| !dir.as_os_str().is_empty()) {
                scan_source(&dir, &enabled, &mut manifests);
            }
        }
    } else if let Some(state) = &state {
        for name in ["official", "community"] {
            scan_source(&state.join(name), &enabled, &mut manifests);
        }
    }
    if let Some(data) = app_directory("KAZE_SHELL_DATA_HOME", "XDG_DATA_HOME", ".local/share") {
        scan_source(&data.join("plugins"), &enabled, &mut manifests);
    }
    manifests
}

fn scan_source(
    root: &Path,
    enabled: &HashSet<&str>,
    manifests: &mut BTreeMap<String, PluginManifest>,
) {
    let Ok(dirs) = fs::read_dir(root) else { return };
    let mut paths: Vec<_> = dirs
        .filter_map(Result::ok)
        .map(|dir| dir.path())
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.join("plugin.toml"))
        .filter(|file| file.is_file())
        .collect();
    paths.sort_unstable();
    for path in paths {
        let Ok(source) = fs::read_to_string(path) else {
            continue;
        };
        let Ok(mut root) = source.parse::<Table>() else {
            continue;
        };
        if let Some(Value::String(id)) = root.remove("id") {
            if enabled.contains(id.as_str()) {
                if let Some(manifest) = manifest_settings(&root) {
                    manifests.insert(id, manifest);
                }
            }
        }
    }
}

fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|part| {
            !part.is_empty()
                && (part.len() == 1 || !part.starts_with('0'))
                && part.bytes().all(|byte| byte.is_ascii_digit())
        })
    }) && parts.next().is_none()
}

fn manifest_settings(root: &Table) -> Option<PluginManifest> {
    let api = root.get("plugin_api")?.as_integer()?;
    if !(3..=60).contains(&api)
        || text(root, "name")?.is_empty()
        || !valid_version(text(root, "version")?)
    {
        return None;
    }
    let settings = manifest_fields(root, api)?;
    let mut manifest = PluginManifest {
        settings,
        entries: BTreeMap::new(),
    };
    for (section, kind) in [
        ("widget", EntryKind::Bar),
        ("desktop_widget", EntryKind::Desktop),
        ("panel", EntryKind::Panel),
        ("shortcut", EntryKind::Other),
        ("launcher_provider", EntryKind::Other),
        ("service", EntryKind::Other),
        ("layer", EntryKind::Other),
    ] {
        for entry in entries(root.get(section)) {
            let Some(id) = text(entry, "id").filter(|id| !id.is_empty()) else {
                continue;
            };
            if (kind == EntryKind::Other && entry.get("setting").is_some_and(Value::is_array))
                || (section == "layer" && api < 36)
            {
                return None;
            }
            let settings = manifest_fields(entry, api)?;
            if manifest
                .entries
                .insert(id.to_owned(), PluginEntry { kind, settings })
                .is_some()
            {
                return None;
            }
        }
    }
    Some(manifest)
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|value| value as f64))
        .filter(|value| value.is_finite())
}

fn manifest_fields(table: &Table, api: i64) -> Option<Vec<WidgetSettingField>> {
    use WidgetSettingType::*;
    let mut fields = Vec::new();
    for setting in entries(table.get("setting")) {
        let Some(key) = text(setting, "key").filter(|key| !key.is_empty()) else {
            continue;
        };
        if setting.contains_key("label")
            || setting.contains_key("description")
            || text(setting, "label_key")?.is_empty()
        {
            return None;
        }
        let kind = match text(setting, "type") {
            Some("bool" | "boolean") => Bool,
            Some("int" | "integer") => Int,
            Some("double" | "number" | "float") => Double,
            Some("string_list") => StringList,
            Some("string_map") if api < 6 => return None,
            Some("string_map") => StringMap,
            Some("select" | "enum") => Enum,
            Some("color") => Color,
            _ => String,
        };
        if let Some(secret) = setting.get("secret") {
            if api < 47
                || (secret.as_bool() == Some(true)
                    && !matches!(kind, String | StringList | StringMap))
            {
                return None;
            }
        }
        let default = setting.get("default");
        let read_number = |value: &Value| match kind {
            Int => value.as_integer().map(|value| value as f64),
            Double => number(value),
            _ => None,
        };
        let read_bound = |key: &str| match setting.get(key) {
            Some(value) => read_number(value).map(Some),
            None => Some(None),
        };
        let (min_value, max_value, step) =
            (read_bound("min")?, read_bound("max")?, read_bound("step")?);
        if step.is_some_and(|step| step <= 0.0) {
            return None;
        }
        if matches!(kind, Int | Double) {
            let default = read_number(default?)?;
            if min_value.is_some_and(|min| default < min)
                || max_value.is_some_and(|max| default > max)
            {
                return None;
            }
        }
        if kind == StringMap
            && default.is_some_and(|value| {
                !value
                    .as_table()
                    .is_some_and(|table| table.values().all(Value::is_str))
            })
        {
            return None;
        }
        let mut enum_values = Vec::new();
        if let Some(options) = setting.get("options").and_then(Value::as_array) {
            for option in options {
                let option = option.as_table()?;
                let value = text(option, "value").filter(|value| !value.is_empty())?;
                if option.contains_key("label") || text(option, "label_key")?.is_empty() {
                    return None;
                }
                if kind == Enum {
                    enum_values.push(value.to_owned());
                }
            }
        }
        fields.push(WidgetSettingField {
            key: key.to_owned(),
            kind,
            min_value,
            max_value,
            step,
            enum_values,
            ..WidgetSettingField::default()
        });
    }
    Some(fields)
}

#[derive(Clone, Copy)]
struct Setting {
    key: &'static str,
    kind: WidgetSettingType,
    range: Range,
    choices: &'static [&'static str],
}

use WidgetSettingType::String as Text;
use WidgetSettingType::{Bool, Color, Double, Enum, Int, OptionalDouble, StringList, StringMap};

const fn simple(key: &'static str, kind: WidgetSettingType) -> Setting {
    Setting {
        key,
        kind,
        range: Range {
            min: None,
            max: None,
            step: None,
        },
        choices: &[],
    }
}

const fn bounded(key: &'static str, kind: WidgetSettingType, min: f64, max: f64) -> Setting {
    Setting {
        range: Range::bounds(min, max),
        ..simple(key, kind)
    }
}

const fn choice(key: &'static str, choices: &'static [&'static str]) -> Setting {
    Setting {
        choices,
        ..simple(key, Enum)
    }
}

const BAR_COMMON: &[Setting] = &[
    simple("enabled", Bool),
    simple("custom_label", Text),
    simple("show_glyph", Bool),
    simple("color", Color),
    simple("icon_color", Color),
    simple("font_family", Text),
    bounded("scale", Double, 0.2, 2.5),
    bounded("font_scale", Double, 0.2, 2.5),
    choice(
        "font_weight",
        &[
            "", "100", "200", "300", "350", "380", "400", "500", "600", "700", "800", "900", "1000",
        ],
    ),
    simple("capsule", Bool),
    bounded("capsule_radius", OptionalDouble, 0.0, 80.0),
    simple("capsule_fill", Color),
    simple("capsule_border", Color),
    bounded("capsule_border_width", Double, 0.0, 8.0),
    simple("capsule_foreground", Color),
    bounded("capsule_padding", Int, 0.0, 48.0),
    bounded("capsule_opacity", Double, 0.0, 1.0),
    simple("anchor", Bool),
    simple("interactive", Bool),
    simple("show_tooltip", Bool),
    choice("scroll_repeat", &["auto", "gesture", "steps"]),
    simple("actions", StringMap),
];

const GLYPH_BUTTON: &[Setting] = &[
    simple("glyph", Text),
    simple("custom_image", Text),
    simple("custom_image_colorize", Bool),
];
const GLYPH_VALUE: &[Setting] = &[
    choice("glyph_position", &["before", "after"]),
    simple("peek", Bool),
    bounded("peek_delay_ms", Int, 0.0, 2000.0),
];
const BAR_PLUGIN: &[Setting] = &[simple("enable_scroll", Bool)];
const TITLE_SCROLL: &[&str] = &["none", "always", "on_hover"];
const SHORT_FULL: &[&str] = &["short", "full"];
const SPEED_UNITS: &[&str] = &["auto", "kb", "mb"];
const VOLUME_DEVICES: &[&str] = &["output", "input"];

const BAR_FIELDS: &[(&str, &[Setting])] = &[
    (
        "active_window",
        &[
            simple("colorize_icons", Bool),
            bounded("min_length", Int, 0.0, 800.0),
            bounded("max_length", Int, 40.0, 800.0),
            bounded("icon_size", Int, 8.0, 64.0),
            choice("title_scroll", TITLE_SCROLL),
            choice("display", &["icon_and_text", "icon_only", "text_only"]),
            simple("show_empty_label", Bool),
            simple("empty_label", Text),
            simple("invert_rotation", Bool),
        ],
    ),
    (
        "audio_visualizer",
        &[
            bounded("width", Int, 8.0, 2048.0),
            bounded("bands", Int, 2.0, 128.0),
            simple("mirrored", Bool),
            simple("reversed", Bool),
            simple("centered", Bool),
            simple("show_wave", Bool),
            simple("show_when_idle", Bool),
            simple("color_1", Color),
            simple("color_2", Color),
        ],
    ),
    (
        "battery",
        &[
            choice("display_mode", &["none", "glyph", "graphic"]),
            simple("show_label", Bool),
            choice("label_content", &["percent", "time", "rate"]),
            bounded("warning_threshold", Int, 0.0, 100.0),
            simple("hide_when_plugged", Bool),
            simple("hide_when_full", Bool),
            simple("device", Text),
            simple("warning_color", Color),
        ],
    ),
    (
        "bluetooth",
        &[
            simple("show_label", Bool),
            simple("hide_when_adapter_off", Bool),
            simple("hide_when_no_connected_device", Bool),
        ],
    ),
    (
        "brightness",
        &[
            simple("show_label", Bool),
            simple("show_when_unavailable", Bool),
        ],
    ),
    (
        "clock",
        &[
            simple("format", Text),
            simple("vertical_format", Text),
            simple("tooltip_format", Text),
            simple("timezone", Text),
        ],
    ),
    (
        "custom_button",
        &[simple("label", Text), simple("tooltip", Text)],
    ),
    (
        "keyboard_layout",
        &[
            simple("hide_when_single_layout", Bool),
            simple("show_label", Bool),
            choice("display", SHORT_FULL),
        ],
    ),
    (
        "lock_keys",
        &[
            simple("show_caps_lock", Bool),
            simple("show_num_lock", Bool),
            simple("show_scroll_lock", Bool),
            simple("hide_when_off", Bool),
            choice("display", SHORT_FULL),
        ],
    ),
    (
        "media",
        &[
            simple("album_art_only", Bool),
            simple("rotate_album_art", Bool),
            simple("circular_album_art", Bool),
            simple("hide_album_art", Bool),
            simple("hide_artist", Bool),
            simple("artist_first", Bool),
            bounded("min_length", Int, 0.0, 800.0),
            bounded("max_length", Int, 40.0, 800.0),
            bounded("art_size", Int, 8.0, 96.0),
            choice("title_scroll", TITLE_SCROLL),
            simple("show_progress", Bool),
            simple("hide_when_no_media", Bool),
            simple("hide_when_idle", Bool),
        ],
    ),
    (
        "network",
        &[
            choice("vpn_status", &["replace", "both", "hidden"]),
            simple("show_label", Bool),
            simple("show_vpn_label", Bool),
        ],
    ),
    ("notifications", &[simple("hide_when_no_unread", Bool)]),
    (
        "privacy",
        &[
            simple("hide_inactive", Bool),
            bounded("icon_spacing", Int, 0.0, 48.0),
            simple("active_color", Color),
            simple("inactive_color", Color),
        ],
    ),
    (
        "spacer",
        &[bounded("length", Int, 0.0, 400.0), simple("expand", Bool)],
    ),
    (
        "sysmon",
        &[
            choice(
                "stat",
                &[
                    "cpu_usage",
                    "cpu_temp",
                    "cpu_freq",
                    "gpu_temp",
                    "gpu_usage",
                    "gpu_vram",
                    "gpu_vram_used",
                    "ram_used",
                    "ram_pct",
                    "swap_pct",
                    "disk_used_pct",
                    "disk_used",
                    "disk_free_pct",
                    "disk_free",
                    "net_rx",
                    "net_tx",
                ],
            ),
            simple("path", Text),
            simple("interface", Text),
            choice("network_speed_unit", SPEED_UNITS),
            simple("network_speed_compact", Bool),
            bounded("network_speed_decimal_places", Int, 0.0, 3.0),
            choice("visualization", &["gauge", "graph", "none"]),
            simple("show_cpu_cores", Bool),
            simple("show_value", Bool),
            simple("label_show_units", Bool),
            bounded("label_min_width", Int, 0.0, 200.0),
            simple("highlight_color", Color),
        ],
    ),
    (
        "taskbar",
        &[
            simple("show_all_outputs", Bool),
            simple("colorize_icons", Bool),
            simple("show_active_indicator", Bool),
            simple("active_indicator_color", Color),
            bounded("active_opacity", Double, 0.1, 1.0),
            bounded("inactive_opacity", Double, 0.1, 1.0),
            bounded("icon_scale", Double, 0.1, 2.0),
            simple("prefer_symbolic_icons", Bool),
            bounded("item_spacing", Int, 0.0, 48.0),
            simple("pinned", StringList),
            bounded("pinned_opacity", Double, 0.0, 1.0),
            simple("show_window_title", Bool),
            bounded("window_title_max_width", Int, 10.0, 200.0),
            bounded("taskbar_max_width", Int, 10.0, 8192.0),
            simple("show_running", Bool),
            simple("only_active_workspace", Bool),
            simple("group_by_workspace", Bool),
            simple("hide_empty_workspaces", Bool),
            simple("hidden_workspaces", StringList),
            choice("workspace_group_content", &["icons", "count", "dots"]),
            simple("workspace_group_active_border_color", Color),
            simple("workspace_group_inactive_border_color", Color),
            simple("group_single_icon_per_app", Bool),
            simple("workspace_group_capsule", Bool),
            simple("show_workspace_label", Bool),
            choice("label_source", &["name", "id"]),
            choice(
                "workspace_label_placement",
                &["corner", "centered", "inside"],
            ),
            simple("minimal", Bool),
            simple("focused_output_only", Bool),
            simple("focused_color", Color),
            simple("occupied_color", Color),
            simple("empty_color", Color),
            simple("urgent_color", Color),
        ],
    ),
    ("text", &[simple("text", Text)]),
    (
        "tray",
        &[
            simple("hidden", StringList),
            simple("pinned", StringList),
            simple("hide_passive", Bool),
            simple("match_adjacent_spacing", Bool),
            simple("drawer", Bool),
            simple("glyph", Text),
            bounded("drawer_columns", Int, 1.0, 5.0),
            bounded("drawer_item_size", Double, 8.0, 64.0),
            simple("detached_panel", Bool),
            bounded("drawer_background_opacity", Double, 0.0, 1.0),
            simple("icon_override_blacklist", StringList),
            simple("colorize_icons", Bool),
            choice("icon_type", &["default", "desktop", "symbolic"]),
        ],
    ),
    (
        "volume",
        &[
            choice("device", VOLUME_DEVICES),
            simple("mute_glyph", Text),
            simple("effects_profile_glyphs", StringMap),
            simple("show_label", Bool),
            simple("hide_label_when_muted", Bool),
            simple("mute_color", Color),
            simple("hide_when_inactive", Bool),
        ],
    ),
    (
        "weather",
        &[
            bounded("max_length", Int, 40.0, 800.0),
            simple("show_condition", Bool),
            simple("show_temperature", Bool),
        ],
    ),
    (
        "workspaces",
        &[
            simple("hide_when_empty", Bool),
            simple("monitors", StringList),
            simple("show_labels", Bool),
            simple("separator", Text),
            choice("label_source", &["id", "name"]),
            simple("labels_only_when_occupied", Bool),
            bounded("max_label_chars", Int, 1.0, 20.0),
            simple("show_icons", Bool),
            choice("style", &["regular", "minimal", "focus_hint"]),
            bounded("pill_scale", Double, 0.1, 1.0),
            bounded("active_pill_size", Double, 0.25, 8.0),
            bounded("inactive_pill_size", Double, 0.25, 8.0),
            simple("focused_output_only", Bool),
            simple("change_color_on_hover", Bool),
            simple("focused_color", Color),
            simple("colorize_icons", Bool),
            simple("occupied_color", Color),
            simple("occupied_bg", Bool),
            simple("occupied_bg_color", Color),
            simple("empty_color", Color),
            simple("urgent_color", Color),
            simple("separator_color", Color),
        ],
    ),
];

fn bar_fields(kind: &str) -> Option<&'static [Setting]> {
    if let Some((_, fields)) = BAR_FIELDS.iter().find(|(name, _)| *name == kind) {
        return Some(fields);
    }
    matches!(
        kind,
        "caffeine"
            | "clipboard"
            | "color_picker"
            | "control-center"
            | "launcher"
            | "nightlight"
            | "power_profile"
            | "screenshot"
            | "session"
            | "settings"
            | "test"
            | "theme_mode"
            | "wallpaper"
    )
    .then_some(&[])
}

fn has_glyph_button(kind: &str) -> bool {
    matches!(
        kind,
        "clipboard"
            | "color_picker"
            | "control-center"
            | "custom_button"
            | "keyboard_layout"
            | "launcher"
            | "screenshot"
            | "session"
            | "settings"
            | "sysmon"
            | "volume"
            | "wallpaper"
    )
}

fn has_glyph_value(kind: &str) -> bool {
    matches!(
        kind,
        "battery"
            | "bluetooth"
            | "brightness"
            | "custom_button"
            | "keyboard_layout"
            | "media"
            | "network"
            | "sysmon"
            | "tray"
            | "volume"
            | "weather"
    )
}

const DESKTOP_BACKGROUND: &[Setting] = &[
    simple("background", Bool),
    simple("background_color", Color),
    bounded("background_radius", Int, 0.0, 32.0),
    bounded("background_padding", Int, 0.0, 32.0),
    bounded("background_opacity", Double, 0.0, 1.0),
];

const DESKTOP_SYSMON_STATS: &[&str] = &[
    "cpu_usage",
    "cpu_temp",
    "cpu_freq",
    "gpu_temp",
    "gpu_usage",
    "gpu_vram",
    "gpu_vram_used",
    "ram_pct",
    "swap_pct",
    "net_rx",
    "net_tx",
];
const DESKTOP_SYSMON_STATS_OPTIONAL: &[&str] = &[
    "",
    "cpu_usage",
    "cpu_temp",
    "cpu_freq",
    "gpu_temp",
    "gpu_usage",
    "gpu_vram",
    "gpu_vram_used",
    "ram_pct",
    "swap_pct",
    "net_rx",
    "net_tx",
];
const AXIS: &[&str] = &["horizontal", "vertical"];

const DESKTOP_FIELDS: &[(&str, &[Setting])] = &[
    (
        "calendar",
        &[
            simple("show_events", Bool),
            simple("show_week_numbers", Bool),
            simple("show_events_location", Bool),
            simple("font_family", Text),
        ],
    ),
    (
        "clock",
        &[
            choice("clock_style", &["digital", "analog"]),
            simple("format", Text),
            simple("center_text", Bool),
            simple("timezone", Text),
            simple("color", Color),
            simple("font_family", Text),
            simple("shadow", Bool),
            simple("circle", Bool),
            simple("show_seconds", Bool),
        ],
    ),
    (
        "audio_visualizer",
        &[
            bounded("bands", Int, 4.0, 128.0),
            simple("mirrored", Bool),
            simple("reversed", Bool),
            simple("centered", Bool),
            simple("show_wave", Bool),
            simple("show_when_idle", Bool),
            simple("color_1", Color),
            simple("color_2", Color),
        ],
    ),
    (
        "fancy_audio_visualizer",
        &[
            choice(
                "visualization_mode",
                &["bars", "wave", "rings", "bars_rings", "wave_rings", "all"],
            ),
            bounded("sensitivity", Double, 0.5, 3.0),
            bounded("rotation_speed", Double, 0.0, 2.0),
            bounded("bar_width", Double, 0.2, 1.0),
            bounded("wave_thickness", Double, 0.3, 2.0),
            bounded("ring_opacity", Double, 0.0, 1.0),
            bounded("inner_diameter", Double, 0.0, 1.0),
            bounded("bloom_intensity", Double, 0.0, 1.0),
            simple("fade_when_idle", Bool),
            simple("primary_color", Color),
            simple("secondary_color", Color),
        ],
    ),
    (
        "sticker",
        &[
            simple("image_path", Text),
            bounded("opacity", Double, 0.0, 1.0),
        ],
    ),
    (
        "weather",
        &[
            simple("color", Color),
            simple("font_family", Text),
            simple("shadow", Bool),
            simple("show_forecast", Bool),
            bounded("forecast_days", Int, 1.0, 6.0),
        ],
    ),
    (
        "media_player",
        &[
            choice("layout", AXIS),
            simple("color", Color),
            simple("font_family", Text),
            simple("shadow", Bool),
            simple("album_art_background", Bool),
            bounded("album_art_blur", Int, 0.0, 96.0),
            simple("audio_visualizer", Bool),
            simple("hide_when_no_media", Bool),
        ],
    ),
    (
        "label",
        &[
            simple("title", Text),
            simple("description", Text),
            simple("color", Color),
            bounded("opacity", Double, 0.0, 1.0),
            simple("font_family", Text),
            simple("shadow", Bool),
        ],
    ),
    (
        "button",
        &[
            simple("background", Bool),
            simple("glyph", Text),
            simple("label", Text),
            simple("command", Text),
            choice(
                "variant",
                &[
                    "default",
                    "primary",
                    "secondary",
                    "outline",
                    "ghost",
                    "destructive",
                ],
            ),
            simple("color", Color),
            simple("hover_background", Color),
            simple("font_family", Text),
        ],
    ),
    (
        "sysmon",
        &[
            choice("stat", DESKTOP_SYSMON_STATS),
            choice("stat2", DESKTOP_SYSMON_STATS_OPTIONAL),
            simple("interface", Text),
            choice("network_speed_unit", SPEED_UNITS),
            simple("network_speed_compact", Bool),
            bounded("network_speed_decimal_places", Int, 0.0, 3.0),
            choice("display", &["graph", "gauge"]),
            choice("gauge_layout", AXIS),
            simple("color", Color),
            simple("color2", Color),
            simple("highlight_color", Color),
            simple("font_family", Text),
            simple("show_label", Bool),
            bounded("label_min_width", Int, 0.0, 200.0),
            simple("shadow", Bool),
        ],
    ),
    (
        "volume",
        &[
            choice("device", VOLUME_DEVICES),
            simple("glyph", Text),
            simple("fill_color", Color),
            simple("track_color", Color),
            simple("show_device", Bool),
            bounded("scroll_step", Int, 1.0, 25.0),
            simple("font_family", Text),
            simple("shadow", Bool),
        ],
    ),
    (
        "login_box",
        &[
            choice("layout", &["compact", "regular"]),
            simple("show_session_buttons", Bool),
            simple("show_media", Bool),
            simple("show_media_controls", Bool),
            simple("show_weather", Bool),
            simple("show_login_button", Bool),
            simple("show_password_reveal", Bool),
            simple("show_unlock_hint", Bool),
            simple("show_caps_lock", Bool),
            simple("show_keyboard_layout", Bool),
            bounded("input_opacity", Double, 0.0, 1.0),
            bounded("input_radius", Int, 0.0, 32.0),
            simple("center_password_text", Bool),
        ],
    ),
];

fn desktop_fields(kind: &str) -> Option<&'static [Setting]> {
    DESKTOP_FIELDS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, fields)| *fields)
}

const PANEL_SETTINGS: &[Setting] = &[
    choice("placement", &["attached", "floating"]),
    choice(
        "position",
        &[
            "auto",
            "center",
            "top_left",
            "top_center",
            "top_right",
            "center_left",
            "center_right",
            "bottom_left",
            "bottom_center",
            "bottom_right",
        ],
    ),
    choice("layer", &["follow", "top", "overlay"]),
    simple("open_near_click", Bool),
];

#[derive(Clone, Copy)]
enum SettingRule<'a> {
    Builtin(&'static Setting),
    Manifest(&'a WidgetSettingField),
}

fn builtin_field(key: &str, groups: &[&'static [Setting]]) -> Option<SettingRule<'static>> {
    groups
        .iter()
        .flat_map(|group| group.iter())
        .find(|field| field.key == key)
        .map(SettingRule::Builtin)
}

fn manifest_field<'a>(settings: &'a [WidgetSettingField], key: &str) -> Option<SettingRule<'a>> {
    settings
        .iter()
        .find(|field| field.key == key)
        .map(SettingRule::Manifest)
}

fn gesture_error(gesture: &str, action: &str) -> Option<&'static str> {
    if !matches!(
        gesture,
        "left"
            | "right"
            | "middle"
            | "back"
            | "forward"
            | "scroll_up"
            | "scroll_down"
            | "scroll_left"
            | "scroll_right"
    ) {
        return Some("unknown gesture");
    }
    let trim = |ch: char| ch.is_ascii_whitespace();
    let action = action.trim_matches(trim);
    let (verb, args) = action.split_once(' ').map_or((action, ""), |(verb, args)| {
        (verb, args.trim_start_matches(trim))
    });
    match (verb, args.is_empty()) {
        ("", _) => Some("action is empty (use \"none\" to unbind)"),
        ("none", false) => Some("\"none\" takes no arguments"),
        ("exec", true) => Some("\"exec\" needs a command line"),
        _ => None,
    }
}

fn validate_settings<'a>(
    settings: &Table,
    path: &str,
    owner: Option<&str>,
    ignore_type: bool,
    diag: &mut Diagnostics,
    lookup: impl Fn(&str) -> Option<SettingRule<'a>>,
) {
    for (key, value) in settings {
        if ignore_type && key == "type" {
            continue;
        }
        let path = format!("{path}.{key}");
        let kind = match lookup(key) {
            Some(SettingRule::Builtin(setting)) => {
                schema::validate_widget_shape(
                    value,
                    setting.kind,
                    setting.range,
                    |value| setting.choices.contains(&value),
                    &path,
                    owner,
                    diag,
                );
                setting.kind
            }
            Some(SettingRule::Manifest(setting)) => {
                schema::validate_widget_value(value, setting, &path, owner, diag);
                setting.kind
            }
            None => {
                diag.warn(path, "unknown setting");
                continue;
            }
        };
        if key == "actions" && kind == WidgetSettingType::StringMap {
            if let Some(actions) = value.as_table() {
                for (gesture, action) in actions {
                    let Some(message) = action
                        .as_str()
                        .and_then(|action| gesture_error(gesture, action))
                    else {
                        continue;
                    };
                    let path = format!("{path}.{gesture}");
                    match owner {
                        Some(owner) => diag.component_error(path, owner, message),
                        None => diag.error(path, message),
                    }
                }
            }
        }
    }
}

fn validate_bar_widgets(root: &Table, catalog: &mut ValidationCatalog<'_>, diag: &mut Diagnostics) {
    let Some(widgets) = table(root, "widget") else {
        return;
    };
    for (name, data) in widgets {
        let Some(settings) = data.as_table() else {
            continue;
        };
        let kind = text(settings, "type").unwrap_or_else(|| builtin_widget_type(name));
        let path = format!("widget.{name}");
        if let Some(entry) = catalog.entry(kind, EntryKind::Bar) {
            validate_settings(settings, &path, Some(&path), true, diag, |key| {
                manifest_field(&entry.settings, key)
                    .or_else(|| builtin_field(key, &[BAR_PLUGIN, BAR_COMMON]))
            });
        } else if let Some(fields) = bar_fields(kind) {
            let glyph_button = if has_glyph_button(kind) {
                GLYPH_BUTTON
            } else {
                &[]
            };
            let glyph_value = if has_glyph_value(kind) {
                GLYPH_VALUE
            } else {
                &[]
            };
            validate_settings(settings, &path, Some(&path), true, diag, |key| {
                builtin_field(key, &[fields, glyph_button, glyph_value, BAR_COMMON])
            });
            validate_bar_widget_semantics(settings, kind, &path, diag);
        } else {
            diag.warn(path, format!("unrecognized widget type \"{kind}\""));
        }
    }
}

fn validate_bar_widget_semantics(settings: &Table, kind: &str, path: &str, diag: &mut Diagnostics) {
    let disabled = |key| settings.get(key).and_then(Value::as_bool) == Some(false);
    match kind {
        "brightness" | "keyboard_layout" | "volume"
            if disabled("show_glyph") && disabled("show_label") =>
        {
            diag.component_error(path, path, "show_glyph and show_label cannot both be false");
        }
        "sysmon"
            if disabled("show_glyph")
                && disabled("show_value")
                && text(settings, "custom_label").is_none_or(str::is_empty)
                && text(settings, "visualization")
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("none")) =>
        {
            diag.component_error(
                path,
                path,
                "show_glyph, custom_label, show_value, and visualization cannot all be disabled",
            );
        }
        "clock" => validate_timezone(settings, path, path, diag),
        _ => {}
    }
}

fn validate_timezone(settings: &Table, path: &str, owner: &str, diag: &mut Diagnostics) {
    let Some(zone) = text(settings, "timezone").filter(|zone| !zone.is_empty()) else {
        return;
    };
    let valid = zone.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_+-".contains(&byte))
    }) && Path::new("/usr/share/zoneinfo").join(zone).is_file();
    if !valid {
        diag.component_error_with_code(
            format!("{path}.timezone"),
            owner,
            format!("unknown timezone \"{zone}\""),
            "clock.timezone.unknown",
        );
    }
}

fn validate_placed_widgets(
    root: &Table,
    section: &str,
    surface: &str,
    catalog: &mut ValidationCatalog<'_>,
    diag: &mut Diagnostics,
) {
    let Some(widgets) = table(root, section).and_then(|section| table(section, "widget")) else {
        return;
    };
    for (id, data) in widgets {
        let Some(instance) = data.as_table() else {
            continue;
        };
        let kind = text(instance, "type").unwrap_or("");
        let owner = format!("{section}.widget.{id}");
        let fields = if kind != "login_box" || surface == "lockscreen" {
            desktop_fields(kind)
        } else {
            None
        };
        let plugin = catalog.entry(kind, EntryKind::Desktop);
        if fields.is_none() && plugin.is_none() {
            diag.warn(
                owner,
                format!("unrecognized {surface} widget type \"{kind}\""),
            );
            continue;
        }
        let Some(settings) = table(instance, "settings") else {
            continue;
        };
        let path = format!("{owner}.settings");
        let shared = match kind {
            "login_box" => &DESKTOP_BACKGROUND[1..4],
            "button" => &[],
            _ => DESKTOP_BACKGROUND,
        };
        validate_settings(settings, &path, Some(&owner), false, diag, |key| {
            plugin
                .and_then(|entry| manifest_field(&entry.settings, key))
                .or_else(|| {
                    if kind == "login_box" && key == "background_padding" {
                        return None;
                    }
                    builtin_field(key, &[fields.unwrap_or_default(), shared])
                })
        });
        if kind == "clock" {
            validate_timezone(settings, &path, &owner, diag);
        }
    }
}

fn validate_plugin_settings(
    root: &Table,
    catalog: &mut ValidationCatalog<'_>,
    diag: &mut Diagnostics,
) {
    let Some(config) = table(root, "plugin_settings") else {
        return;
    };
    for (id, value) in config {
        let Some(settings) = value.as_table() else {
            continue;
        };
        let path = format!("plugin_settings.{id}");
        let Some(manifest) = catalog.manifest(id) else {
            diag.warn(path, "no loaded plugin with this id");
            continue;
        };
        validate_settings(settings, &path, None, false, diag, |key| {
            manifest_field(&manifest.settings, key).or_else(|| {
                for (id, entry) in &manifest.entries {
                    if entry.kind == EntryKind::Panel {
                        if let Some(field) = key
                            .strip_prefix(id)
                            .and_then(|key| key.strip_prefix('_'))
                            .and_then(|suffix| builtin_field(suffix, &[PANEL_SETTINGS]))
                            .or_else(|| manifest_field(&entry.settings, key))
                        {
                            return Some(field);
                        }
                    }
                }
                None
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::RecoveryScope;

    #[test]
    fn validates_each_include_at_its_own_file_and_sidecar_at_its_source(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let config = temp.path().join("config");
        let settings = temp.path().join("settings.toml");
        fs::create_dir(&config)?;
        fs::write(config.join("a.toml"), "[include]\nautoload = 'wrong'\n")?;
        fs::write(config.join("b.toml"), "[include]\nautoload = 33\n")?;
        fs::write(&settings, "config_version = 999\n")?;

        let diag = validate_config_sources(&config, &[], &settings);
        let includes: Vec<_> = diag
            .entries
            .iter()
            .filter(|entry| entry.path == "include.autoload")
            .collect();
        assert_eq!(includes.len(), 2);
        assert_eq!(
            includes[0].origin.file,
            config.join("a.toml").to_string_lossy()
        );
        assert_eq!(
            includes[1].origin.file,
            config.join("b.toml").to_string_lossy()
        );
        assert!(diag
            .entries
            .iter()
            .any(|entry| entry.code == "config.version.unsupported"
                && entry.origin.file == settings.to_string_lossy()
                && entry.origin.line == 1));
        Ok(())
    }

    #[test]
    fn invalid_actions_and_hidden_widgets_have_component_recovery() -> Result<(), toml::de::Error> {
        let root: Table = r#"
            [widget.brightness]
            show_glyph = false
            show_label = false
            [widget.brightness.actions]
            left = "not-loaded-at-validation-time 2"
            middle = "exec"
            scroll_sideways = "none"
            [desktop_widgets.widget.example]
            type = "weather"
            [desktop_widgets.widget.example.settings]
            show_forecast = "yes"
        "#
        .parse()?;
        let diag = validate_merged_config(&root, &ConfigOriginIndex::default());
        for (path, owner) in [
            ("widget.brightness", "widget.brightness"),
            ("widget.brightness.actions.middle", "widget.brightness"),
            (
                "widget.brightness.actions.scroll_sideways",
                "widget.brightness",
            ),
            (
                "desktop_widgets.widget.example.settings.show_forecast",
                "desktop_widgets.widget.example",
            ),
        ] {
            assert!(
                diag.entries.iter().any(|entry| entry.path == path
                    && entry.owner_path == owner
                    && entry.recovery_scope == RecoveryScope::Component),
                "missing component error for {path}"
            );
        }
        assert!(!diag
            .entries
            .iter()
            .any(|entry| entry.path == "widget.brightness.actions.left"));
        Ok(())
    }

    #[test]
    fn loaded_plugin_manifest_validates_widget_and_panel_fields_without_executing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let plugin = temp.path().join("test-plugin");
        fs::create_dir(&plugin)?;
        fs::write(
            plugin.join("plugin.toml"),
            r#"
            id = "spec/config-validator-fixture"
            name = "Test"
            version = "1.0.0"
            plugin_api = 3
            [[widget]]
            id = "meter"
            entry = "absent.luau"
            [[widget.setting]]
            key = "low"
            type = "int"
            label_key = "settings.low"
            default = 5
            min = 1
            [[panel]]
            id = "details"
            entry = "absent.luau"
        "#,
        )?;
        let mut root: Table = r#"
            [plugins]
            enabled = ["spec/config-validator-fixture"]
            [[plugins.source]]
            name = "fixture"
            kind = "path"
            location = ""
            [widget.meter]
            type = "spec/config-validator-fixture:meter"
            low = 0
            capsule = true
            [plugin_settings."spec/config-validator-fixture"]
            details_placement = false
        "#
        .parse()?;
        root["plugins"]["source"][0]["location"] =
            temp.path().to_string_lossy().into_owned().into();
        let diag = validate_merged_config(&root, &ConfigOriginIndex::default());
        assert!(diag
            .entries
            .iter()
            .any(|entry| entry.path == "widget.meter.low" && entry.message == "below minimum 1"));
        assert!(diag.entries.iter().any(|entry| entry.path
            == "plugin_settings.spec/config-validator-fixture.details_placement"
            && entry.recovery_scope == RecoveryScope::Value));
        assert!(!diag
            .entries
            .iter()
            .any(|entry| entry.path == "widget.meter.capsule"));
        Ok(())
    }
}
