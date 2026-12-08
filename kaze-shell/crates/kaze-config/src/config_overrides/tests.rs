use super::*;
use crate::config_merge::deep_merge;
use crate::config_types::{default_keybind_set, IdleBehaviorConfig, KeybindAction, ThemeConfig};
use crate::schema::SourceOrigin;

fn resolve(file: &Table, overrides: &Table) -> Option<Config> {
    let mut merged = file.clone();
    deep_merge(&mut merged, overrides.clone());
    Config::from_table(merged).ok()
}

#[test]
fn explicit_presence_survives_pruning_but_inherited_values_do_not(
) -> Result<(), Box<dyn std::error::Error>> {
    let file: Table = r#"
        [bar.default]
        start = ["clock"]
        [bar.default.monitor."DP-1"]
        [location]
        custom_schedule = true
    "#
    .parse()?;
    let overrides = Table::new();
    let config = Config::from_table(file.clone())?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let base_lane = ["bar", "default", "start"];
    let monitor_lane = ["bar", "default", "monitor", "DP-1", "start"];
    let schedule = ["location", "custom_schedule"];
    let lane = strings(["clock"]);
    let candidate = context
        .mutate_overrides(
            &[
                (&base_lane, lane.clone()),
                (&monitor_lane, lane.clone()),
                (&schedule, true.into()),
            ],
            &[],
        )?
        .ok_or("expected a change")?;
    assert_eq!(node_at(&candidate, &base_lane), None);
    assert_eq!(node_at(&candidate, &monitor_lane), Some(&lane));
    assert_eq!(
        node_at(&candidate, &schedule).and_then(Value::as_bool),
        Some(true)
    );
    Ok(())
}

#[test]
fn moving_a_bar_and_renaming_it_keep_the_panel_anchor_valid(
) -> Result<(), Box<dyn std::error::Error>> {
    let file = Table::new();
    let overrides = Table::new();
    let config = Config::from_table(file.clone())?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let mut overrides = context
        .create_bar_override("second")?
        .ok_or("bar was not created")?;
    let anchor = ["shell", "panel_anchor_bar"];
    EncodedValue::plain("default".into()).insert(&mut overrides, &anchor)?;

    let config = resolve(&file, &overrides).ok_or("cannot read bars")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let overrides = context
        .move_bar_override("second", -1)?
        .ok_or("bar was not moved")?;

    let config = resolve(&file, &overrides).ok_or("cannot read bars")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let overrides = context
        .rename_bar_override("default", "top")?
        .ok_or("bar was not renamed")?;
    assert_eq!(
        node_at(&overrides, &["bar", "order"]),
        Some(&strings(["second", "top"]))
    );
    assert_eq!(
        node_at(&overrides, &anchor).and_then(Value::as_str),
        Some("top")
    );

    let config = resolve(&file, &overrides).ok_or("cannot read bars")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let overrides = context
        .delete_bar_override("top")?
        .ok_or("bar was not deleted")?;
    assert_eq!(
        node_at(&overrides, &["bar", "order"]),
        Some(&strings(["second"]))
    );
    assert_eq!(node_at(&overrides, &anchor), None);
    Ok(())
}

#[test]
fn clearing_the_last_field_keeps_app_owned_monitor_tables() -> Result<(), Box<dyn std::error::Error>>
{
    let file: Table = "[bar.default.monitor.inherited]".parse()?;
    let overrides: Table = r#"
        [bar.default.monitor.inherited]
        enabled = false
        [bar.default.monitor.app]
        enabled = false
    "#
    .parse()?;
    let config = resolve(&file, &overrides).ok_or("cannot read monitor overrides")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let app = ["bar", "default", "monitor", "app"];
    let inherited = ["bar", "default", "monitor", "inherited"];
    let candidate = context
        .clear_overrides(&[
            &["bar", "default", "monitor", "app", "enabled"],
            &["bar", "default", "monitor", "inherited", "enabled"],
        ])?
        .ok_or("nothing was cleared")?;
    assert_eq!(table_at(&candidate, &app), Some(&Table::new()));
    assert_eq!(node_at(&candidate, &inherited), None);
    Ok(())
}

