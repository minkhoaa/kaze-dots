mod compare;
mod values;
mod wallpaper;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io;
use std::path::Path;

use toml::{Table, Value};

use crate::atomic_file::{write_text_file_atomic, AtomicWriteFallback};
use crate::config_types::{
    capsule_group_refs_for_bar_scope, capsule_group_refs_for_monitor_scope, capsule_group_token_id,
    is_valid_plugin_source_name, reconcile_capsule_groups, BarCapsuleGroupStyle, BarConfig,
    BarMonitorOverride, Config, ConfigOverrideValue, DesktopWidgetsConfig, LockscreenWidgetsConfig,
    PaletteSource, PluginAutoUpdateMode, PluginSourceConfig, ThemeMode,
};
use crate::schema::{Diagnostic, Diagnostics, RecoveryScope, Severity};
use crate::widget_setting_value::WidgetSettingValue;

pub use compare::compute_config_change_set;
pub use wallpaper::WallpaperState;

use compare::{configs_equal, effective_settings_equal};
use values::{capsule_groups, plugin_source, strings, widgets_placement, EncodedValue};
use wallpaper::{theme_palette_key, valid_palette_selection};

pub type OverrideCandidate = Result<Option<Table>, String>;

#[derive(Clone, Copy)]
pub enum SettingOwner<'a> {
    Widget(&'a str),
    Plugin(&'a str),
}

pub enum SettingDefault {
    Value(WidgetSettingValue),
    Presence,
    StringMap,
}

type SettingDefaults<'a> = dyn Fn(SettingOwner<'_>, &str) -> Option<SettingDefault> + 'a;

pub struct OverrideContext<'a, F> {
    overrides: &'a Table,
    file: &'a Table,
    config: &'a Config,
    resolve: F,
    setting_defaults: Option<&'a SettingDefaults<'a>>,
}

impl<'a, F: Fn(&Table) -> Option<Config>> OverrideContext<'a, F> {
    pub fn new(overrides: &'a Table, file: &'a Table, config: &'a Config, resolve: F) -> Self {
        Self {
            overrides,
            file,
            config,
            resolve,
            setting_defaults: None,
        }
    }

    pub fn with_setting_defaults(mut self, defaults: &'a SettingDefaults<'a>) -> Self {
        self.setting_defaults = Some(defaults);
        self
    }

    pub fn has_override(&self, path: &[&str]) -> bool {
        node_at(self.overrides, path).is_some()
    }

    pub fn has_effective_override(&self, path: &[&str]) -> bool {
        self.path_effective(path, self.overrides, Some(self.config))
    }

    pub fn has_effective_bar_lane_override(&self, path: &[&str]) -> bool {
        let Some(lane) = BarLane::from_path(path) else {
            return false;
        };
        if self.has_effective_override(path) {
            return true;
        }

        let group_path = lane.group_path();
        if !self.has_override(&group_path) {
            return false;
        }
        let mut without = self.overrides.clone();
        self.erase(&mut without, path);
        self.erase(&mut without, &group_path);
        (self.resolve)(&without).is_none_or(|baseline| !lane.content_equal(self.config, &baseline))
    }

    pub fn validate_override(
        &self,
        path: &[&str],
        value: Value,
        diagnose: impl Fn(&Table) -> Diagnostics,
    ) -> Result<(), String> {
        self.validate_encoded_override(path, EncodedValue::plain(value), diagnose)
    }

    pub fn validate_typed_override(
        &self,
        path: &[&str],
        value: &ConfigOverrideValue,
        diagnose: impl Fn(&Table) -> Diagnostics,
    ) -> Result<(), String> {
        self.validate_encoded_override(path, EncodedValue::from_typed(path, value), diagnose)
    }

    fn validate_encoded_override(
        &self,
        path: &[&str],
        value: EncodedValue,
        diagnose: impl Fn(&Table) -> Diagnostics,
    ) -> Result<(), String> {
        let mut next = self.overrides.clone();
        value.insert(&mut next, path)?;
        let candidate = diagnose(&next);
        let setting_path = path.join(".");
        if let Some(error) = candidate
            .entries
            .iter()
            .find(|error| error.severity == Severity::Error && error.path == setting_path)
        {
            return Err(error.describe());
        }
        if let Some(error) = document_error(&candidate) {
            return Err(error.describe());
        }
        validate_override_diagnostics(&diagnose(self.overrides), &candidate)
            .map_err(Diagnostic::describe)
    }

