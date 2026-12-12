use std::borrow::Cow;
use std::collections::BTreeMap;
use toml::{Table, Value};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CredentialExportMode {
    #[default]
    Keep,
    Omit,
    Blank,
}

pub fn credential_export_mode_from_string(name: &str) -> Option<CredentialExportMode> {
    match name {
        "keep" => Some(CredentialExportMode::Keep),
        "omit" => Some(CredentialExportMode::Omit),
        "blank" => Some(CredentialExportMode::Blank),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialEntryKind {
    Panel,
    Widget,
    DesktopWidget,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryCredentials {
    pub kind: CredentialEntryKind,
    pub secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PluginCredentials {
    pub secret_keys: Vec<String>,
    pub entries: BTreeMap<String, EntryCredentials>,
}

pub type CredentialManifests = BTreeMap<String, PluginCredentials>;

pub trait CredentialBackend {
    fn resolve(&self, root: &Table) -> Cow<'_, CredentialManifests>;
}

impl CredentialBackend for CredentialManifests {
    fn resolve(&self, _root: &Table) -> Cow<'_, CredentialManifests> {
        Cow::Borrowed(self)
    }
}

pub fn apply_credential_export_mode(
    root: &mut Table,
    mode: CredentialExportMode,
    backend: &dyn CredentialBackend,
) {
    if mode == CredentialExportMode::Keep {
        return;
    }

    let manifests = backend.resolve(root);
    let enabled: EnabledManifests<'_> = root
        .get("plugins")
        .and_then(Value::as_table)
        .and_then(|plugins| plugins.get("enabled"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|id| manifests.get_key_value(id))
        .map(|(id, manifest)| (id.as_str(), manifest))
        .collect();

    redact(root, mode, &enabled);
}

pub fn redact_configured_credentials(
    root: &mut Table,
    mode: CredentialExportMode,
    mut resolve: impl FnMut(&str) -> Result<PluginCredentials, String>,
) -> Result<(), String> {
    if mode == CredentialExportMode::Keep {
        return Ok(());
    }
    let mut manifests = CredentialManifests::new();
    if let Some(settings) = root.get("plugin_settings") {
        for (id, config) in settings.as_table().ok_or("invalid plugin settings")? {
            if !config.is_table() {
                return Err(format!("invalid plugin settings for {id}"));
            }
            manifests.insert(id.clone(), resolve(id)?);
        }
    }
    for section in [None, Some("desktop_widgets"), Some("lockscreen_widgets")] {
        let parent = match section {
            Some(key) => root.get(key).and_then(Value::as_table),
            None => Some(&*root),
        };
        let Some(widgets) = parent.and_then(|table| table.get("widget")) else {
            continue;
        };
        for (name, widget) in widgets.as_table().ok_or("invalid widget configuration")? {
            let kind = widget.get("type").and_then(Value::as_str).unwrap_or(name);
            let Some((id, entry)) = kind.split_once(':') else {
                continue;
            };
            if !manifests.contains_key(id) {
                manifests.insert(id.to_owned(), resolve(id)?);
            }
            let expected = if section.is_some() {
                CredentialEntryKind::DesktopWidget
            } else {
                CredentialEntryKind::Widget
            };
            if !widget.is_table()
                || manifests[id]
                    .entries
                    .get(entry)
                    .is_none_or(|info| info.kind != expected)
            {
                return Err(format!(
                    "missing or invalid credential manifest entry for {kind}"
                ));
            }
        }
    }
    let configured = manifests
        .iter()
        .map(|(id, info)| (id.as_str(), info))
        .collect();
    redact(root, mode, &configured);
    Ok(())
}

fn redact(root: &mut Table, mode: CredentialExportMode, manifests: &EnabledManifests<'_>) {
    apply_plugin_settings(root, mode, manifests);
    apply_bar_widgets(root, mode, manifests);
    apply_placed_widgets(root, "desktop_widgets", mode, manifests);
    apply_placed_widgets(root, "lockscreen_widgets", mode, manifests);
    apply_calendar_accounts(root, mode);
    apply_git_sources(root, mode);
}

type EnabledManifests<'a> = BTreeMap<&'a str, &'a PluginCredentials>;

fn clear_key(table: &mut Table, key: &str, mode: CredentialExportMode) {
    match mode {
        CredentialExportMode::Keep => {}
        CredentialExportMode::Omit => {
            table.remove(key);
        }
        CredentialExportMode::Blank => {
            if let Some(value) = table.get_mut(key) {
                *value = match value {
                    Value::Array(_) => Value::Array(Vec::new()),
                    Value::Table(_) => Value::Table(Table::new()),
                    _ => Value::String(String::new()),
                };
            }
        }
    }
}

fn clear_keys(table: &mut Table, keys: &[String], mode: CredentialExportMode) {
    for key in keys {
        clear_key(table, key, mode);
    }
}

fn widget_secret_keys<'a>(
    manifests: &EnabledManifests<'a>,
    widget_type: &str,
    kind: CredentialEntryKind,
) -> Option<&'a [String]> {
    let (plugin, entry) = widget_type.split_once(':')?;
    let entry = manifests.get(plugin).copied()?.entries.get(entry)?;
    (entry.kind == kind).then_some(entry.secret_keys.as_slice())
}

fn apply_plugin_settings(
    root: &mut Table,
    mode: CredentialExportMode,
    manifests: &EnabledManifests<'_>,
) {
    let Some(plugins) = root
        .get_mut("plugin_settings")
        .and_then(Value::as_table_mut)
    else {
        return;
    };
    for (id, settings) in plugins {
        let (Some(manifest), Some(settings)) =
            (manifests.get(id.as_str()), settings.as_table_mut())
        else {
            continue;
        };
        clear_keys(settings, &manifest.secret_keys, mode);
        for entry in manifest
            .entries
            .values()
            .filter(|entry| entry.kind == CredentialEntryKind::Panel)
        {
            clear_keys(settings, &entry.secret_keys, mode);
        }
    }
}

fn apply_bar_widgets(
    root: &mut Table,
    mode: CredentialExportMode,
    manifests: &EnabledManifests<'_>,
) {
    let Some(widgets) = root.get_mut("widget").and_then(Value::as_table_mut) else {
        return;
    };
    for (name, widget) in widgets {
        let Some(widget) = widget.as_table_mut() else {
            continue;
        };
        let widget_type = widget
            .get("type")
            .and_then(Value::as_str)
            .map_or(name.as_str(), |kind| kind);
        if let Some(keys) = widget_secret_keys(manifests, widget_type, CredentialEntryKind::Widget)
        {
            clear_keys(widget, keys, mode);
        }
    }
}

fn apply_placed_widgets(
    root: &mut Table,
    section: &str,
    mode: CredentialExportMode,
    manifests: &EnabledManifests<'_>,
) {
    let Some(widgets) = nested_table_mut(root, section, "widget") else {
        return;
    };
    for (name, value) in widgets {
        let Some(widget) = value.as_table_mut() else {
            continue;
        };
        let widget_type = widget.get("type").and_then(Value::as_str).unwrap_or(name);
        let Some(keys) =
            widget_secret_keys(manifests, widget_type, CredentialEntryKind::DesktopWidget)
        else {
            continue;
        };
        if let Some(settings) = widget.get_mut("settings").and_then(Value::as_table_mut) {
            clear_keys(settings, keys, mode);
        }
    }
}

fn apply_calendar_accounts(root: &mut Table, mode: CredentialExportMode) {
    if let Some(accounts) = nested_table_mut(root, "calendar", "account") {
        for account in accounts
            .iter_mut()
            .filter_map(|(_, value)| value.as_table_mut())
        {
            clear_key(account, "server_url", mode);
        }
    }
}

fn apply_git_sources(root: &mut Table, mode: CredentialExportMode) {
    let Some(sources) = root
        .get_mut("plugins")
        .and_then(Value::as_table_mut)
        .and_then(|plugins| plugins.get_mut("source"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for source in sources.iter_mut().filter_map(Value::as_table_mut) {
        if source
            .get("kind")
            .and_then(Value::as_str)
            .is_none_or(|kind| kind == "git")
        {
            clear_key(source, "location", mode);
        }
    }
}

fn nested_table_mut<'a>(root: &'a mut Table, parent: &str, child: &str) -> Option<&'a mut Table> {
    root.get_mut(parent)?
        .as_table_mut()?
        .get_mut(child)?
        .as_table_mut()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn example_config() -> Table {
        r#"
[plugins]
enabled = ['local/enabled']

[[plugins.source]]
location = 'git source credential'

[[plugins.source]]
kind = 'local'
location = '/example/plugin-dir'

[[plugins.source]]
kind = 'git'
location = 'explicit git credential'

[calendar.account.home]
server_url = 'calendar credential'
label = 'Home'

[plugin_settings.'local/enabled']
token = 'plugin credential'
panel_tokens = ['panel credential']
widget_token = 'not a plugin-level setting'
public = true

[plugin_settings.'local/disabled']
token = 'disabled plugin value'

[widget.'local/enabled:meter']
widget_token = 'bar credential'

[widget.another]
type = 'local/enabled:meter'
widget_token = 'explicit bar credential'

[widget.placed_kind]
type = 'local/enabled:placed'
widget_token = 'wrong entry kind'

[desktop_widgets.widget.id]
type = 'local/enabled:placed'
widget_token = 'outside settings'

[desktop_widgets.widget.id.settings]
widget_token = { a = 'desktop credential' }

[lockscreen_widgets.widget.id]
type = 'local/enabled:placed'

[lockscreen_widgets.widget.id.settings]
widget_token = ['lockscreen credential']

[lockscreen_widgets.widget.meter]
type = 'local/enabled:meter'

[lockscreen_widgets.widget.meter.settings]
widget_token = 'wrong entry kind'
"#
        .parse()
        .expect("credential test fixture is valid TOML")
    }

    fn fixture_manifests() -> CredentialManifests {
        let manifest = PluginCredentials {
            secret_keys: vec!["token".to_owned()],
            entries: BTreeMap::from([
                (
                    "dialog".to_owned(),
                    EntryCredentials {
                        kind: CredentialEntryKind::Panel,
                        secret_keys: vec!["panel_tokens".to_owned()],
                    },
                ),
                (
                    "meter".to_owned(),
                    EntryCredentials {
                        kind: CredentialEntryKind::Widget,
                        secret_keys: vec!["widget_token".to_owned()],
                    },
                ),
                (
                    "placed".to_owned(),
                    EntryCredentials {
                        kind: CredentialEntryKind::DesktopWidget,
                        secret_keys: vec!["widget_token".to_owned()],
                    },
                ),
            ]),
        };
        BTreeMap::from([
            ("local/enabled".to_owned(), manifest.clone()),
            ("local/disabled".to_owned(), manifest),
        ])
    }

    struct Backend {
        manifests: CredentialManifests,
        calls: Cell<u32>,
    }

    impl CredentialBackend for Backend {
        fn resolve(&self, root: &Table) -> Cow<'_, CredentialManifests> {
            self.calls.set(self.calls.get() + 1);
            assert_eq!(
                root["plugins"]["source"][0]["location"].as_str(),
                Some("git source credential")
            );
            Cow::Borrowed(&self.manifests)
        }
    }

    #[test]
    fn keep_skips_resolution_entirely() {
        let mut root = example_config();
        let expected = root.clone();
        let backend = Backend {
            manifests: fixture_manifests(),
            calls: Cell::new(0),
        };
        apply_credential_export_mode(&mut root, CredentialExportMode::Keep, &backend);
        assert_eq!(root, expected);
        assert_eq!(backend.calls.get(), 0);
    }

    #[test]
    fn blank_resolves_original_sources_then_clears_only_credentials() {
        let mut root = example_config();
        let backend = Backend {
            manifests: fixture_manifests(),
            calls: Cell::new(0),
        };
        apply_credential_export_mode(&mut root, CredentialExportMode::Blank, &backend);
        assert_eq!(backend.calls.get(), 1);
        let enabled = &root["plugin_settings"]["local/enabled"];
        assert_eq!(enabled["token"].as_str(), Some(""));
        assert_eq!(enabled["panel_tokens"], Value::Array(Vec::new()));
        assert_eq!(
            enabled["widget_token"].as_str(),
            Some("not a plugin-level setting")
        );
        assert_eq!(enabled["public"].as_bool(), Some(true));
        assert_eq!(
            root["plugin_settings"]["local/disabled"]["token"].as_str(),
            Some("disabled plugin value")
        );
        assert_eq!(
            root["widget"]["local/enabled:meter"]["widget_token"].as_str(),
            Some("")
        );
        assert_eq!(root["widget"]["another"]["widget_token"].as_str(), Some(""));
        assert_eq!(
            root["widget"]["placed_kind"]["widget_token"].as_str(),
            Some("wrong entry kind")
        );
        let desktop = &root["desktop_widgets"]["widget"]["id"];
        assert_eq!(
            desktop["settings"]["widget_token"],
            Value::Table(Table::new())
        );
        assert_eq!(desktop["widget_token"].as_str(), Some("outside settings"));
        let lockscreen = &root["lockscreen_widgets"]["widget"];
        assert_eq!(
            lockscreen["id"]["settings"]["widget_token"],
            Value::Array(Vec::new())
        );
        assert_eq!(
            lockscreen["meter"]["settings"]["widget_token"].as_str(),
            Some("wrong entry kind")
        );
        let account = &root["calendar"]["account"]["home"];
        assert_eq!(account["server_url"].as_str(), Some(""));
        assert_eq!(account["label"].as_str(), Some("Home"));
        let sources = &root["plugins"]["source"];
        assert_eq!(sources[0]["location"].as_str(), Some(""));
        assert_eq!(sources[1]["location"].as_str(), Some("/example/plugin-dir"));
        assert_eq!(sources[2]["location"].as_str(), Some(""));
    }

    #[test]
    fn omit_removes_keys_and_keeps_their_parent_tables() {
        let mut root = example_config();
        apply_credential_export_mode(&mut root, CredentialExportMode::Omit, &fixture_manifests());
        let plugin = &root["plugin_settings"]["local/enabled"];
        assert!(plugin.get("token").is_none());
        assert!(plugin.get("panel_tokens").is_none());
        assert_eq!(plugin["public"].as_bool(), Some(true));
        assert_eq!(
            root["widget"]["local/enabled:meter"],
            Value::Table(Table::new())
        );
        assert_eq!(
            root["desktop_widgets"]["widget"]["id"]["settings"],
            Value::Table(Table::new())
        );
        assert_eq!(
            root["lockscreen_widgets"]["widget"]["id"]["settings"],
            Value::Table(Table::new())
        );
        assert!(root["calendar"]["account"]["home"]
            .get("server_url")
            .is_none());
        assert!(root["plugins"]["source"][0].get("location").is_none());
        assert_eq!(
            root["plugins"]["source"][1]["location"].as_str(),
            Some("/example/plugin-dir")
        );
    }

    #[test]
    fn builtin_redaction_handles_mixed_and_malformed_tables_without_plugin_metadata() {
        let mut root: Table = r#"
widget = false
plugin_settings = []
[plugins]
source = [false, {kind = 1, location = 'redact'}, {kind = 'local', location = 'keep'}]
[calendar.account]
empty = false
bad = {server_url = 3}
[desktop_widgets]
widget = 'not a table'
"#
        .parse()
        .expect("valid TOML with malformed config sections");
        apply_credential_export_mode(
            &mut root,
            CredentialExportMode::Blank,
            &CredentialManifests::new(),
        );
        assert_eq!(root["plugins"]["source"][0].as_bool(), Some(false));
        assert_eq!(root["plugins"]["source"][1]["location"].as_str(), Some(""));
        assert_eq!(
            root["plugins"]["source"][2]["location"].as_str(),
            Some("keep")
        );
        assert_eq!(
            root["calendar"]["account"]["bad"]["server_url"].as_str(),
            Some("")
        );
        assert_eq!(root["widget"].as_bool(), Some(false));
    }

    #[test]
    fn accepts_only_exact_mode_names() {
        assert_eq!(
            credential_export_mode_from_string("keep"),
            Some(CredentialExportMode::Keep)
        );
        assert_eq!(
            credential_export_mode_from_string("omit"),
            Some(CredentialExportMode::Omit)
        );
        assert_eq!(
            credential_export_mode_from_string("blank"),
            Some(CredentialExportMode::Blank)
        );
        for invalid in ["", "keep ", "Blank", "\u{200b}omit"] {
            assert_eq!(credential_export_mode_from_string(invalid), None);
        }
    }
}
