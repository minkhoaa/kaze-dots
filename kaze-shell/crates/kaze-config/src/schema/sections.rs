use super::field::{find_field, ANY_VALUE};
use super::{
    bar, control_center, desktop, dock, notifications, plugins, shell, system, theme, Field,
};

const INCLUDE_FILE: Field = Field::string("").fatal_wrong_type("config.include.type");

pub(super) const INCLUDE: Field = Field::table(
    "include",
    &[
        Field::bool("autoload").fatal_wrong_type("config.include.type"),
        Field::array("files", &INCLUDE_FILE).fatal_wrong_type("config.include.type"),
    ],
)
.fatal_wrong_type("config.include.type");

const WIDGET_ENTRY: Field = Field::named_table("", &[], &ANY_VALUE);
const WIDGET: Field = Field::named_table("widget", &[], &WIDGET_ENTRY);

pub(super) const ROOT: &[Field] = &[
    system::STORAGE,
    shell::SHELL,
    shell::ACCESSIBILITY,
    desktop::WALLPAPER,
    theme::SECTION,
    desktop::BACKDROP,
    desktop::LOCKSCREEN,
    notifications::NOTIFICATION,
    notifications::OSD,
    notifications::ISLAND,
    system::SYSTEM,
    system::WEATHER,
    control_center::CALENDAR,
    system::AUDIO,
    system::BRIGHTNESS,
    system::BATTERY,
    system::BLUETOOTH,
    system::NIGHTLIGHT,
    system::LOCATION,
    system::IDLE,
    system::KEYBINDS,
    dock::SECTION,
    desktop::HOT_CORNERS,
    control_center::CONTROL_CENTER,
    plugins::PLUGINS,
    system::HOOKS,
    bar::SECTION,
    WIDGET,
    desktop::DESKTOP_WIDGETS,
    desktop::LOCKSCREEN_WIDGETS,
    plugins::PLUGIN_SETTINGS,
    INCLUDE,
    Field::int("config_version"),
    theme::TEMPLATE_FILE,
];

pub(super) fn root_field(key: &str) -> Option<&'static Field> {
    find_field(ROOT, key)
}

pub fn is_known_root_key(key: &str) -> bool {
    root_field(key).is_some()
}
