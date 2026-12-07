use std::collections::BTreeSet;
use std::mem;

use toml::{Table, Value};

use crate::schema::{Diagnostics, SourceOrigin};

pub const CONFIG_VERSION_KEY: &str = "config_version";
pub const LEGACY_CONFIG_REMINDER_INTERVAL_SECONDS: i64 = 3 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug)]
pub struct ConfigMigration {
    pub to_version: i32,
    pub summary: &'static str,
    pub apply: fn(&mut Table, &Table, &mut Diagnostics),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LegacyConfigIssue {
    pub migration_version: i32,
    pub path: String,
    pub message: String,
    pub origin: SourceOrigin,
}

pub type LegacyConfigIssues = Vec<LegacyConfigIssue>;

enum Report<'a> {
    Sidecar(&'a mut Diagnostics),
    Legacy(i32, &'a mut LegacyConfigIssues),
}

impl Report<'_> {
    fn change(&mut self, path: impl Into<String>, message: impl Into<String>) {
        match self {
            Self::Sidecar(diag) => diag.warn(path.into(), message.into()),
            Self::Legacy(version, issues) => issues.push(LegacyConfigIssue {
                migration_version: *version,
                path: path.into(),
                message: message.into(),
                origin: SourceOrigin::default(),
            }),
        }
    }

    fn different(&mut self, path: impl Into<String>, sidecar: &str, legacy: &str) {
        let message = if matches!(self, Self::Sidecar(_)) {
            sidecar
        } else {
            legacy
        };
        self.change(path, message);
    }
}

#[derive(Clone, Copy)]
enum LegacyRule {
    Always,
    WithoutSidecarTimes,
    SidecarOnly,
}

macro_rules! migrations {
    ($($version:literal => $transform:ident, $rule:ident, $summary:literal;)+) => {
        const MIGRATIONS: &[ConfigMigration] = &[$(
            ConfigMigration {
                to_version: $version,
                summary: $summary,
                apply: |root, base, diag| $transform(root, Some(base), &mut Report::Sidecar(diag)),
            },
        )+];

        pub fn sidecar_sets_times(sidecar: Option<&Table>) -> bool {
            sidecar
                .and_then(|root| table_at(root, &["location"]))
                .is_some_and(|location| location.contains_key("sunset") || location.contains_key("sunrise"))
        }

        pub fn normalize_with_sidecar_times(
            root: &mut Table,
            issues: &mut LegacyConfigIssues,
            has_sidecar_times: bool,
        ) {
            $(
                let apply = match LegacyRule::$rule {
                    LegacyRule::Always => true,
                    LegacyRule::WithoutSidecarTimes => !has_sidecar_times,
                    LegacyRule::SidecarOnly => false,
                };
                if apply {
                    $transform(root, None, &mut Report::Legacy($version, issues));
                }
            )+
        }

        pub fn normalize_legacy_config(root: &mut Table, issues: &mut LegacyConfigIssues, sidecar: Option<&Table>) {
            normalize_with_sidecar_times(root, issues, sidecar_sets_times(sidecar));
        }
    };
}

migrations! {
    1 => migrate_negative_bar_radii, Always, "bar: migrate negative corner radii";
    2 => migrate_custom_schedule, WithoutSidecarTimes, "location: opt legacy sunset/sunrise schedules into custom_schedule";
    3 => migrate_widget_actions, Always, "bar: move middle_click_opens_widget_settings to widget gesture actions";
    4 => migrate_widget_gesture_settings, Always, "widget: move enable_scroll and cycle_command to gesture actions";
    5 => migrate_remaining_widget_gestures, Always, "widget: move scroll_step and primary_click to gesture actions";
    6 => migrate_custom_button_commands, Always, "widget: move custom_button commands to gesture actions";
    7 => migrate_dead_zone_actions, Always, "bar: move dead zone commands to gesture actions";
    8 => migrate_login_box, Always, "lockscreen: drop removed login box show_password_hint setting";
    9 => migrate_sysmon_presentation, Always, "widget: migrate sysmon presentation settings";
    10 => migrate_keyboard_layout_show_glyph, Always, "widget: rename keyboard layout show_icon to show_glyph";
    11 => migrate_workspaces_display, Always, "widget: split workspaces display into label_source and show_labels";
    12 => migrate_keyboard_layout_custom_labels, Always, "keyboard layout: move custom labels to shell configuration";
    13 => migrate_plugin_auto_update_mode, Always, "plugins: migrate boolean auto-update to source scope";
    14 => migrate_calendar_event_formats, Always, "calendar: move event formats to calendar configuration";
    15 => migrate_dock_monitor_allow_list, Always, "dock: migrate monitor allow-list to per-monitor enabled overrides";
    16 => migrate_palette_role_names, Always, "theme: rename surface_variant and outline palette roles";
    17 => migrate_settings_custom_schedule, SidecarOnly, "location: make the custom_schedule implied by settings sunset/sunrise explicit";
    18 => migrate_workspaces_monitors, Always, "widget: replace workspaces show_all_outputs with monitors";
    19 => migrate_app_icon_colorization, Always, "icons: split global app icon colorization into component settings";
    20 => migrate_circular_avatar, Always, "shell: move circular_avatar from Control Center to shared avatar settings";
    21 => migrate_drop_removed_cloud_flags, Always, "shell: drop removed offline_mode, telemetry_enabled, and external_ip_enabled settings";
}

pub fn config_migrations() -> &'static [ConfigMigration] {
    MIGRATIONS
}