    pub fn set_override(&self, path: &[&str], value: Value) -> OverrideCandidate {
        self.mutate(&[], [(path, EncodedValue::plain(value))])
    }

    pub fn set_typed_override(
        &self,
        path: &[&str],
        value: &ConfigOverrideValue,
    ) -> OverrideCandidate {
        self.mutate(&[], [(path, EncodedValue::from_typed(path, value))])
    }

    pub fn set_overrides(&self, sets: &[(&[&str], Value)]) -> OverrideCandidate {
        if sets.is_empty() {
            return Err("no overrides to set".into());
        }
        self.mutate_overrides(sets, &[])
    }

    pub fn mutate_overrides(
        &self,
        sets: &[(&[&str], Value)],
        clears: &[&[&str]],
    ) -> OverrideCandidate {
        self.mutate(
            clears,
            sets.iter()
                .map(|(path, value)| (*path, EncodedValue::plain(value.clone()))),
        )
    }

    pub fn mutate_typed_overrides(
        &self,
        sets: &[(&[&str], ConfigOverrideValue)],
        clears: &[&[&str]],
    ) -> OverrideCandidate {
        self.mutate(
            clears,
            sets.iter()
                .map(|(path, value)| (*path, EncodedValue::from_typed(path, value))),
        )
    }

    pub fn clear_override(&self, path: &[&str]) -> OverrideCandidate {
        self.clear_overrides(&[path])
    }

    pub fn clear_overrides(&self, paths: &[&[&str]]) -> OverrideCandidate {
        self.mutate(paths, [])
    }