#[test]
fn resetting_a_lane_restores_its_capsule_groups_without_touching_other_lanes(
) -> Result<(), Box<dyn std::error::Error>> {
    let file: Table = r#"
        [bar.default]
        start = ["group:start-group"]
        end = ["group:end-group"]
        [[bar.default.capsule_group]]
        id = "start-group"
        members = ["clock"]
        [[bar.default.capsule_group]]
        id = "end-group"
        members = ["battery"]
    "#
    .parse()?;
    let overrides: Table = r#"
        [bar.default]
        start = ["group:start-group", "group:app-group"]
        [[bar.default.capsule_group]]
        id = "start-group"
        members = ["clock", "weather"]
        [[bar.default.capsule_group]]
        id = "end-group"
        members = ["battery", "volume"]
        [[bar.default.capsule_group]]
        id = "app-group"
        members = ["network"]
    "#
    .parse()?;
    let config = resolve(&file, &overrides).ok_or("cannot read groups")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let start = ["bar", "default", "start"];
    let end = ["bar", "default", "end"];
    assert!(context.has_effective_bar_lane_override(&start));
    assert!(context.has_effective_bar_lane_override(&end));

    let overrides = context
        .reset_bar_lane_override(&start)?
        .ok_or("lane was not reset")?;
    let config = resolve(&file, &overrides).ok_or("cannot read restored groups")?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    assert!(!context.has_effective_bar_lane_override(&start));
    assert!(context.has_effective_bar_lane_override(&end));
    let groups = &find_bar(&config, "default")
        .ok_or("bar is missing")?
        .widget_capsule_groups;
    assert_eq!(
        find_group(groups, "start-group").map(|group| group.members.as_slice()),
        Some(["clock".to_owned()].as_slice())
    );
    assert_eq!(
        find_group(groups, "end-group").map(|group| group.members.as_slice()),
        Some(["battery".to_owned(), "volume".to_owned()].as_slice())
    );
    assert!(find_group(groups, "app-group").is_none());
    Ok(())
}

#[test]
fn typed_idle_edits_keep_explicit_order_and_clear_it_with_the_behavior(
) -> Result<(), Box<dyn std::error::Error>> {
    let file = Table::new();
    let overrides = Table::new();
    let config = Config::from_table(file.clone())?;
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let behaviors = ConfigOverrideValue::IdleBehaviors(vec![
        IdleBehaviorConfig {
            name: "z".into(),
            action: "lock".into(),
            timeout_seconds: 30.0,
            ..Default::default()
        },
        IdleBehaviorConfig {
            name: "a".into(),
            action: "suspend".into(),
            timeout_seconds: 60.0,
            ..Default::default()
        },
    ]);
    let path = ["idle", "behavior"];
    let overrides = context
        .set_typed_override(&path, &behaviors)?
        .ok_or("behavior override is missing")?;
    assert_eq!(
        node_at(&overrides, &["idle", "behavior_order"]),
        Some(&strings(["z", "a"]))
    );

    let config = resolve(&file, &overrides).ok_or("cannot read idle behaviors")?;
    assert_eq!(
        config
            .idle
            .behaviors
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["z", "a"]
    );
    let context = OverrideContext::new(&overrides, &file, &config, |candidate| {
        resolve(&file, candidate)
    });
    let candidate = context
        .clear_override(&path)?
        .ok_or("behavior override was not cleared")?;
    assert_eq!(node_at(&candidate, &["idle"]), None);
    Ok(())
}

#[test]
fn only_new_recoverable_validation_errors_block_mutations() {
    let mut baseline = Diagnostics::default();
    baseline.error("dock.icon_size", "unrelated problem");
    let mut candidate = baseline.clone();
    candidate.entries[0].origin = SourceOrigin {
        file: "settings.toml".into(),
        line: 9,
        column: 3,
    };
    candidate.warn("dock", "review dock settings");
    assert_eq!(validate_override_diagnostics(&baseline, &candidate), Ok(()));
    candidate.error("theme.mode", "invalid mode");
    assert_eq!(
        validate_override_diagnostics(&baseline, &candidate).map_err(|entry| entry.path.as_str()),
        Err("theme.mode")
    );
    candidate.fatal("syntax", "invalid document");
    assert_eq!(
        validate_override_diagnostics(&candidate, &candidate).map_err(|entry| entry.path.as_str()),
        Err("syntax")
    );
}