pub fn current_config_version() -> i32 {
    MIGRATIONS
        .last()
        .map_or(0, |migration| migration.to_version)
}

pub fn stored_config_version(root: &Table, diag: &mut Diagnostics) -> Option<i32> {
    let Some(value) = root.get(CONFIG_VERSION_KEY) else {
        return Some(0);
    };
    let Some(version) = value
        .as_integer()
        .and_then(|value| i32::try_from(value).ok())
        .filter(|&value| value >= 0)
    else {
        diag.fatal_with_code(
            CONFIG_VERSION_KEY,
            "expected a non-negative integer",
            "config.version.invalid",
        );
        return None;
    };
    let supported = current_config_version();
    if version > supported {
        diag.fatal_with_code(
            CONFIG_VERSION_KEY,
            format!("version {version} is newer than supported version {supported}"),
            "config.version.unsupported",
        );
        return None;
    }
    Some(version)
}

pub fn apply_pending_config_migrations(
    root: &mut Table,
    base: &Table,
    stored_version: i32,
    diag: &mut Diagnostics,
) -> i32 {
    apply_pending_config_migrations_with(root, base, stored_version, diag, MIGRATIONS)
}

pub fn apply_pending_config_migrations_with(
    root: &mut Table,
    base: &Table,
    stored_version: i32,
    diag: &mut Diagnostics,
    migrations: &[ConfigMigration],
) -> i32 {
    let mut applied = stored_version;
    for migration in migrations
        .iter()
        .filter(|migration| migration.to_version > stored_version)
    {
        (migration.apply)(root, base, diag);
        applied = migration.to_version;
    }
    applied
}

fn table_at<'a>(mut table: &'a Table, path: &[&str]) -> Option<&'a Table> {
    for key in path {
        table = table.get(*key)?.as_table()?;
    }
    Some(table)
}

fn ensure_path<'a>(mut table: &'a mut Table, path: &[&str]) -> Option<&'a mut Table> {
    for key in path {
        table = table
            .entry(*key)
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()?;
    }
    Some(table)
}

fn update_table(parent: &mut Table, key: &str, update: impl FnOnce(&mut Table)) {
    if let Some(table) = parent.get_mut(key).and_then(Value::as_table_mut) {
        update(table);
    } else {
        let mut table = Table::new();
        update(&mut table);
        parent.insert(key.into(), Value::Table(table));
    }
}

fn insert_default(table: &mut Table, key: &str, value: impl FnOnce() -> Value) {
    if !table.contains_key(key) {
        table.insert(key.into(), value());
    }
}

fn tables_mut(table: &mut Table) -> impl Iterator<Item = (&str, &mut Table)> {
    table
        .iter_mut()
        .filter_map(|(name, node)| Some((name.as_str(), node.as_table_mut()?)))
}

fn widgets_mut(root: &mut Table) -> impl Iterator<Item = (&str, &mut Table)> {
    root.get_mut("widget")
        .and_then(Value::as_table_mut)
        .into_iter()
        .flat_map(tables_mut)
}

fn widget_type<'a>(name: &'a str, widget: &'a Table) -> &'a str {
    widget.get("type").and_then(Value::as_str).unwrap_or(name)
}

fn for_each_bar(root: &mut Table, mut visit: impl FnMut(&mut Table, &str)) {
    let Some(bars) = root.get_mut("bar").and_then(Value::as_table_mut) else {
        return;
    };
    for (name, bar) in tables_mut(bars) {
        let path = format!("bar.{name}");
        visit(bar, &path);
        if let Some(monitors) = bar.get_mut("monitor").and_then(Value::as_table_mut) {
            for (name, monitor) in tables_mut(monitors) {
                visit(monitor, &format!("{path}.monitor.{name}"));
            }
        }
    }
}