    fn mutate<'p>(
        &self,
        clears: &[&[&str]],
        sets: impl IntoIterator<Item = (&'p [&'p str], EncodedValue)>,
    ) -> OverrideCandidate {
        if clears.iter().any(|path| path.is_empty()) {
            return Err("invalid empty setting path".into());
        }
        let mut sets = sets.into_iter().peekable();
        if sets.peek().is_none() && !clears.iter().any(|path| self.has_override(path)) {
            return Ok(None);
        }

        let mut next = self.overrides.clone();
        let mut cleared = false;
        for path in clears {
            cleared |= self.erase(&mut next, path);
        }

        let mut set_paths = Vec::new();
        for (path, value) in sets {
            value.insert(&mut next, path)?;
            set_paths.push(path);
        }
        for path in set_paths {
            if !presence_is_semantic(path) && !self.path_effective(path, &next, None) {
                self.erase(&mut next, path);
            }
        }
        if cleared {
            self.reconcile_capsule_group_overrides(&mut next);
        }
        self.candidate(next)
    }

    pub fn rename_override_table(&self, old_path: &[&str], new_path: &[&str]) -> OverrideCandidate {
        self.candidate(rename_table(self.overrides, old_path, new_path)?)
    }

    pub fn is_override_only_bar(&self, name: &str) -> bool {
        !name.is_empty()
            && self.has_override(&["bar", name])
            && table_at(self.file, &["bar", name]).is_none()
    }

    pub fn is_override_only_calendar_account(&self, id: &str) -> bool {
        let path = ["calendar", "account", id];
        !id.is_empty() && self.has_override(&path) && table_at(self.file, &path).is_none()
    }

    pub fn is_override_only_monitor_override(&self, bar: &str, selector: &str) -> bool {
        !bar.is_empty()
            && !selector.is_empty()
            && self.has_override(&["bar", bar, "monitor", selector])
            && !table_at(self.file, &["bar", bar, "monitor"]).is_some_and(|monitors| {
                monitors.iter().any(|(name, value)| {
                    value
                        .as_table()
                        .is_some_and(|table| string_at(table, "match").unwrap_or(name) == selector)
                })
            })
    }

    pub fn is_override_only_dock_monitor_override(&self, table_name: &str) -> bool {
        let path = ["dock", "monitor", table_name];
        !table_name.is_empty()
            && self.has_override(&path)
            && table_at(self.file, &path).is_none()
            && !node_at(self.file, &["dock", "monitors"])
                .and_then(Value::as_array)
                .is_some_and(|monitors| {
                    monitors
                        .iter()
                        .any(|value| value.as_str() == Some(table_name))
                })
    }

    pub fn can_move_bar_override(&self, name: &str, direction: i32) -> bool {
        self.bar_move(name, direction).is_some()
    }

    pub fn can_delete_bar_override(&self, name: &str) -> bool {
        self.config.bars.len() > 1 && self.is_override_only_bar(name)
    }

    pub fn create_bar_override(&self, name: &str) -> OverrideCandidate {
        if name.is_empty()
            || find_bar(self.config, name).is_some()
            || self.has_override(&["bar", name])
        {
            return Err("bar name is empty or already exists".into());
        }

        let mut next = self.overrides.clone();
        let bar_root = ensure_table(&mut next, "bar");
        if bar_root.is_empty()
            && !table_at(self.file, &["bar"]).is_some_and(|bars| bars.values().any(Value::is_table))
        {
            if let [default_bar] = self.config.bars.as_slice() {
                if default_bar.name == "default" {
                    ensure_table(bar_root, "default")
                        .insert("enabled".into(), default_bar.enabled.into());
                }
            }
        }
        ensure_table(bar_root, name).insert("enabled".into(), true.into());
        set_bar_order(&mut next, bar_names(self.config).chain([name]));
        self.candidate(next)
    }

    pub fn move_bar_override(&self, name: &str, direction: i32) -> OverrideCandidate {
        let (from, to) = self
            .bar_move(name, direction)
            .ok_or("bar cannot move in that direction")?;
        let mut order: Vec<_> = bar_names(self.config).collect();
        order.swap(from, to);
        let mut next = self.overrides.clone();
        set_bar_order(&mut next, order);
        self.candidate(next)
    }

    pub fn rename_bar_override(&self, old_name: &str, new_name: &str) -> OverrideCandidate {
        if !self.is_override_only_bar(old_name) {
            return Err("bar is not app-owned".into());
        }
        if new_name.is_empty() || find_bar(self.config, new_name).is_some() {
            return Err("bar name is empty or already exists".into());
        }

        let mut next = rename_table(self.overrides, &["bar", old_name], &["bar", new_name])?;
        set_bar_order(
            &mut next,
            bar_names(self.config).map(|name| if name == old_name { new_name } else { name }),
        );
        if self.config.shell.panel_anchor_bar == old_name {
            ensure_table(&mut next, "shell").insert("panel_anchor_bar".into(), new_name.into());
        }
        self.candidate(next)
    }

    pub fn delete_bar_override(&self, name: &str) -> OverrideCandidate {
        if !self.can_delete_bar_override(name) {
            return Err("bar is not app-owned or is the last bar".into());
        }
        let mut next = self.overrides.clone();
        set_bar_order(&mut next, bar_names(self.config).filter(|&bar| bar != name));
        self.erase(&mut next, &["bar", name]);
        if self.config.shell.panel_anchor_bar == name {
            self.erase(&mut next, &["shell", "panel_anchor_bar"]);
        }
        self.reconcile_capsule_group_overrides(&mut next);
        self.candidate(next)
    }

    pub fn create_monitor_override(&self, bar: &str, selector: &str) -> OverrideCandidate {
        let bar_config = find_bar(self.config, bar).ok_or("unknown bar")?;
        if bar.is_empty() || find_monitor(bar_config, selector).is_some() {
            return Err("invalid bar or duplicate monitor selector".into());
        }
        self.create_empty_table(&["bar", bar, "monitor"], selector)
    }

    pub fn rename_monitor_override(&self, bar: &str, old: &str, new: &str) -> OverrideCandidate {
        if !self.is_override_only_monitor_override(bar, old) {
            return Err("monitor override is not app-owned".into());
        }
        let bar_config = find_bar(self.config, bar).ok_or("unknown bar")?;
        if find_monitor(bar_config, new).is_some() {
            return Err("duplicate monitor selector".into());
        }
        self.rename_override_table(&["bar", bar, "monitor", old], &["bar", bar, "monitor", new])
    }

    pub fn delete_monitor_override(&self, bar: &str, selector: &str) -> OverrideCandidate {
        if !self.is_override_only_monitor_override(bar, selector) {
            return Err("monitor override is not app-owned".into());
        }
        self.clear_override(&["bar", bar, "monitor", selector])
    }

    pub fn create_dock_monitor_override(&self, selector: &str) -> OverrideCandidate {
        if self.dock_monitor_exists(selector, None) {
            return Err("duplicate dock monitor selector".into());
        }
        self.create_empty_table(&["dock", "monitor"], selector)
    }

    pub fn rename_dock_monitor_override(&self, old: &str, new: &str) -> OverrideCandidate {
        if !self.is_override_only_dock_monitor_override(old) {
            return Err("dock monitor override is not app-owned".into());
        }
        if self.dock_monitor_exists(new, Some(old)) {
            return Err("duplicate dock monitor selector".into());
        }
        self.rename_override_table(&["dock", "monitor", old], &["dock", "monitor", new])
    }

    pub fn delete_dock_monitor_override(&self, table_name: &str) -> OverrideCandidate {
        if !self.is_override_only_dock_monitor_override(table_name) {
            return Err("dock monitor override is not app-owned".into());
        }
        self.clear_override(&["dock", "monitor", table_name])
    }

    pub fn delete_calendar_account_override(&self, id: &str) -> OverrideCandidate {
        if !self.is_override_only_calendar_account(id) {
            return Err("calendar account is not app-owned".into());
        }
        self.clear_override(&["calendar", "account", id])
    }

    pub fn reset_bar_lane_override(&self, path: &[&str]) -> OverrideCandidate {
        let lane = BarLane::from_path(path).ok_or("invalid bar lane path")?;
        let group_path = lane.group_path();
        if !self.has_override(path) && !self.has_override(&group_path) {
            return Ok(None);
        }

        let mut next = self.overrides.clone();
        let mut changed = self.erase(&mut next, path);
        if node_at(&next, &group_path).is_some() {
            let mut baseline_table = next.clone();
            self.erase(&mut baseline_table, &group_path);
            let baseline =
                (self.resolve)(&baseline_table).ok_or("cannot resolve the original bar lane")?;
            if let (Some(current), Some(base)) =
                (lane.content(self.config), lane.content(&baseline))
            {
                let owned: BTreeSet<_> = current
                    .widgets
                    .iter()
                    .chain(base.widgets)
                    .map(|entry| capsule_group_token_id(entry))
                    .filter(|id| !id.is_empty())
                    .collect();
                let mut restored: Vec<_> = current
                    .groups
                    .iter()
                    .filter_map(|group| {
                        if owned.contains(group.id.as_str()) {
                            find_group(base.groups, &group.id)
                        } else {
                            Some(group)
                        }
                    })
                    .collect();
                for group in base.groups {
                    if owned.contains(group.id.as_str())
                        && !restored.iter().any(|restored| restored.id == group.id)
                    {
                        restored.push(group);
                    }
                }
                if !restored.iter().copied().eq(current.groups) {
                    ensure_path(&mut next, lane.scope)
                        .insert("capsule_group".into(), capsule_groups(restored));
                    changed = true;
                }
            }
        }
        if changed {
            self.reconcile_capsule_group_overrides(&mut next);
        }
        self.candidate(next)
    }

    pub fn set_plugin_enabled(&self, id: &str, enabled: bool) -> OverrideCandidate {
        if !id.split_once('/').is_some_and(|(owner, plugin)| {
            is_valid_plugin_source_name(owner) && is_valid_plugin_source_name(plugin)
        }) {
            return Err("invalid plugin id".into());
        }
        let ids = &self.config.plugins.enabled;
        if ids.iter().any(|plugin| plugin == id) == enabled {
            return Ok(None);
        }
        let ids = if enabled {
            strings(ids.iter().map(String::as_str).chain([id]))
        } else {
            strings(
                ids.iter()
                    .filter(|&plugin| plugin != id)
                    .map(String::as_str),
            )
        };
        self.set_explicit("plugins", "enabled", ids)
    }

    pub fn add_plugin_source(&self, source: &PluginSourceConfig) -> OverrideCandidate {
        if !is_valid_plugin_source_name(&source.name) {
            return Err("invalid plugin source name".into());
        }
        let mut next = self.overrides.clone();
        let plugins = ensure_table(&mut next, "plugins");
        if let Some(sources) = plugins.get_mut("source").and_then(Value::as_array_mut) {
            if let Some(existing) = sources
                .iter_mut()
                .find(|entry| source_name(entry) == Some(&source.name))
            {
                *existing = plugin_source(source);
            } else {
                sources.push(plugin_source(source));
            }
        } else {
            let mut replaced = false;
            let mut sources: Vec<_> = self
                .config
                .plugins
                .sources
                .iter()
                .filter(|existing| is_valid_plugin_source_name(&existing.name))
                .map(|existing| {
                    if existing.name == source.name {
                        replaced = true;
                        plugin_source(source)
                    } else {
                        plugin_source(existing)
                    }
                })
                .collect();
            if !replaced {
                sources.push(plugin_source(source));
            }
            plugins.insert("source".into(), Value::Array(sources));
        }
        self.candidate(next)
    }

    pub fn remove_plugin_source(&self, name: &str) -> OverrideCandidate {
        let Some(sources) =
            node_at(self.overrides, &["plugins", "source"]).and_then(Value::as_array)
        else {
            return Ok(None);
        };
        if !sources.iter().any(|entry| source_name(entry) == Some(name)) {
            return Ok(None);
        }
        self.set_explicit(
            "plugins",
            "source",
            Value::Array(
                sources
                    .iter()
                    .filter(|entry| source_name(entry) != Some(name))
                    .cloned()
                    .collect(),
            ),
        )
    }

    pub fn set_theme_mode(&self, mode: ThemeMode) -> OverrideCandidate {
        self.set_explicit("theme", "mode", mode.as_str().into())
    }

    pub fn set_theme_color_scheme(
        &self,
        source: PaletteSource,
        selection: &str,
        custom_palette_dir: &Path,
    ) -> OverrideCandidate {
        let selection = selection.trim_matches(|c: char| c.is_ascii_whitespace());
        if !valid_palette_selection(source, selection, custom_palette_dir) {
            return Err("invalid theme palette selection".into());
        }
        let mut next = self.overrides.clone();
        let theme = ensure_table(&mut next, "theme");
        theme.insert("source".into(), source.as_str().into());
        theme.insert(theme_palette_key(source).into(), selection.into());
        self.candidate(next)
    }

    pub fn set_dock_enabled(&self, enabled: bool) -> OverrideCandidate {
        self.set_explicit("dock", "enabled", enabled.into())
    }

    pub fn set_plugins_auto_update(&self, mode: PluginAutoUpdateMode) -> OverrideCandidate {
        self.set_explicit("plugins", "auto_update", mode.as_str().into())
    }

    pub fn set_desktop_widgets_state(&self, state: &DesktopWidgetsConfig) -> OverrideCandidate {
        let mut next = self.overrides.clone();
        let section = ensure_table(&mut next, "desktop_widgets");
        section.insert(
            "schema_version".into(),
            i64::from(state.schema_version).into(),
        );
        widgets_placement(section, &state.grid, &state.widgets);
        self.candidate(next)
    }

    pub fn set_lockscreen_widgets_state(
        &self,
        state: &LockscreenWidgetsConfig,
    ) -> OverrideCandidate {
        let mut next = self.overrides.clone();
        let section = ensure_table(&mut next, "lockscreen_widgets");
        section.insert("enabled".into(), state.enabled.into());
        section.insert(
            "schema_version".into(),
            i64::from(state.schema_version).into(),
        );
        widgets_placement(section, &state.grid, &state.widgets);
        self.candidate(next)
    }

    fn set_explicit(&self, section: &str, key: &str, value: Value) -> OverrideCandidate {
        if node_at(self.overrides, &[section, key]) == Some(&value) {
            return Ok(None);
        }
        let mut next = self.overrides.clone();
        ensure_table(&mut next, section).insert(key.into(), value);
        Ok(Some(next))
    }

    fn create_empty_table(&self, parent: &[&str], name: &str) -> OverrideCandidate {
        if name.is_empty()
            || table_at(self.overrides, parent).is_some_and(|table| table.contains_key(name))
        {
            return Err("table name is empty or already exists".into());
        }
        let mut next = self.overrides.clone();
        ensure_path(&mut next, parent).insert(name.into(), Value::Table(Table::new()));
        Ok(Some(next))
    }

    fn bar_move(&self, name: &str, direction: i32) -> Option<(usize, usize)> {
        if name.is_empty() || direction == 0 {
            return None;
        }
        let index = self.config.bars.iter().position(|bar| bar.name == name)?;
        let target = index.checked_add_signed(direction.signum() as isize)?;
        (target < self.config.bars.len()).then_some((index, target))
    }

    fn dock_monitor_exists(&self, selector: &str, except_table: Option<&str>) -> bool {
        self.config.dock.monitor_overrides.iter().any(|monitor| {
            except_table != Some(&monitor.table_name)
                && (monitor.table_name == selector || monitor.r#match == selector)
        })
    }

    fn candidate(&self, next: Table) -> OverrideCandidate {
        Ok((next != *self.overrides).then_some(next))
    }

    fn preserve_depth(&self, path: &[&str]) -> usize {
        match path {
            ["bar", name, "monitor", selector, _, ..]
                if self.is_override_only_monitor_override(name, selector) =>
            {
                4
            }
            ["wallpaper", _, "monitor", selector, _, ..] if !selector.is_empty() => 4,
            ["bar", name, _, ..] if self.is_override_only_bar(name) => 2,
            _ => 0,
        }
    }

    fn erase(&self, table: &mut Table, path: &[&str]) -> bool {
        let erased = erase_path(table, path, self.preserve_depth(path));
        if erased && path == ["idle", "behavior"] {
            erase_path(table, &["idle", "behavior_order"], 0);
        }
        erased
    }

    fn path_effective(&self, path: &[&str], table: &Table, config: Option<&Config>) -> bool {
        if node_at(table, path).is_none() {
            return false;
        }
        let mut without = table.clone();
        erase_path(&mut without, path, self.preserve_depth(path));
        let Some(without) = (self.resolve)(&without) else {
            return true;
        };
        let owned;
        let with = if let Some(config) = config {
            config
        } else {
            owned = (self.resolve)(table);
            let Some(config) = &owned else {
                return true;
            };
            config
        };
        match path {
            ["widget", name, key] => self.widget_setting_effective(with, &without, name, key),
            ["plugin_settings", id, key] => self.plugin_setting_effective(with, &without, id, key),
            _ => !configs_equal(with, &without),
        }
    }

    fn widget_setting_effective(&self, a: &Config, b: &Config, name: &str, key: &str) -> bool {
        let a = a.widgets.get(name);
        let b = b.widgets.get(name);
        let widget_type = a.or(b).map_or(name, |widget| widget.r#type.as_str());
        let default = self
            .setting_defaults
            .and_then(|lookup| lookup(SettingOwner::Widget(widget_type), key));
        if matches!(default, Some(SettingDefault::StringMap)) || key == "actions" {
            let a = a.and_then(|widget| widget.tables.get(key));
            let b = b.and_then(|widget| widget.tables.get(key));
            return match (a, b) {
                (Some(a), Some(b)) => a != b,
                (Some(table), None) | (None, Some(table)) => !table.is_empty(),
                (None, None) => false,
            };
        }
        let default = match default {
            Some(SettingDefault::Value(ref value)) => Some(value),
            _ => None,
        };
        !effective_settings_equal(
            a.and_then(|widget| widget.settings.get(key)).or(default),
            b.and_then(|widget| widget.settings.get(key)).or(default),
        )
    }

    fn plugin_setting_effective(&self, a: &Config, b: &Config, id: &str, key: &str) -> bool {
        let a = a
            .plugins
            .plugin_settings
            .get(id)
            .and_then(|map| map.get(key));
        let b = b
            .plugins
            .plugin_settings
            .get(id)
            .and_then(|map| map.get(key));
        if a.is_some() && b.is_some() || a.is_none() && b.is_none() {
            return !effective_settings_equal(a, b);
        }
        let default = self
            .setting_defaults
            .and_then(|lookup| lookup(SettingOwner::Plugin(id), key));
        let default = match default {
            Some(SettingDefault::Value(ref value)) => Some(value),
            _ => None,
        };
        !effective_settings_equal(a.or(default), b.or(default))
    }

    fn reconcile_capsule_group_overrides(&self, candidate: &mut Table) {
        let Some(bars) = table_at(candidate, &["bar"]) else {
            return;
        };
        let mut scopes = capsule_group_scopes(bars).peekable();
        if scopes.peek().is_none() {
            return;
        }
        let Some(resolved) = (self.resolve)(candidate) else {
            return;
        };
        let Some(file_config) = (self.resolve)(&Table::new()) else {
            return;
        };
        let updates: Vec<_> = scopes
            .filter_map(|(name, selector)| {
                let bar = find_bar(&resolved, name)?;
                let file_bar = find_bar(&file_config, name)?;
                let (current, baseline, referenced, selector) = if let Some(selector) = selector {
                    let monitor = find_monitor(bar, selector)?;
                    let file_monitor = find_monitor(file_bar, selector);
                    (
                        monitor.widget_capsule_groups.as_deref()?,
                        file_monitor
                            .and_then(|monitor| monitor.widget_capsule_groups.as_deref())
                            .unwrap_or(&file_bar.widget_capsule_groups),
                        capsule_group_refs_for_monitor_scope(bar, monitor),
                        Some(monitor.r#match.as_str()),
                    )
                } else {
                    (
                        bar.widget_capsule_groups.as_slice(),
                        file_bar.widget_capsule_groups.as_slice(),
                        capsule_group_refs_for_bar_scope(bar),
                        None,
                    )
                };
                let groups = reconcile_capsule_groups(current, baseline, &referenced);
                (groups != current).then(|| {
                    let replacement = (groups != baseline).then(|| capsule_groups(&groups));
                    (bar.name.as_str(), selector, replacement)
                })
            })
            .collect();
        for (name, selector, replacement) in updates {
            let bar_path = ["bar", name, "capsule_group"];
            let monitor_path;
            let path: &[&str] = if let Some(selector) = selector {
                monitor_path = ["bar", name, "monitor", selector, "capsule_group"];
                &monitor_path
            } else {
                &bar_path
            };
            if let Some(replacement) = replacement {
                let (key, parent) = path
                    .split_last()
                    .expect("capsule group path contains a key");
                ensure_path(candidate, parent).insert((*key).into(), replacement);
            } else {
                self.erase(candidate, path);
            }
        }
    }
}

pub fn validate_override_diagnostics<'a>(
    baseline: &Diagnostics,
    candidate: &'a Diagnostics,
) -> Result<(), &'a Diagnostic> {
    if let Some(error) = document_error(candidate) {
        return Err(error);
    }
    let introduced = candidate.entries.iter().find(|error| {
        error.severity == Severity::Error
            && !baseline.entries.iter().any(|known| {
                error.severity == known.severity
                    && error.recovery_scope == known.recovery_scope
                    && error.code == known.code
                    && error.path == known.path
                    && error.message == known.message
                    && error.owner_path == known.owner_path
            })
    });
    introduced.map_or(Ok(()), Err)
}

