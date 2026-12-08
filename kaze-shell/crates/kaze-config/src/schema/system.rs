use toml::Value;

use crate::config_types::NightLightConfig;

use super::config_fields::{absolute_path, is_clock, keybind, string_at, CREDENTIAL_SOURCES};
use super::ranges::*;
use super::{join_path, Diagnostics, Field, Range};

const NIGHTLIGHT_TEMP: Range = Range::bounds(1000.0, 25000.0);
const PRE_ACTION_FADE: Range = Range::bounds(0.0, 120.0);
const BRIGHTNESS_BACKENDS: &[&str] = &["auto", "none", "backlight", "ddcutil"];

pub(super) const AUDIO: Field = Field::table(
    "audio",
    &[
        Field::bool("colorize_icons"),
        Field::bool("enable_overdrive"),
        Field::bool("enable_sounds"),
        Field::bool("enable_volume_sounds"),
        Field::bool("enable_notification_sounds"),
        Field::bool("enable_power_sounds"),
        Field::bool("enable_screenshot_sounds"),
        Field::float("sound_volume").ranged(UNIT),
        Field::string("sound_theme"),
        Field::int("spectrum_frame_rate").ranged(SPECTRUM_FRAME_RATE),
    ],
);

pub(super) const WEATHER: Field = Field::table(
    "weather",
    &[
        Field::bool("enabled"),
        Field::bool("effects"),
        Field::int("refresh_minutes").ranged(REFRESH_MINUTES),
        Field::string("unit"),
    ],
);

const SYSTEM_MONITOR: &[Field] = &[
    Field::bool("enabled"),
    Field::string("cpu_temp_sensor_path"),
    Field::float("cpu_poll_seconds"),
    Field::float("gpu_poll_seconds"),
    Field::float("memory_poll_seconds"),
    Field::float("network_poll_seconds"),
    Field::float("disk_poll_seconds"),
    Field::float("cpu_usage_activity_threshold"),
    Field::float("cpu_usage_critical_threshold"),
    Field::float("cpu_temp_activity_threshold"),
    Field::float("cpu_temp_critical_threshold"),
    Field::float("cpu_freq_activity_threshold"),
    Field::float("cpu_freq_critical_threshold"),
    Field::float("gpu_temp_activity_threshold"),
    Field::float("gpu_temp_critical_threshold"),
    Field::float("gpu_usage_activity_threshold"),
    Field::float("gpu_usage_critical_threshold"),
    Field::float("gpu_vram_activity_threshold"),
    Field::float("gpu_vram_critical_threshold"),
    Field::float("ram_pct_activity_threshold"),
    Field::float("ram_pct_critical_threshold"),
    Field::float("swap_pct_activity_threshold"),
    Field::float("swap_pct_critical_threshold"),
    Field::float("disk_used_pct_activity_threshold"),
    Field::float("disk_used_pct_critical_threshold"),
    Field::float("disk_used_activity_threshold"),
    Field::float("disk_used_critical_threshold"),
    Field::float("disk_free_pct_activity_threshold"),
    Field::float("disk_free_pct_critical_threshold"),
    Field::float("disk_free_activity_threshold"),
    Field::float("disk_free_critical_threshold"),
    Field::float("net_rx_activity_threshold"),
    Field::float("net_rx_critical_threshold"),
    Field::float("net_tx_activity_threshold"),
    Field::float("net_tx_critical_threshold"),
];

pub(super) const SYSTEM: Field = Field::table("system", &[Field::table("monitor", SYSTEM_MONITOR)]);

pub(super) const NIGHTLIGHT: Field = Field::table(
    "nightlight",
    &[
        Field::bool("enabled"),
        Field::bool("force"),
        Field::int("temperature_day").ranged(NIGHTLIGHT_TEMP),
        Field::int("temperature_night").ranged(NIGHTLIGHT_TEMP),
    ],
)
.checked(check_nightlight);

pub(super) const LOCATION: Field = Field::table(
    "location",
    &[
        Field::bool("auto_locate"),
        Field::string("address"),
        Field::bool("custom_schedule"),
        Field::string("sunset"),
        Field::string("sunrise"),
        Field::float("latitude"),
        Field::float("longitude"),
    ],
)
.checked(check_location);

const BRIGHTNESS_MONITOR: Field = Field::table(
    "",
    &[
        Field::string("match"),
        Field::choices("backend", BRIGHTNESS_BACKENDS),
        Field::string("backlight_device"),
        Field::int("ddc_bus"),
        Field::float("scheduled_day_brightness").ranged(UNIT),
        Field::float("scheduled_night_brightness").ranged(UNIT),
    ],
);

pub(super) const BRIGHTNESS: Field = Field::table(
    "brightness",
    &[
        Field::bool("enable_ddcutil"),
        Field::bool("sync_all_monitors"),
        Field::strings("ignore_mmids"),
        Field::float("minimum_brightness").ranged(UNIT),
        Field::bool("enable_scheduled_brightness"),
        Field::float("scheduled_night_brightness").ranged(UNIT),
        Field::float("scheduled_day_brightness").ranged(UNIT),
        Field::named_table("monitor", &[], &BRIGHTNESS_MONITOR),
    ],
);

const BATTERY_DEVICE: Field = Field::table(
    "",
    &[Field::int("warning_threshold").ranged(BATTERY_WARNING_THRESHOLD)],
);

