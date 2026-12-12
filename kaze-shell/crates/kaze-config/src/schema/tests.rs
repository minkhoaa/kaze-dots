use super::{get, lookup, set, validate, Diagnostics, RecoveryScope, Severity, SourceOrigin};
use toml::{Table, Value};

#[test]
fn resolves_literal_names_and_fixed_children() -> Result<(), Box<dyn std::error::Error>> {
    let mut table: Table = r#"
        [bar."primary.bar".monitor."Display.1"]
        thickness = 32
        [desktop_widgets.widget."my.clock".settings]
        timezone = "UTC"
    "#
    .parse()?;
    let thickness = ["bar", "primary.bar", "monitor", "Display.1", "thickness"];
    assert!(lookup(&thickness).is_some());
    assert!(lookup(&["bar", "primary.bar", "monitor", "Display.1", "name"]).is_none());
    assert!(lookup(&["shell", "animation", "speed", "child"]).is_none());
    assert_eq!(get(&table, &thickness), Some(&Value::Integer(32)));
    set(&mut table, &thickness, Value::Integer(40))?;
    assert_eq!(get(&table, &thickness), Some(&Value::Integer(40)));
    assert_eq!(
        get(
            &table,
            &[
                "desktop_widgets",
                "widget",
                "my.clock",
                "settings",
                "timezone"
            ]
        )
        .and_then(Value::as_str),
        Some("UTC")
    );
    Ok(())
}

#[test]
fn rejected_write_does_not_create_sections_or_overwrite_conflicting_values() {
    let mut table = Table::new();
    for (path, value) in [
        (
            &["shell", "animation", "speed"][..],
            Value::Float(f64::INFINITY),
        ),
        (&["shell", "animation", "speed"][..], Value::Float(0.0)),
        (&["shell", "animation", "sped"][..], Value::Float(1.0)),
    ] {
        assert!(set(&mut table, path, value).is_err());
        assert!(table.is_empty());
    }
    table.insert("shell".into(), Value::Boolean(false));
    assert!(set(
        &mut table,
        &["shell", "animation", "speed"],
        Value::Float(1.0)
    )
    .is_err());
    assert_eq!(table.get("shell"), Some(&Value::Boolean(false)));
}

#[test]
fn writes_array_elements_without_creating_sparse_arrays() -> Result<(), Box<dyn std::error::Error>>
{
    let mut table: Table = r#"
        [[plugins.source]]
        name = "mine"
        url = "https://invalid.test/repo"
    "#
    .parse()?;
    let path = ["plugins", "source", "0", "name"];
    set(&mut table, &path, Value::String("work".into()))?;
    assert_eq!(get(&table, &path).and_then(Value::as_str), Some("work"));
    assert!(set(
        &mut table,
        &["plugins", "source", "2", "name"],
        Value::String("gap".into()),
    )
    .is_err());
    assert_eq!(get(&table, &["plugins", "source", "2"]), None);
    Ok(())
}

#[test]
fn validation_distinguishes_unknown_range_type_and_document_issues() -> Result<(), toml::de::Error>
{
    let table: Table = r#"
        [shell.animation]
        enabled = "yes"
        speed = 4.5
        typo = true
        [include]
        files = ["other.toml", 2]
        [location]
        custom_schedule = true
        sunrise = "bad"
    "#
    .parse()?;
    let diagnostics = validate(&table);
    for (path, severity, scope) in [
        (
            "shell.animation.enabled",
            Severity::Warning,
            RecoveryScope::Advisory,
        ),
        (
            "shell.animation.speed",
            Severity::Warning,
            RecoveryScope::Advisory,
        ),
        (
            "shell.animation.typo",
            Severity::Warning,
            RecoveryScope::Advisory,
        ),
        ("include.files[1]", Severity::Error, RecoveryScope::Document),
        ("location.sunrise", Severity::Error, RecoveryScope::Value),
        ("location.sunset", Severity::Error, RecoveryScope::Value),
    ] {
        assert!(
            diagnostics.entries.iter().any(|entry| {
                entry.path == path && entry.severity == severity && entry.recovery_scope == scope
            }),
            "{path}: {diagnostics}"
        );
    }
    Ok(())
}