pub fn write_overrides_to_file(path: &Path, table: &Table) -> Result<String, String> {
    let text = toml::to_string(table).map_err(|error| error.to_string())?;
    write_text_file_atomic(path, &text, Some(0o600), AtomicWriteFallback::None)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(text)
}

pub fn mark_setup_wizard_completed(path: &Path) -> io::Result<()> {
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn document_error(diagnostics: &Diagnostics) -> Option<&Diagnostic> {
    diagnostics.entries.iter().find(|entry| {
        entry.severity == Severity::Error && entry.recovery_scope == RecoveryScope::Document
    })
}

fn presence_is_semantic(path: &[&str]) -> bool {
    matches!(
        path,
        ["widget", _, "type"]
            | ["location", "custom_schedule"]
            | ["bar", _, "monitor", _, "start" | "center" | "end"]
    )
}

fn source_name(value: &Value) -> Option<&str> {
    string_at(value.as_table()?, "name")
}

fn set_bar_order<'a>(table: &mut Table, order: impl IntoIterator<Item = &'a str>) {
    ensure_table(table, "bar").insert("order".into(), strings(order));
}

fn bar_names(config: &Config) -> impl Iterator<Item = &str> {
    config.bars.iter().map(|bar| bar.name.as_str())
}

fn find_bar<'a>(config: &'a Config, name: &str) -> Option<&'a BarConfig> {
    config.bars.iter().find(|bar| bar.name == name)
}