pub(super) const BATTERY: Field = Field::table(
    "battery",
    &[
        Field::int("warning_threshold").ranged(BATTERY_WARNING_THRESHOLD),
        Field::named_table("device", &[], &BATTERY_DEVICE),
    ],
);

pub(super) const BLUETOOTH: Field = Field::table(
    "bluetooth",
    &[
        Field::bool("connect_when_enabled"),
        Field::bool("connection_notifications"),
    ],
);

pub(super) const KEYBINDS: Field = Field::table(
    "keybinds",
    &[
        keybind("validate"),
        keybind("cancel"),
        keybind("left"),
        keybind("right"),
        keybind("up"),
        keybind("down"),
        keybind("tab_next"),
        keybind("tab_previous"),
        keybind("category_next"),
        keybind("category_previous"),
        keybind("delete"),
        keybind("copy"),
        keybind("save"),
        keybind("select_all"),
    ],
);

const IDLE_BEHAVIOR: Field = Field::table(
    "",
    &[
        Field::bool("enabled"),
        Field::float("timeout"),
        Field::float("locked_timeout"),
        Field::string("action"),
        Field::string("command"),
        Field::string("resume_command"),
        Field::bool("lock_before_suspend"),
    ],
);

pub(super) const IDLE: Field = Field::table(
    "idle",
    &[
        Field::float("pre_action_fade_seconds").ranged(PRE_ACTION_FADE),
        Field::strings("behavior_order"),
        Field::named_table("behavior", &[], &IDLE_BEHAVIOR),
    ],
);

pub(super) const HOOKS: Field = Field::table(
    "hooks",
    &[
        Field::string_or_strings("started"),
        Field::string_or_strings("wallpaper_changed"),
        Field::string_or_strings("colors_changed"),
        Field::string_or_strings("theme_mode_changed"),
        Field::string_or_strings("session_locked"),
        Field::string_or_strings("session_unlocked"),
        Field::string_or_strings("logging_out"),
        Field::string_or_strings("rebooting"),
        Field::string_or_strings("shutting_down"),
        Field::string_or_strings("wifi_enabled"),
        Field::string_or_strings("wifi_disabled"),
        Field::string_or_strings("bluetooth_enabled"),
        Field::string_or_strings("bluetooth_disabled"),
        Field::string_or_strings("battery_charging"),
        Field::string_or_strings("battery_discharging"),
        Field::string_or_strings("battery_plugged"),
        Field::string_or_strings("battery_percentage_changed"),
        Field::string_or_strings("power_profile_changed"),
        Field::string_or_strings("on_dnd_change"),
        Field::string_or_strings("on_layout_change"),
        Field::string_or_strings("dnd_changed"),
        Field::string_or_strings("layout_changed"),
    ],
);

pub(super) const STORAGE: Field = Field::table(
    "storage",
    &[
        Field::choices("key_source", CREDENTIAL_SOURCES).hard_value(),
        Field::string("key_file"),
    ],
)
.checked(check_storage);

fn check_nightlight(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    let defaults = NightLightConfig::default();
    let day = table
        .get("temperature_day")
        .and_then(Value::as_integer)
        .map_or(defaults.day_temperature, |v| v.clamp(1000, 25000) as i32);
    let night = table
        .get("temperature_night")
        .and_then(Value::as_integer)
        .map_or(defaults.night_temperature, |v| v.clamp(1000, 25000) as i32);
    if day - night >= NightLightConfig::TEMPERATURE_GAP {
        return;
    }
    let mut adjusted_day = day;
    let mut adjusted_night = day - NightLightConfig::TEMPERATURE_GAP;
    if adjusted_night < NightLightConfig::TEMPERATURE_MIN {
        adjusted_night = NightLightConfig::TEMPERATURE_MIN;
        adjusted_day = NightLightConfig::TEMPERATURE_MIN + NightLightConfig::TEMPERATURE_GAP;
    }
    diag.warn(
        path,
        format!(
            "temperatures must satisfy day > night (day={day}K night={night}K); adjusted to day={adjusted_day}K night={adjusted_night}K"
        ),
    );
}

fn check_location(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    let custom_schedule = table
        .get("custom_schedule")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    for key in ["sunset", "sunrise"] {
        let field_path = join_path(path, key);
        let raw = table.get(key).and_then(Value::as_str);
        let set = raw.is_some_and(|v| !v.is_empty());
        if let Some(text) = raw.filter(|v| !v.is_empty()) {
            if !is_clock(text) {
                let message = format!("\"{text}\" is not a time of day in HH:MM form");
                if custom_schedule {
                    diag.error_with_code(field_path, message, "location.clock.invalid");
                } else {
                    diag.warn(field_path, message);
                }
            }
        } else if !set && custom_schedule {
            diag.error_with_code(
                field_path,
                format!("custom_schedule needs a {key} time in HH:MM form"),
                "location.clock.missing",
            );
        }
    }
}

fn check_storage(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    let source = string_at(table, "key_source").trim();
    let key_file = string_at(table, "key_file");
    if source == "file" {
        if key_file.is_empty() {
            diag.error(
                join_path(path, "key_file"),
                "storage with key_source = \"file\" requires key_file",
            );
        } else {
            absolute_path(key_file, path, "key_file", diag);
        }
    } else if !key_file.is_empty() {
        diag.error(
            join_path(path, "key_file"),
            "key_file requires key_source = \"file\"",
        );
    }
}