fn migrate_negative_bar_radii(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    const KEYS: [&str; 5] = [
        "radius",
        "radius_top_left",
        "radius_top_right",
        "radius_bottom_left",
        "radius_bottom_right",
    ];
    for_each_bar(root, |bar, path| {
        let mut changed = false;
        for key in KEYS {
            if let Some(Value::Integer(radius)) = bar.get_mut(key) {
                if *radius < 0 {
                    *radius = radius.saturating_neg().min(500);
                    changed = true;
                    report.different(
                        format!("{path}.{key}"),
                        "migrated negative corner radii to concave_edge_corners",
                        "negative corner radii are deprecated; use positive radii and concave_edge_corners = true",
                    );
                }
            }
        }
        if changed {
            bar.insert("concave_edge_corners".into(), true.into());
        }
    });
}

fn implies_custom_schedule(location: &Table, base: Option<&Table>) -> bool {
    let get = |key: &str| {
        location
            .get(key)
            .or_else(|| base.and_then(|base| base.get(key)))
    };
    let has_text = |key| {
        get(key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    };
    let has_number = |key| matches!(get(key), Some(Value::Integer(_) | Value::Float(_)));
    get("custom_schedule").is_none()
        && has_text("sunset")
        && has_text("sunrise")
        && get("auto_locate").and_then(Value::as_bool) != Some(true)
        && !has_text("address")
        && !(has_number("latitude") && has_number("longitude"))
}

fn migrate_custom_schedule(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    if let Some(location) = root.get_mut("location").and_then(Value::as_table_mut) {
        if implies_custom_schedule(location, None) {
            location.insert("custom_schedule".into(), true.into());
            report.different(
                "location.sunset",
                "sunset/sunrise now require custom_schedule; enabled it to keep the schedule",
                "sunset/sunrise no longer schedule on their own; set custom_schedule = true",
            );
        }
    }
}

fn migrate_settings_custom_schedule(
    root: &mut Table,
    base: Option<&Table>,
    report: &mut Report<'_>,
) {
    if let Some(location) = root.get_mut("location").and_then(Value::as_table_mut) {
        if (location.contains_key("sunset") || location.contains_key("sunrise"))
            && implies_custom_schedule(
                location,
                base.and_then(|base| table_at(base, &["location"])),
            )
        {
            location.insert("custom_schedule".into(), true.into());
            report.change("location.sunset", "settings sunset/sunrise now require custom_schedule; enabled it to keep the schedule");
        }
    }
}

fn bind_action(owner: &mut Table, gesture: &str, action: impl FnOnce() -> String) {
    update_table(owner, "actions", |actions| {
        insert_default(actions, gesture, || Value::String(action()))
    });
}

fn migrate_widget_actions(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    let Some(setting) = root
        .get_mut("shell")
        .and_then(Value::as_table_mut)
        .and_then(|shell| shell.remove("middle_click_opens_widget_settings"))
    else {
        return;
    };
    report.different(
        "shell.middle_click_opens_widget_settings",
        "middle_click_opens_widget_settings is now the `middle` widget gesture binding",
        "middle_click_opens_widget_settings is now the `middle` bar widget gesture binding",
    );
    if setting.as_bool() == Some(false) {
        update_table(root, "bar", |bars| {
            if bars.is_empty() {
                bars.insert("default".into(), Value::Table(Table::new()));
            }
            for (_, bar) in tables_mut(bars) {
                bind_action(bar, "middle", || "none".into());
            }
        });
    }
}

fn migrate_scroll_gate(widget: &mut Table, path: &str, report: &mut Report<'_>) {
    if let Some(setting) = widget.remove("enable_scroll") {
        if setting.as_bool() == Some(false) {
            bind_action(widget, "scroll_up", || "none".into());
            bind_action(widget, "scroll_down", || "none".into());
        }
        report.change(
            format!("{path}.enable_scroll"),
            "enable_scroll is now the scroll_up/scroll_down gesture bindings",
        );
    }
}

fn migrate_widget_gesture_settings(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        match widget_type(name, widget) {
            "workspaces" | "taskbar" | "power_profile" => {
                migrate_scroll_gate(widget, &format!("widget.{name}"), report)
            }
            "keyboard_layout" => {
                if let Some(command) = widget.remove("cycle_command") {
                    if let Value::String(command) = command {
                        if !command.is_empty() {
                            bind_action(widget, "left", || format!("exec {command}"));
                        }
                    }
                    report.change(
                        format!("widget.{name}.cycle_command"),
                        "cycle_command is now the left gesture binding",
                    );
                }
            }
            _ => {}
        }
    }
}