#[test]
fn baseline_comparison_ignores_moved_diagnostics_but_detects_new_component_errors() {
    let mut baseline = Diagnostics::default();
    baseline.component_error("bar.main.widget", "bar.main", "invalid widget");
    let mut candidate = baseline.clone();
    candidate.entries[0].origin = SourceOrigin {
        file: "config/shell.toml".into(),
        line: 7,
        column: 4,
    };
    candidate.component_error("bar.main.widget", "bar.secondary", "invalid widget");
    let introduced = candidate.introduced_errors_compared_to(&baseline);
    let [entry] = introduced.entries.as_slice() else {
        panic!("expected one introduced error: {introduced}");
    };
    assert_eq!(entry.owner_path, "bar.secondary");
    assert_eq!(entry.recovery_scope, RecoveryScope::Component);
    assert_eq!(
        candidate.entries[0].describe_short("config"),
        "shell.toml:7:4: bar.main.widget: invalid widget"
    );
}

#[test]
fn validates_plugins_storage_nightlight_and_known_paths() -> Result<(), toml::de::Error> {
    let table: Table = r#"
        [plugins]
        enabled = ["valid/plugin", "bad-id"]
        auto_update = "invalid"
        [[plugins.source]]
        name = "dup"
        kind = "git"
        location = "https://example.test/a"
        [[plugins.source]]
        name = "dup"
        kind = "git"
        location = "https://example.test/b"
        [storage]
        key_source = "file"
        key_file = "relative.key"
        [nightlight]
        temperature_day = 3000
        temperature_night = 3500
    "#
    .parse()?;
    let diagnostics = validate(&table);
    for (path, severity) in [
        ("plugins.enabled", Severity::Warning),
        ("plugins.auto_update", Severity::Error),
        ("plugins.source", Severity::Error),
        ("storage.key_file", Severity::Error),
        ("nightlight", Severity::Warning),
    ] {
        assert!(
            diagnostics
                .entries
                .iter()
                .any(|entry| entry.path == path && entry.severity == severity),
            "missing {severity:?} diagnostic for {path}: {diagnostics}"
        );
    }
    assert!(super::is_known_config_path(&[
        "bar",
        "default",
        "thickness"
    ]));
    assert!(super::is_known_config_path(&[
        "bar",
        "default",
        "monitor",
        "DP-1",
        "thickness"
    ]));
    assert!(super::is_known_config_path(&[
        "plugin_settings",
        "author/plugin",
        "any_key"
    ]));
    assert!(super::is_known_config_path(&["storage", "key_source"]));
    assert!(!super::is_known_config_path(&["storage"]));
    assert!(!super::is_known_config_path(&["nonexistent", "key"]));
    Ok(())
}

#[test]
fn validates_caelestia_screen_frame_and_widget_fields() -> Result<(), toml::de::Error> {
    let valid: Table = r#"
        [shell.screen_corners]
        enabled = true
        size = 24
        frame_thickness = 10
        surface_color = true
        follow_bar_edge = true
    "#
    .parse()?;
    let ok_diag = validate(&valid);
    assert!(
        ok_diag.entries.is_empty(),
        "unexpected diagnostics for valid screen_corners frame: {ok_diag}"
    );
    let invalid: Table = r#"
        [shell.screen_corners]
        enabled = true
        size = 24
        frame_thickness = 99
    "#
    .parse()?;
    let bad_diag = validate(&invalid);
    assert!(bad_diag
        .entries
        .iter()
        .any(|entry| entry.path == "shell.screen_corners.frame_thickness"));
    Ok(())
}

#[test]
fn validates_clipboard_text_archive_fields() -> Result<(), toml::de::Error> {
    let valid: Table = r#"
        [shell]
        clipboard_text_archive = true
        clipboard_text_archive_path = "~/.local/state/kaze-shell/clipboard-archive.jsonl"
    "#
    .parse()?;
    let ok_diag = validate(&valid);
    assert!(
        ok_diag.entries.is_empty(),
        "unexpected diagnostics for valid clipboard archive settings: {ok_diag}"
    );
    let invalid: Table = r#"
        [shell]
        clipboard_text_archive = true
        clipboard_text_archive_path = "relative/archive.jsonl"
    "#
    .parse()?;
    let bad_diag = validate(&invalid);
    assert!(bad_diag
        .entries
        .iter()
        .any(|entry| entry.path == "shell.clipboard_text_archive_path"
            && entry.severity == Severity::Error));
    assert!(super::is_known_config_path(&[
        "shell",
        "clipboard_text_archive"
    ]));
    assert!(super::is_known_config_path(&[
        "shell",
        "clipboard_text_archive_path"
    ]));
    Ok(())
}