fn find_monitor<'a>(bar: &'a BarConfig, selector: &str) -> Option<&'a BarMonitorOverride> {
    bar.monitor_overrides
        .iter()
        .find(|monitor| monitor.r#match == selector)
}

fn find_group<'a>(
    groups: &'a [BarCapsuleGroupStyle],
    id: &str,
) -> Option<&'a BarCapsuleGroupStyle> {
    groups.iter().find(|group| group.id == id)
}

fn string_at<'a>(table: &'a Table, key: &str) -> Option<&'a str> {
    table.get(key)?.as_str()
}

fn node_at<'a>(root: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let (key, parents) = path.split_last()?;
    table_at(root, parents)?.get(*key)
}

fn table_at<'a>(mut table: &'a Table, path: &[&str]) -> Option<&'a Table> {
    for &key in path {
        table = table.get(key)?.as_table()?;
    }
    Some(table)
}

fn ensure_path<'a>(mut table: &'a mut Table, path: &[&str]) -> &'a mut Table {
    for &key in path {
        table = ensure_table(table, key);
    }
    table
}

fn ensure_table<'a>(parent: &'a mut Table, key: &str) -> &'a mut Table {
    let slot = parent
        .entry(key)
        .or_insert_with(|| Value::Table(Table::new()));
    if !slot.is_table() {
        *slot = Value::Table(Table::new());
    }
    let Value::Table(table) = slot else {
        unreachable!();
    };
    table
}