fn migrate_remaining_widget_gestures(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        let verbs = match widget_type(name, widget) {
            "brightness" => Some(("brightness-up", "brightness-down")),
            "volume" if widget.get("device").and_then(Value::as_str) == Some("input") => {
                Some(("mic-volume-up", "mic-volume-down"))
            }
            "volume" => Some(("volume-up", "volume-down")),
            "media" => None,
            "screenshot" => {
                if let Some(primary) = widget.remove("primary_click") {
                    if primary.as_str() == Some("fullscreen") {
                        bind_action(widget, "left", || "screenshot-fullscreen".into());
                    }
                    report.change(
                        format!("widget.{name}.primary_click"),
                        "primary_click is now the left gesture binding",
                    );
                }
                continue;
            }
            _ => continue,
        };
        let path = format!("widget.{name}");
        migrate_scroll_gate(widget, &path, report);
        if let Some((up, down)) = verbs {
            if let Some(step) = widget.remove("scroll_step") {
                if let Some(step) = step.as_integer().filter(|&step| step != 5) {
                    bind_action(widget, "scroll_up", || format!("{up} {step}%"));
                    bind_action(widget, "scroll_down", || format!("{down} {step}%"));
                }
                report.change(
                    format!("{path}.scroll_step"),
                    "scroll_step is now the step argument of the scroll gesture bindings",
                );
            }
        }
    }
}

fn migrate_commands(owner: &mut Table, path: &str, gesture_word: &str, report: &mut Report<'_>) {
    const BINDINGS: [(&str, &str); 5] = [
        ("command", "left"),
        ("right_command", "right"),
        ("middle_command", "middle"),
        ("scroll_up_command", "scroll_up"),
        ("scroll_down_command", "scroll_down"),
    ];
    for (key, gesture) in BINDINGS {
        if let Some(command) = owner.remove(key) {
            if let Some(command) = command.as_str().filter(|command| !command.is_empty()) {
                bind_action(owner, gesture, || format!("exec {command}"));
            }
            report.change(
                format!("{path}.{key}"),
                format!("{key} is now the {gesture}{gesture_word} binding"),
            );
        }
    }
}

fn migrate_custom_button_commands(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        if widget_type(name, widget) == "custom_button" {
            let path = format!("widget.{name}");
            migrate_scroll_gate(widget, &path, report);
            migrate_commands(widget, &path, " gesture", report);
        }
    }
}

fn migrate_dead_zone_actions(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for_each_bar(root, |bar, path| {
        if let Some(dead_zone) = bar.get_mut("dead_zone").and_then(Value::as_table_mut) {
            migrate_commands(dead_zone, &format!("{path}.dead_zone"), "", report);
        }
    });
}

fn migrate_login_box(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    let Some(widgets) = root
        .get_mut("lockscreen_widgets")
        .and_then(Value::as_table_mut)
        .and_then(|section| section.get_mut("widget"))
        .and_then(Value::as_table_mut)
    else {
        return;
    };
    for (id, widget) in tables_mut(widgets) {
        if (widget.get("type").and_then(Value::as_str) == Some("login_box")
            || id.starts_with("lockscreen-login-box@"))
            && widget
                .get_mut("settings")
                .and_then(Value::as_table_mut)
                .and_then(|settings| settings.remove("show_password_hint"))
                .is_some()
        {
            report.change(
                format!("lockscreen_widgets.widget.{id}.settings.show_password_hint"),
                "removed deprecated show_password_hint",
            );
        }
    }
}

fn rename_bool(widget: &mut Table, old: &str, new: &str) -> bool {
    if let Some(value) = widget.get(old).and_then(Value::as_bool) {
        widget.remove(old);
        insert_default(widget, new, || value.into());
        true
    } else {
        false
    }
}

