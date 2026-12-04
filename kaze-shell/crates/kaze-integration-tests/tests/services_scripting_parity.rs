#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use kaze_calendar::ical_parser::{parse_ical_events, ParseControl};
use kaze_launcher::{fuzzy_match::score, math_provider::MathProvider};
use kaze_net::uri::{encode_component, is_remote_url};
use kaze_notification::{NotificationManager, NotificationRequest};
use kaze_scripting::{
    luau_host::{LuauHost, LuauLimits},
    plugin_api::CURRENT_PLUGIN_API_VERSION,
    plugin_i18n::PluginTranslationCatalog,
    plugin_manifest::PluginEntryKind,
    plugin_runtime_context::PluginRuntimeContext,
    script_api_context::ScriptApiContext,
    script_runtime_types::{ScriptSettings, ScriptSnapshot},
};
use kaze_system::format_units::format_binary_mib;

#[test]
fn launcher_calendar_notification_and_system_values_flow_together() -> Result<(), Box<dyn Error>> {
    assert!(score("kzs", "kaze-shell") > score("xyz", "kaze-shell"));
    assert_eq!(MathProvider::evaluate("2 + 3 * 4").as_deref(), Some("14"));
    assert_eq!(encode_component("a/b c"), "a%2Fb%20c");
    assert!(is_remote_url("https://calendar.example/events"));
    assert_eq!(format_binary_mib(2048), "2.0 GiB");

    let calendar = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:integration\nSUMMARY:Release\nDTSTART:20250101T120000Z\nDTEND:20250101T130000Z\nEND:VEVENT\nEND:VCALENDAR\n";
    let events = parse_ical_events(
        calendar,
        kaze_calendar::TimeWindow {
            start: 1735689600,
            end: 1735776000,
        },
        &mut ParseControl::default(),
    )?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Release");

    let now = Instant::now();
    let mut notifications = NotificationManager::default();
    let id = notifications.add_or_replace(
        NotificationRequest {
            app_name: "Calendar".into(),
            summary: events[0].title.clone(),
            timeout: 1000,
            ..Default::default()
        },
        now,
        10,
    );
    assert_eq!(notifications.all().front().map(|item| item.id), Some(id));
    notifications.expire(now + Duration::from_secs(2));
    assert!(notifications.all().is_empty());
    Ok(())
}

#[test]
fn real_luau_plugin_runs_in_sandbox_and_reports_a_widget_patch() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let plugin_dir = directory.path().join("plugin");
    std::fs::create_dir(&plugin_dir)?;
    let context = PluginRuntimeContext {
        entry_id: "test/integration:widget".into(),
        kind: PluginEntryKind::Widget,
        plugin_api: CURRENT_PLUGIN_API_VERSION,
        plugin_dir: plugin_dir.clone(),
        data_dir: Some(plugin_dir.join("data")),
        source_path: plugin_dir.join("main.luau"),
        api: ScriptApiContext::default(),
        translations: PluginTranslationCatalog::default(),
    };
    let host = LuauHost::new(context, ScriptSettings::new(), LuauLimits::default(), None)?;
    let loaded = host.load(
        "assert(io == nil and package == nil and debug == nil); function update() widget.setText('ready') end",
        "=integration",
        ScriptSnapshot::default(),
        Duration::from_secs(2),
    );
    assert!(loaded.is_ok(), "{:?}", loaded.error);
    let result = host.call(
        "update",
        &Vec::new(),
        ScriptSnapshot::default(),
        Duration::from_secs(2),
    );
    assert!(result.is_ok(), "{:?}", result.error);
    assert_eq!(result.patch.text.as_deref(), Some("ready"));
    assert!(Path::new(&plugin_dir).exists());
    Ok(())
}