fn remove_path(root: &mut Table, path: &[&str], preserve_depth: usize) -> Option<Value> {
    let (&key, tail) = path.split_first()?;
    if tail.is_empty() {
        return root.remove(key);
    }
    let child = root.get_mut(key)?.as_table_mut()?;
    let value = remove_path(child, tail, preserve_depth.saturating_sub(1))?;
    if child.is_empty() && preserve_depth == 0 {
        root.remove(key);
    }
    Some(value)
}

fn erase_path(root: &mut Table, path: &[&str], preserve_depth: usize) -> bool {
    remove_path(root, path, preserve_depth).is_some()
}

fn rename_table(overrides: &Table, old: &[&str], new: &[&str]) -> Result<Table, String> {
    let (new_key, new_parent) = new.split_last().ok_or("invalid empty setting path")?;
    if new.starts_with(old) || table_at(overrides, old).is_none() {
        return Err("source table is missing or destination is inside it".into());
    }
    if node_at(overrides, new).is_some() {
        return Err("destination already exists".into());
    }
    let mut next = overrides.clone();
    let source = remove_path(&mut next, old, 0).ok_or("source table is missing")?;
    ensure_path(&mut next, new_parent).insert((*new_key).into(), source);
    Ok(next)
}

fn capsule_group_scopes(bars: &Table) -> impl Iterator<Item = (&str, Option<&str>)> {
    bars.iter()
        .filter_map(|(name, value)| Some((name.as_str(), value.as_table()?)))
        .flat_map(|(name, bar)| {
            let bar_scope = bar.contains_key("capsule_group").then_some((name, None));
            let monitors = bar
                .get("monitor")
                .and_then(Value::as_table)
                .into_iter()
                .flatten();
            bar_scope
                .into_iter()
                .chain(monitors.filter_map(move |(selector, value)| {
                    value
                        .as_table()?
                        .contains_key("capsule_group")
                        .then_some((name, Some(selector.as_str())))
                }))
        })
}