fn migrate_sysmon_presentation(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        if widget_type(name, widget) != "sysmon" {
            continue;
        }
        if rename_bool(widget, "show_icon", "show_glyph") {
            report.change(
                format!("widget.{name}.show_icon"),
                "show_icon is now show_glyph",
            );
        }
        let display = match widget.get("display").and_then(Value::as_str) {
            Some("text") => Some(("none", Some(true))),
            Some("none") => Some(("none", Some(false))),
            Some(_) => Some(("", None)),
            None => None,
        };
        if let Some((alias, _)) = display {
            if let Some(value) = widget.remove("display") {
                insert_default(widget, "visualization", || {
                    if alias.is_empty() {
                        value
                    } else {
                        alias.into()
                    }
                });
            }
            report.change(
                format!("widget.{name}.display"),
                "display is now visualization and show_value",
            );
        }
        if let Some(label) = widget.get("show_label").and_then(Value::as_bool) {
            widget.remove("show_label");
            insert_default(widget, "show_value", || {
                display.and_then(|(_, show)| show).unwrap_or(label).into()
            });
            report.change(
                format!("widget.{name}.show_label"),
                "show_label is now show_value",
            );
        } else if let Some((_, show)) = display {
            insert_default(widget, "show_value", || show.unwrap_or(true).into());
        }
    }
}

fn migrate_keyboard_layout_show_glyph(
    root: &mut Table,
    _: Option<&Table>,
    report: &mut Report<'_>,
) {
    for (name, widget) in widgets_mut(root) {
        if widget_type(name, widget) == "keyboard_layout"
            && rename_bool(widget, "show_icon", "show_glyph")
        {
            report.different(
                format!("widget.{name}.show_icon"),
                "migrated keyboard layout show_icon to show_glyph",
                "keyboard layout show_icon is now show_glyph",
            );
        }
    }
}

fn migrate_workspaces_display(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        if widget_type(name, widget) != "workspaces" {
            continue;
        }
        match widget.get("display").and_then(Value::as_str) {
            Some("none") => {
                widget.remove("display");
                insert_default(widget, "show_labels", || false.into());
            }
            Some("id" | "name") => {
                if let Some(display) = widget.remove("display") {
                    insert_default(widget, "label_source", || display);
                }
            }
            _ => continue,
        }
        report.different(
            format!("widget.{name}.display"),
            "migrated workspaces display to label_source/show_labels",
            "workspaces display is now label_source and show_labels",
        );
    }
}

fn migrate_keyboard_layout_custom_labels(
    root: &mut Table,
    _: Option<&Table>,
    report: &mut Report<'_>,
) {
    let Some(mut nodes) = root.remove("widget") else {
        return;
    };
    if let Some(widgets) = nodes.as_table_mut() {
        for (name, widget) in tables_mut(widgets) {
            if widget_type(name, widget) != "keyboard_layout"
                || table_at(widget, &["custom_labels"]).is_none()
            {
                continue;
            }
            let Some(target) = ensure_path(root, &["shell", "keyboard_layout", "custom_labels"])
            else {
                break;
            };
            let Some(Value::Table(labels)) = widget.remove("custom_labels") else {
                continue;
            };
            let mut conflict = false;
            for (layout, label) in labels {
                if label.is_str() {
                    if let Some(existing) = target.get(&layout) {
                        conflict |= existing != &label;
                    } else {
                        target.insert(layout, label);
                    }
                }
            }
            let (sidecar, legacy) = if conflict {
                (
                    "moved custom_labels to shell.keyboard_layout.custom_labels; kept conflicting canonical labels",
                    "keyboard layout custom_labels moved to shell.keyboard_layout.custom_labels; conflicting canonical labels were kept",
                )
            } else {
                (
                    "moved custom_labels to shell.keyboard_layout.custom_labels",
                    "keyboard layout custom_labels moved to shell.keyboard_layout.custom_labels",
                )
            };
            report.different(format!("widget.{name}.custom_labels"), sidecar, legacy);
        }
    }
    root.insert("widget".into(), nodes);
}

fn migrate_plugin_auto_update_mode(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    if let Some(value @ Value::Boolean(_)) = root
        .get_mut("plugins")
        .and_then(Value::as_table_mut)
        .and_then(|plugins| plugins.get_mut("auto_update"))
    {
        let mode = if value.as_bool() == Some(true) {
            "all"
        } else {
            "none"
        };
        *value = mode.into();
        let message = if matches!(report, Report::Sidecar(_)) {
            format!("migrated boolean plugin auto-update setting to \"{mode}\"")
        } else {
            format!("boolean plugin auto-update is deprecated; use \"{mode}\"")
        };
        report.change("plugins.auto_update", message);
    }
}