#[test]
fn change_sets_compare_effective_monitor_defaults_and_numeric_plugin_settings(
) -> Result<(), Box<dyn std::error::Error>> {
    let a: Table = r#"
        [bar.default]
        radius = 12
        capsule_padding = 48.0
        [bar.default.monitor."DP-1"]
        [plugin_settings."author/plugin"]
        level = 1
    "#
    .parse()?;
    let b: Table = r#"
        [bar.default]
        radius = 12
        capsule_padding = 48.0
        [bar.default.monitor."DP-1"]
        radius = 12
        capsule_padding = 48.0
        [plugin_settings."author/plugin"]
        level = 1.0
    "#
    .parse()?;
    let a = Config::from_table(a)?;
    let mut b = Config::from_table(b)?;
    b.keybinds.validate = default_keybind_set(KeybindAction::Validate);
    assert!(!compute_config_change_set(&a, &b).any());
    b.bars[0].monitor_overrides[0].radius_bottom_right = Some(4);
    let changes = compute_config_change_set(&a, &b);
    assert!(changes.bars);
    assert!(!changes.keybinds);
    assert!(!changes.plugins);
    Ok(())
}

#[test]
fn applying_a_favorite_updates_all_valid_outputs_and_preserves_unselected_theme_fields(
) -> Result<(), Box<dyn std::error::Error>> {
    let overrides: Table = r#"
        [theme]
        mode = "light"
        [[wallpaper.favorite]]
        path = "color:#123456"
        palette_source = "wallpaper"
        wallpaper_scheme = "muted"
    "#
    .parse()?;
    let config = Config::from_table(overrides.clone())?;
    let wallpaper = WallpaperState::from_table(&overrides);
    let path = "color:#123456";
    let favorite = wallpaper
        .wallpaper_favorite(path)
        .ok_or("favorite is missing")?;
    let candidate = wallpaper
        .apply_wallpaper_selection(
            &overrides,
            &config.theme,
            None,
            path,
            Some(favorite),
            &["".into(), "DP-2".into(), "DP-1".into()],
        )
        .ok_or("wallpaper did not change")?;
    let state = WallpaperState::from_table(&candidate);
    assert_eq!(state.default_wallpaper_path(None), path);
    assert_eq!(state.palette_wallpaper_path(None), path);
    assert_eq!(state.wallpaper_path("DP-1", None), path);
    assert!(state.monitor_paths.contains_key("DP-2"));
    assert!(!state.monitor_paths.contains_key(""));
    assert_eq!(
        node_at(&candidate, &["theme", "mode"]).and_then(Value::as_str),
        Some("light")
    );
    assert_eq!(
        node_at(&candidate, &["theme", "source"]).and_then(Value::as_str),
        Some("wallpaper")
    );
    assert_eq!(
        node_at(&candidate, &["theme", "wallpaper_scheme"]).and_then(Value::as_str),
        Some("muted")
    );
    Ok(())
}

#[test]
fn favorite_edits_keep_configured_paths_instead_of_serializing_normalized_identities(
) -> Result<(), Box<dyn std::error::Error>> {
    let file: Table = r#"
        [[wallpaper.favorite]]
        path = "/tmp/pictures/../wallpaper.png"
    "#
    .parse()?;
    let wallpaper = WallpaperState::from_table(&file);
    let path = "/tmp/wallpaper.png";
    assert!(wallpaper.is_wallpaper_favorite(path));

    let override_table = wallpaper
        .set_wallpaper_favorite_palette_source(
            &Table::new(),
            path,
            Some(PaletteSource::Builtin),
            &ThemeConfig::default(),
        )
        .ok_or("favorite was not updated")?;
    let favorite_table = node_at(&override_table, &["wallpaper", "favorite"])
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_table)
        .ok_or("favorite is missing")?;
    assert_eq!(
        string_at(favorite_table, "path"),
        Some("/tmp/pictures/../wallpaper.png")
    );
    assert_eq!(
        string_at(favorite_table, "builtin_palette"),
        Some("Kaze Shell")
    );
    assert_eq!(string_at(favorite_table, "theme_mode"), None);
    Ok(())
}