struct BarLane<'a> {
    scope: &'a [&'a str],
    bar: &'a str,
    monitor: Option<&'a str>,
    key: &'a str,
}

struct LaneContent<'a> {
    widgets: &'a [String],
    groups: &'a [BarCapsuleGroupStyle],
}

impl<'a> BarLane<'a> {
    fn from_path(path: &'a [&'a str]) -> Option<Self> {
        let (&key, scope) = path.split_last()?;
        if !matches!(key, "start" | "center" | "end") {
            return None;
        }
        let (bar, monitor) = match scope {
            ["bar", bar] => (*bar, None),
            ["bar", bar, "monitor", selector] => (*bar, Some(*selector)),
            _ => return None,
        };
        Some(Self {
            scope,
            bar,
            monitor,
            key,
        })
    }

    fn group_path(&self) -> Vec<&'a str> {
        self.scope
            .iter()
            .copied()
            .chain(["capsule_group"])
            .collect()
    }

    fn content<'c>(&self, config: &'c Config) -> Option<LaneContent<'c>> {
        let bar = find_bar(config, self.bar)?;
        let monitor = match self.monitor {
            Some(selector) => Some(find_monitor(bar, selector)?),
            None => None,
        };
        let (widgets, overriding) = match self.key {
            "start" => (
                &bar.start_widgets,
                monitor.and_then(|m| m.start_widgets.as_deref()),
            ),
            "center" => (
                &bar.center_widgets,
                monitor.and_then(|m| m.center_widgets.as_deref()),
            ),
            _ => (
                &bar.end_widgets,
                monitor.and_then(|m| m.end_widgets.as_deref()),
            ),
        };
        Some(LaneContent {
            widgets: overriding.unwrap_or(widgets),
            groups: monitor
                .and_then(|monitor| monitor.widget_capsule_groups.as_deref())
                .unwrap_or(&bar.widget_capsule_groups),
        })
    }

    fn content_equal(&self, a: &Config, b: &Config) -> bool {
        match (self.content(a), self.content(b)) {
            (Some(a), Some(b)) => {
                a.widgets == b.widgets
                    && a.widgets.iter().all(|entry| {
                        let id = capsule_group_token_id(entry);
                        id.is_empty() || find_group(a.groups, id) == find_group(b.groups, id)
                    })
            }
            (None, None) => true,
            _ => false,
        }
    }
}