fn migrate_calendar_event_formats(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    if table_at(root, &["control_center", "calendar"]).is_none()
        || ensure_path(root, &["calendar"]).is_none()
    {
        return;
    }
    for key in ["event_date_format", "event_time_format"] {
        let old = root
            .get_mut("control_center")
            .and_then(Value::as_table_mut)
            .and_then(|cc| cc.get_mut("calendar"))
            .and_then(Value::as_table_mut)
            .and_then(|table| table.remove(key));
        if let (Some(value), Some(calendar)) =
            (old, root.get_mut("calendar").and_then(Value::as_table_mut))
        {
            let conflict = calendar.contains_key(key);
            insert_default(calendar, key, || value);
            let (sidecar, legacy) = if conflict {
                (
                    "moved event format to calendar configuration; kept the existing canonical value",
                    "event format is deprecated; move it to [calendar] and keep the existing canonical value",
                )
            } else {
                (
                    "moved event format to calendar configuration",
                    "event format is deprecated; move it to [calendar]",
                )
            };
            report.different(format!("control_center.calendar.{key}"), sidecar, legacy);
        }
    }
}

fn seed_dock_monitors(dock: &mut Table, selectors: &[Value]) -> Option<()> {
    let monitors = ensure_path(dock, &["monitor"])?;
    for selector in selectors
        .iter()
        .filter_map(Value::as_str)
        .filter(|selector| !selector.is_empty())
    {
        let monitor = ensure_path(monitors, &[selector])?;
        insert_default(monitor, "enabled", || true.into());
    }
    dock.insert("enabled".into(), false.into());
    Some(())
}

fn migrate_dock_monitor_allow_list(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    let Some(dock) = root.get_mut("dock").and_then(Value::as_table_mut) else {
        return;
    };
    if !dock
        .get("monitors")
        .and_then(Value::as_array)
        .is_some_and(|array| array.iter().all(Value::is_str))
    {
        return;
    }
    if let Some(Value::Array(selectors)) = dock.remove("monitors") {
        if !selectors.is_empty()
            && dock.get("enabled").and_then(Value::as_bool) == Some(true)
            && seed_dock_monitors(dock, &selectors).is_none()
        {
            dock.insert("monitors".into(), Value::Array(selectors));
            return;
        }
        report.different(
            "dock.monitors",
            "migrated dock monitor allow-list to per-monitor enabled overrides",
            "dock monitors is deprecated; use per-monitor enabled overrides",
        );
    }
}

fn rename_palette_roles(value: &mut Value, path: &mut String, report: &mut Report<'_>) {
    use std::fmt::Write;

    let prefix = path.len();
    match value {
        Value::Table(table) => {
            for (key, value) in table {
                if key != "variant" {
                    path.push('.');
                    path.push_str(key);
                    rename_palette_roles(value, path, report);
                    path.truncate(prefix);
                }
            }
        }
        Value::Array(array) => {
            for (index, value) in array.iter_mut().enumerate() {
                let _ = write!(path, "[{index}]");
                rename_palette_roles(value, path, report);
                path.truncate(prefix);
            }
        }
        Value::String(value) => {
            let token = value.trim_matches(|ch: char| ch.is_ascii_whitespace());
            let renamed = if token.eq_ignore_ascii_case("surface_variant") {
                "surface_container"
            } else if token.eq_ignore_ascii_case("outline") {
                "outline_variant"
            } else {
                return;
            };
            let previous = mem::replace(value, renamed.into());
            let message = if matches!(report, Report::Sidecar(_)) {
                format!("migrated palette role \"{previous}\" to \"{renamed}\"")
            } else {
                format!("palette role \"{previous}\" is now \"{renamed}\"")
            };
            report.change(path.as_str(), message);
        }
        _ => {}
    }
}

fn migrate_palette_role_names(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    let mut path = String::new();
    for (key, value) in root {
        if key != "theme" {
            path.push_str(key);
            rename_palette_roles(value, &mut path, report);
            path.clear();
        }
    }
}

fn migrate_workspaces_monitors(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    for (name, widget) in widgets_mut(root) {
        if widget_type(name, widget) != "workspaces" {
            continue;
        }
        if let Some(all) = widget.get("show_all_outputs").and_then(Value::as_bool) {
            widget.remove("show_all_outputs");
            if all {
                insert_default(widget, "monitors", || Value::Array(vec!["*".into()]));
            }
            report.different(
                format!("widget.{name}.show_all_outputs"),
                "migrated workspaces show_all_outputs to monitors",
                "workspaces show_all_outputs is now monitors; true becomes monitors = [\"*\"]",
            );
        }
    }
}

fn migrate_app_icon_colorization(root: &mut Table, base: Option<&Table>, report: &mut Report<'_>) {
    fn seed(root: &mut Table, base: Option<&Table>, path: &[&str], key: &str, enabled: bool) {
        if base
            .and_then(|base| table_at(base, path))
            .is_some_and(|table| table.contains_key(key))
        {
            return;
        }
        if let Some(table) = ensure_path(root, path) {
            insert_default(table, key, || enabled.into());
        }
    }

    let Some(shell) = root.get_mut("shell").and_then(Value::as_table_mut) else {
        return;
    };
    let Some(enabled) = shell.get("app_icon_colorize").and_then(Value::as_bool) else {
        return;
    };
    shell.remove("app_icon_colorize");
    for path in [
        &["dock"][..],
        &["shell", "launcher"],
        &["shell", "window_switcher"],
        &["notification"],
        &["audio"],
    ] {
        seed(root, base, path, "colorize_icons", enabled);
    }
    for key in ["screen_time_colorize_icons", "polkit_colorize_icons"] {
        seed(root, base, &["shell"], key, enabled);
    }

    const TYPES: [&str; 4] = ["workspaces", "taskbar", "tray", "active_window"];
    let mut names: BTreeSet<String> = TYPES.into_iter().map(String::from).collect();
    for source in [base, Some(&*root)].into_iter().flatten() {
        if let Some(widgets) = table_at(source, &["widget"]) {
            names.extend(widgets.keys().cloned());
        }
    }
    for name in names {
        let base_type = base
            .and_then(|base| table_at(base, &["widget", &name]))
            .and_then(|widget| widget.get("type"))
            .and_then(Value::as_str)
            .unwrap_or(&name);
        let explicit_type =
            table_at(root, &["widget", &name]).and_then(|widget| widget.get("type"));
        let widget_type = match explicit_type {
            Some(Value::String(value)) => value,
            None => base_type,
            _ => continue,
        };
        if TYPES.contains(&widget_type) {
            seed(root, base, &["widget", &name], "colorize_icons", enabled);
        }
    }
    report.different(
        "shell.app_icon_colorize",
        "migrated global app icon colorization to component colorize_icons settings",
        "app_icon_colorize is now colorize_icons in each component's settings",
    );
}

fn migrate_circular_avatar(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    if !table_at(root, &["control_center"]).is_some_and(|cc| cc.contains_key("circular_avatar"))
        || ensure_path(root, &["shell"]).is_none()
    {
        return;
    }
    let value = root
        .get_mut("control_center")
        .and_then(Value::as_table_mut)
        .and_then(|cc| cc.remove("circular_avatar"));
    if let (Some(value), Some(shell)) = (value, root.get_mut("shell").and_then(Value::as_table_mut))
    {
        if shell.contains_key("circular_avatar") {
            report.change(
                "control_center.circular_avatar",
                "removed control_center.circular_avatar; kept existing shell.circular_avatar",
            );
        } else {
            shell.insert("circular_avatar".into(), value);
            report.different(
                "control_center.circular_avatar",
                "migrated control_center.circular_avatar to shell.circular_avatar",
                "control_center.circular_avatar moved to shell.circular_avatar",
            );
        }
    }
}

fn migrate_drop_removed_cloud_flags(root: &mut Table, _: Option<&Table>, report: &mut Report<'_>) {
    if root.remove("offline_mode").is_some() {
        report.change("offline_mode", "removed deprecated offline_mode");
    }
    if let Some(shell) = root.get_mut("shell").and_then(Value::as_table_mut) {
        for key in ["offline_mode", "telemetry_enabled", "external_ip_enabled"] {
            if shell.remove(key).is_some() {
                report.change(format!("shell.{key}"), format!("removed deprecated {key}"));
            }
        }
    }
}

fn stable_issue_hash(version: i32, path: &str) -> u64 {
    const OFFSET: u64 = 14695981039346656037;
    const PRIME: u64 = 1099511628211;
    version
        .to_string()
        .bytes()
        .chain(*b":")
        .chain(path.bytes())
        .fold(OFFSET, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(PRIME)
        })
}

pub fn legacy_config_issue_fingerprint(issues: &[LegacyConfigIssue]) -> String {
    use std::fmt::Write;

    let hashes: BTreeSet<_> = issues
        .iter()
        .map(|issue| stable_issue_hash(issue.migration_version, &issue.path))
        .collect();
    let mut fingerprint = String::with_capacity(hashes.len().saturating_mul(17).saturating_sub(1));
    for hash in hashes {
        if !fingerprint.is_empty() {
            fingerprint.push(',');
        }
        let _ = write!(fingerprint, "{hash:016x}");
    }
    fingerprint
}

pub fn legacy_config_fingerprint_has_new_issues(current: &str, previous: &str) -> bool {
    let previous: BTreeSet<_> = previous
        .split(',')
        .filter(|entry| !entry.is_empty())
        .collect();
    current
        .split(',')
        .any(|entry| !entry.is_empty() && !previous.contains(entry))
}

pub fn legacy_config_reminder_interval_elapsed(
    now_epoch_seconds: i64,
    previous_epoch_seconds: i64,
) -> bool {
    previous_epoch_seconds > now_epoch_seconds
        || now_epoch_seconds.saturating_sub(previous_epoch_seconds)
            >= LEGACY_CONFIG_REMINDER_INTERVAL_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_gesture_precedence_and_palette_exemptions() -> Result<(), toml::de::Error> {
        let mut root: Table = r#"
            [widget.volume]
            device = "input"
            enable_scroll = false
            scroll_step = 10
            actions = { scroll_up = "exec kept" }
            [widget.ops]
            type = "custom_button"
            right_command = "true"
            variant = "outline"
            color = " Outline "
            [theme]
            sample = "outline"
        "#
        .parse()?;
        let mut issues = Vec::new();
        normalize_legacy_config(&mut root, &mut issues, None);
        let expected: Table = r#"
            [widget.volume]
            device = "input"
            actions = { scroll_up = "exec kept", scroll_down = "none" }
            [widget.ops]
            type = "custom_button"
            actions = { right = "exec true" }
            variant = "outline"
            color = "outline_variant"
            [theme]
            sample = "outline"
        "#
        .parse()?;
        assert_eq!(root, expected);
        let fingerprint = legacy_config_issue_fingerprint(&issues);
        assert!(legacy_config_fingerprint_has_new_issues(&fingerprint, ""));
        assert!(!legacy_config_fingerprint_has_new_issues(
            &fingerprint,
            &fingerprint
        ));
        issues.clear();
        normalize_legacy_config(&mut root, &mut issues, None);
        assert!(issues.is_empty());
        Ok(())
    }

    #[test]
    fn settings_schedule_migrates_using_effective_base_and_only_pending_steps(
    ) -> Result<(), toml::de::Error> {
        let base: Table = "[location]\nsunrise = '06:00'\n".parse()?;
        let mut sidecar: Table =
            "config_version = 16\n[location]\nsunset = '19:00'\n[bar.default]\nradius = -40\n"
                .parse()?;
        let mut diag = Diagnostics::default();
        let version = stored_config_version(&sidecar, &mut diag).unwrap_or_default();
        let applied = apply_pending_config_migrations(&mut sidecar, &base, version, &mut diag);
        assert_eq!(applied, 21);
        assert_eq!(
            table_at(&sidecar, &["location"]).and_then(|table| table.get("custom_schedule")),
            Some(&Value::Boolean(true))
        );
        assert_eq!(
            table_at(&sidecar, &["bar", "default"]).and_then(|table| table.get("radius")),
            Some(&Value::Integer(-40))
        );
        let base: Table =
            "[location]\nsunrise = '06:00'\nlatitude = 1.2\nlongitude = 2.3\n".parse()?;
        let mut sidecar: Table = "[location]\nsunset = '19:00'\n".parse()?;
        apply_pending_config_migrations(&mut sidecar, &base, 16, &mut diag);
        assert!(table_at(&sidecar, &["location"])
            .is_some_and(|table| !table.contains_key("custom_schedule")));
        Ok(())
    }

    #[test]
    fn drops_removed_cloud_flags_on_migration() -> Result<(), toml::de::Error> {
        let mut root: Table = r#"
            [shell]
            offline_mode = true
            telemetry_enabled = false
            external_ip_enabled = false
        "#
        .parse()?;
        let mut issues = Vec::new();
        normalize_legacy_config(&mut root, &mut issues, None);
        assert_eq!(issues.len(), 3);
        let shell = table_at(&root, &["shell"]).expect("shell table");
        assert!(!shell.contains_key("offline_mode"));
        assert!(!shell.contains_key("telemetry_enabled"));
        assert!(!shell.contains_key("external_ip_enabled"));
        issues.clear();
        normalize_legacy_config(&mut root, &mut issues, None);
        assert!(issues.is_empty());
        Ok(())
    }
}
