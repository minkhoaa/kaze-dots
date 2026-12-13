use super::{CommandSpec, FlagSpec, PositionalSpec};

macro_rules! cmd {
    ($name:literal, $summary:literal) => {
        cmd!($name, $summary, &[], &[])
    };
    ($name:literal, $summary:literal, $flags:expr, $pos:expr) => {
        cmd!($name, $summary, $flags, $pos, &[])
    };
    ($name:literal, $summary:literal, $flags:expr, $pos:expr, $children:expr) => {
        CommandSpec {
            name: $name,
            summary: $summary,
            details: "",
            epilog: "",
            flags: $flags,
            positionals: $pos,
            subcommands: $children,
            hidden: false,
        }
    };
}

macro_rules! pos {
    ($name:literal, $required:expr) => {
        pos!($name, "", &[], $required, false)
    };
    ($name:literal, $description:literal, $choices:expr, $required:expr, $joined:expr) => {
        pos!($name, $description, $choices, $required, $joined, "")
    };
    ($name:literal, $description:literal, $choices:expr, $required:expr, $joined:expr, $provider:literal) => {
        PositionalSpec {
            name: $name,
            description: $description,
            choices: $choices,
            required: $required,
            variadic: false,
            join_remaining: $joined,
            runtime_provider: $provider,
        }
    };
}

macro_rules! flag {
    ($name:literal, $description:literal) => {
        flag!($name, $description, "", &[])
    };
    ($name:literal, $description:literal, $value:literal, $choices:expr) => {
        FlagSpec {
            long_name: $name,
            short_name: "",
            value_name: $value,
            description: $description,
            choices: $choices,
            default_value: "",
            repeatable: false,
            required: false,
        }
    };
}

const SCREENSHOT_FLAGS: &[FlagSpec] = &[
    flag!("--save-to-file", "Set save_to_file = true for this call"),
    flag!(
        "--no-save-to-file",
        "Set save_to_file = false for this call"
    ),
    flag!(
        "--copy-to-clipboard",
        "Set copy_to_clipboard = true for this call"
    ),
    flag!(
        "--no-copy-to-clipboard",
        "Set copy_to_clipboard = false for this call"
    ),
    flag!(
        "--pipe-to-command",
        "Set pipe_to_command = true for this call"
    ),
    flag!(
        "--no-pipe-to-command",
        "Set pipe_to_command = false for this call"
    ),
    flag!("--freeze-screen", "Set freeze_screen = true for this call"),
    flag!(
        "--no-freeze-screen",
        "Set freeze_screen = false for this call"
    ),
    flag!(
        "--confirm-region",
        "Set confirm_region = true for this call"
    ),
    flag!(
        "--no-confirm-region",
        "Set confirm_region = false for this call"
    ),
    flag!(
        "--remember-last-region",
        "Set remember_last_region = true for this call"
    ),
    flag!(
        "--no-remember-last-region",
        "Set remember_last_region = false for this call"
    ),
    flag!("--show-cursor", "Set show_cursor = true for this call"),
    flag!("--no-show-cursor", "Set show_cursor = false for this call"),
    flag!("--annotate", "Set annotate = true for this call"),
    flag!("--no-annotate", "Set annotate = false for this call"),
    flag!(
        "--skip-annotate-on-copy-save",
        "Set skip_annotate_on_copy_save = true for this call"
    ),
    flag!(
        "--no-skip-annotate-on-copy-save",
        "Set skip_annotate_on_copy_save = false for this call"
    ),
    flag!("--close-on-copy", "Set close_on_copy = true for this call"),
    flag!(
        "--no-close-on-copy",
        "Set close_on_copy = false for this call"
    ),
    flag!("--close-on-save", "Set close_on_save = true for this call"),
    flag!(
        "--no-close-on-save",
        "Set close_on_save = false for this call"
    ),
    flag!("--copy-on-close", "Set copy_on_close = true for this call"),
    flag!(
        "--no-copy-on-close",
        "Set copy_on_close = false for this call"
    ),
    flag!(
        "--pipe-command",
        "Set pipe_command for this call",
        "<command>",
        &[]
    ),
    flag!(
        "--directory",
        "Set directory for this call; relative paths resolve against the caller's directory",
        "<dir>",
        &[]
    ),
    flag!(
        "--filename-pattern",
        "Set filename_pattern for this call",
        "<pattern>",
        &[]
    ),
    flag!(
        "--append-mode-suffix",
        "Set append_mode_suffix = true for this call"
    ),
    flag!(
        "--no-append-mode-suffix",
        "Set append_mode_suffix = false for this call"
    ),
    flag!(
        "--format",
        "Set format for this call",
        "<format>",
        &["png", "jpeg", "webp", "jxl"]
    ),
    flag!("--quality", "Set quality for this call", "<1-100>", &[]),
    flag!(
        "--geom-only",
        "Print selected region geometry and output name without capturing"
    ),
    flag!(
        "--save-only",
        "Save screenshot directly to this path without copying or annotating",
        "<path>",
        &[]
    ),
];

const MSG_SUBCOMMANDS: &[CommandSpec] = &[
cmd!("annotate", "Draw on the screen over running apps, or annotate an image file; press Z or the Freeze button to capture the background", SCREENSHOT_FLAGS, &[pos!("path", "Image file to annotate instead of the live screen", &[], false, true)]),
cmd!("apply-templates", "Apply configured theme templates for the current palette"),
cmd!("bar-auto-hide-set", "Set auto-hide state for a bar", &[], &[pos!("state", "", &["on", "off", "smart", "true", "false", "1", "0"], true, false), pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bar-hide", "Hide one or all bars and release their layout gaps", &[], &[pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bar-layer-set", "Set one or all bar layers", &[], &[pos!("layer", "", &["top", "overlay", "auto"], true, false), pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bar-peek", "Temporarily reveal or hide an auto-hidden or ghost bar", &[], &[pos!("state", "", &["on", "off", "toggle", "true", "false", "1", "0"], false, false)]),
cmd!("bar-reserve-toggle", "Temporarily toggle reserve space for one or all bars", &[], &[pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bar-show", "Show one or all bars", &[], &[pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bar-toggle", "Toggle visibility for one or all bars", &[], &[pos!("bar-name", false), pos!("monitor-selector", false)]),
cmd!("bluetooth-disable", "Disable Bluetooth"),
cmd!("bluetooth-enable", "Enable Bluetooth"),
cmd!("bluetooth-set", "Set Bluetooth state", &[], &[pos!("state", "", &["on", "off", "true", "false", "1", "0"], true, false)]),
cmd!("bluetooth-status", "Print Bluetooth state"),
cmd!("bluetooth-toggle", "Toggle Bluetooth"),
cmd!("brightness-down", "Decrease brightness (defaults to current monitor)", &[], &[pos!("target", false), pos!("step", false)]),
cmd!("brightness-list-backlight-devices", "List available sysfs backlight device names"),
cmd!("brightness-osd", "Show brightness OSD without changing brightness", &[], &[pos!("value", false)]),
cmd!("brightness-set", "Set brightness (defaults to current monitor)", &[], &[pos!("target", false), pos!("value", true)]),
cmd!("brightness-up", "Increase brightness (defaults to current monitor)", &[], &[pos!("target", false), pos!("step", false)]),
cmd!("caffeine-disable", "Disable caffeine (idle inhibitor)"),
cmd!("caffeine-enable", "Enable caffeine (idle inhibitor)"),
cmd!("caffeine-status", "Print caffeine (idle inhibitor) state"),
cmd!("caffeine-toggle", "Toggle caffeine (idle inhibitor)"),
cmd!("clipboard-clear", "Clear clipboard history"),
cmd!("clipboard-copy", "Copy text to the clipboard", &[], &[pos!("text", true)]),
cmd!("clipboard-pause", "Pause, resume, toggle, or inspect clipboard history recording", &[], &[pos!("state", "", &["on", "off", "toggle", "status", "true", "false", "1", "0"], false, false)]),
cmd!("clipboard-search", "Search live clipboard history and optional text archive", &[], &[pos!("query", "Optional substring query (or --limit N <query>)", &[], false, true)]),
cmd!("clipboard-text", "Print the most recent clipboard text (empty when the selection holds no text)"),
cmd!("color-pick", "Pick a color from the screen and copy its hex value"),
cmd!("color-scheme-get", "Print active color scheme: <source> <name> (source is builtin, wallpaper, community, or custom)"),
cmd!("color-scheme-set", "Set palette source and selection in settings.toml (builtin name, wallpaper generator scheme, community id, or custom scheme folder name)", &[], &[], &[
cmd!("builtin", "Use a built-in palette", &[], &[pos!("name", "", &["Ayu", "Catppuccin", "Dracula", "Eldritch", "Gruvbox", "Kanagawa", "Kaze Shell", "Nord", "Ros\u{e9} Pine", "Tokyo-Night"], true, false)]),
cmd!("wallpaper", "Use a wallpaper generator scheme", &[], &[pos!("name", "", &["m3-tonal-spot", "m3-content", "m3-fruit-salad", "m3-rainbow", "m3-monochrome", "vibrant", "faithful", "soft", "dysfunctional", "muted"], true, false)]),
cmd!("community", "Use a community palette", &[], &[pos!("name", true)]),
cmd!("custom", "Use a custom palette", &[], &[pos!("name", true)]),
]),
cmd!("color-scheme-wallpaper-tonal", "Switch to tonal wallpaper color scheme"),
cmd!("color-scheme-wallpaper-vibrant", "Switch to vibrant wallpaper color scheme"),
cmd!("config-get", "Get a config value", &[], &[pos!("path", "Dotted config path (e.g. theme.shell_mode)", &[], true, false)]),
cmd!("config-set", "Set a config value", &[], &[pos!("path", "Dotted config path (e.g. theme.shell_mode)", &[], true, false), pos!("value", "TOML value; quote strings (e.g. \"'light'\")", &[], true, false)]),
cmd!("config-reload", "Reload the config file"),
cmd!("desktop-widgets-edit", "Open the desktop widgets editor"),
cmd!("desktop-widgets-exit", "Close the desktop widgets editor"),
cmd!("desktop-widgets-hide", "Hide desktop widgets now (runtime only; does not change the saved setting)"),
cmd!("desktop-widgets-show", "Show desktop widgets now (runtime only; does not change the saved setting)"),
cmd!("desktop-widgets-toggle", "Toggle desktop widgets visibility (runtime only; does not change the saved setting)"),
cmd!("desktop-widgets-toggle-edit", "Toggle desktop widgets edit mode"),
cmd!("display-status", "Publish display or recorder status to the shell bar", &[], &[pos!("mode", false), pos!("detail", "", &[], false, true)]),
cmd!("dock-hide", "Hide the dock (persists override)"),
cmd!("dock-reload", "Reload dock configuration"),
cmd!("dock-show", "Show the dock (persists override)"),
cmd!("dock-toggle", "Toggle dock visibility (persists override)"),
cmd!("dpms-off", "Turn monitors off"),
cmd!("dpms-on", "Turn monitors on"),
cmd!("effects-profile-set", "Set the EasyEffects output or input profile", &[], &[pos!("kind", "", &["output", "input"], true, false), pos!("profile", true)]),
cmd!("get-color-scheme", "Print active color scheme: <source> <name> (source is builtin, wallpaper, community, or custom)"),
cmd!("greeter-sync", "Sync wallpaper, colors, and monitor layout to Kaze Shell Greeter"),
cmd!("island-activity", "Publish a live activity pill payload to the island", &[], &[pos!("id", true), pos!("payload", "", &[], false, true)]),
cmd!("island-clear", "Clear an active island activity pill", &[], &[pos!("id", false)]),
cmd!("island-toggle", "Toggle the Dynamic Island bar visibility"),
cmd!("keyboard-backlight-down", "Decrease all keyboard backlights by 5%"),
cmd!("keyboard-backlight-osd", "Show keyboard backlight OSD without changing brightness", &[], &[pos!("value", false)]),
cmd!("keyboard-backlight-set", "Set all keyboard backlights (0-100 percentage)", &[], &[pos!("value", true)]),
cmd!("keyboard-backlight-toggle", "Toggle all keyboard backlights on/off"),
cmd!("keyboard-backlight-up", "Increase all keyboard backlights by 5%"),
cmd!("keyboard-layout-cycle", "Switch to the next keyboard layout"),
cmd!("layout-next", "Cycle the active bar layout preset"),
cmd!("layout-set", "Set and persist the active bar layout preset", &[], &[pos!("preset", true)]),
cmd!("layout-status", "Print the active bar layout preset"),
cmd!("lockscreen-widgets-edit", "Open the lockscreen widgets editor"),
cmd!("lockscreen-widgets-exit", "Close the lockscreen widgets editor"),
cmd!("lockscreen-widgets-toggle-edit", "Toggle lockscreen widgets edit mode"),
cmd!("log-level-set", "Set the console log level", &[], &[pos!("level", "", &["debug", "info", "warn", "error"], true, false)]),
cmd!("log-level-status", "Print the current console log level"),
cmd!("media", "Control active media playback", &[], &[pos!("action", "", &["next", "previous", "toggle", "play", "pause", "stop", "next-player", "previous-player", "volume-up", "volume-down", "volume-set"], true, false), pos!("step", "Volume step for volume-up and volume-down, or value for volume-set", &[], false, false)]),
cmd!("mic-get", "Print microphone volume and mute state"),
cmd!("mic-unmute", "Unmute the microphone"),
cmd!("mic-mute", "Toggle microphone mute"),
cmd!("mic-volume-down", "Decrease microphone volume", &[], &[pos!("step", false)]),
cmd!("mic-volume-osd", "Show the microphone volume OSD without changing volume (defaults to the current volume)", &[], &[pos!("value", false)]),
cmd!("mic-volume-set", "Set microphone volume", &[], &[pos!("value", true)]),
cmd!("mic-volume-up", "Increase microphone volume", &[], &[pos!("step", false)]),
cmd!("network-status", "Print active network state"),
cmd!("network-toggle", "Disconnect the active network, or reconnect when nothing is connected"),
cmd!("nightlight-disable", "Disable night light schedule"),
cmd!("nightlight-enable", "Enable night light schedule"),
cmd!("nightlight-force-toggle", "Toggle forced night light mode"),
cmd!("nightlight-set", "Set night light schedule state", &[], &[pos!("state", "", &["on", "off", "true", "false", "1", "0"], true, false)]),
cmd!("nightlight-status", "Print night light schedule and state"),
cmd!("nightlight-temperature-clear", "Return night light to its scheduled or forced temperature"),
cmd!("nightlight-temperature-set", "Override the night light temperature", &[], &[pos!("kelvin", "Temperature in Kelvin (1000-10000)", &[], true, false)]),
cmd!("nightlight-toggle", "Toggle night light schedule"),
cmd!("notification-clear-active", "Dismiss all currently active notifications"),
cmd!("notification-clear-history", "Clear notification history"),
cmd!("notification-dismiss", "Dismiss an active notification by id", &[], &[pos!("id", true)]),
cmd!("notification-dnd-set", "Set notification Do Not Disturb state", &[], &[pos!("state", "", &["on", "off", "true", "false", "1", "0"], true, false)]),
cmd!("notification-dnd-status", "Print notification Do Not Disturb state"),
cmd!("notification-dnd-toggle", "Toggle notification Do Not Disturb state"),
cmd!("notification-invoke-latest", "Invoke the default action of the most recent active notification"),
cmd!("notification-list", "List active notifications"),
cmd!("notification-show", "Show an internal Kaze Shell notification", &[], &[pos!("summary", true), pos!("body", "", &[], true, true)]),
cmd!("osd-disable", "Disable OSD popups"),
cmd!("osd-enable", "Enable OSD popups"),
cmd!("osd-show", "Show a custom OSD popup", &[], &[pos!("icon", true), pos!("value", "Text shown next to the icon", &[], false, true)]),
cmd!("osd-toggle", "Toggle OSD popups"),
cmd!("panel-close", "Close the active panel, or close the named panel if it is active", &[], &[pos!("id", false)]),
cmd!("panel-open", "Open a panel by id, optionally with context (e.g. launcher, control-center audio)", &[], &[pos!("id", true), pos!("context", false)]),
cmd!("panel-toggle", "Toggle a panel by id, optionally with context (e.g. launcher, control-center audio)", &[], &[pos!("id", true), pos!("context", false)]),
cmd!("plugin", "Dispatch an event to a plugin entry", &[], &[pos!("author/plugin:entry", "", &[], true, false, "plugin_prefix"), pos!("target[:bar-name]", true), pos!("event", true), pos!("payload", false)]),
cmd!("plugins", "Manage plugins and sources (list/enable/disable/update, source list/add/remove)", &[], &[], &[
cmd!("list", "List installed plugins"),
cmd!("enable", "Enable a plugin", &[], &[pos!("author/plugin", "", &[], true, false, "plugins_disabled")]),
cmd!("disable", "Disable a plugin", &[], &[pos!("author/plugin", "", &[], true, false, "plugins_enabled")]),
cmd!("reload", "Reload installed plugins", &[], &[pos!("target", false)]),
cmd!("update", "Update a plugin source", &[], &[pos!("source-name", true)]),
cmd!("source", "Manage plugin sources", &[], &[], &[
cmd!("list", "List plugin sources"),
cmd!("add", "Add a plugin source", &[], &[pos!("name", true), pos!("kind", "", &["git", "path"], true, false), pos!("location", true)]),
cmd!("remove", "Remove a plugin source", &[], &[pos!("name", true)]),
]),
]),
cmd!("plugins-list", "List installed plugins"),
cmd!("power-cycle", "Step through UPower's ordered profile list, forward by default (wraps)", &[], &[pos!("direction", "", &["next", "prev"], false, false)]),
cmd!("power-set", "Set the UPower power profile (e.g. performance, balanced, power-saver)", &[], &[pos!("profile", true)]),
cmd!("screenshot-annotate", "Freeze the screen and annotate it, then copy or save", SCREENSHOT_FLAGS, &[]),
cmd!("screenshot-fullscreen", "Capture the focused monitor by default, pick interactively with pick, or all outputs with all", SCREENSHOT_FLAGS, &[pos!("target", "pick, all, or a monitor connector or description; the focused monitor when omitted", &[], false, true)]),
cmd!("screenshot-region", "Start an interactive region screenshot", SCREENSHOT_FLAGS, &[]),
cmd!("screenshot-window", "Capture the focused window", SCREENSHOT_FLAGS, &[]),
cmd!("session", "Run a built-in session action", &[], &[pos!("action", "", &["lock", "suspend", "lock-and-suspend", "logout", "reboot", "reboot-uefi", "shutdown"], true, false)]),
cmd!("set-color-scheme", "Set palette source and selection in settings.toml", &[], &[pos!("source", "", &["builtin", "wallpaper", "community", "custom"], true, false), pos!("name", "", &[], true, true)]),
cmd!("settings-close", "Close the settings window"),
cmd!("settings-open", "Open the settings window, or focus it if already open, optionally at a specific section", &[], &[pos!("context", false)]),
cmd!("settings-open-plugin", "Open the settings window at a plugin's settings (e.g. kaze-shell/notes)", &[], &[pos!("plugin-id", true)]),
cmd!("settings-open-widget", "Open the settings window at a bar widget; from a widget gesture, targets that widget", &[], &[pos!("bar-name", false), pos!("widget-name", false)]),
cmd!("settings-toggle", "Toggle the settings window, optionally at a specific section", &[], &[pos!("context", false)]),
cmd!("status", "Print current state as JSON"),
cmd!("taskbar-cycle", "Step to the adjacent task or workspace group in the invoking taskbar", &[], &[pos!("direction", "", &["next", "prev"], true, false)]),
cmd!("templates-apply", "Apply configured theme templates for the current palette"),
cmd!("theme-mode-get", "Print the current resolved theme mode"),
cmd!("theme-mode-set", "Set theme mode and persist to settings.toml", &[], &[pos!("mode", "", &["dark", "light", "auto"], true, false)]),
cmd!("theme-mode-toggle", "Toggle theme mode between dark and light"),
cmd!("timer", "Control the built-in focus/Pomodoro countdown timer", &[], &[], &[
cmd!("start", "Start a countdown timer (e.g. 25m, 90s, 1h30m, 05:00)", &[
flag!("--label", "Custom timer label", "<text>", &[]),
flag!("--dnd", "Enable DND while running and restore on finish"),
flag!("--no-dnd", "Keep DND disabled while running"),
], &[pos!("duration", true), pos!("label", "Optional custom timer label", &[], false, true)]),
cmd!("pause", "Pause the running timer"),
cmd!("resume", "Resume a paused timer"),
cmd!("stop", "Stop and clear the timer"),
cmd!("status", "Print timer state as JSON"),
]),
cmd!("volume-down", "Decrease speaker volume", &[], &[pos!("step", false)]),
cmd!("volume-get", "Print speaker volume and mute state"),
cmd!("volume-mute", "Toggle speaker mute"),
cmd!("volume-unmute", "Unmute the speakers"),
cmd!("volume-osd", "Show the volume OSD without changing volume (defaults to the current volume)", &[], &[pos!("value", false)]),
cmd!("volume-set", "Set speaker volume", &[], &[pos!("value", true)]),
cmd!("volume-up", "Increase speaker volume", &[], &[pos!("step", false)]),
cmd!("vm-status", "Publish virtual machine status to the shell bar and VM panel", &[], &[pos!("count", false), pos!("detail", "", &[], false, true)]),
cmd!("wallpaper-get", "Print default wallpaper path, or effective path for an output", &[], &[pos!("connector", false)]),
cmd!("wallpaper-next", "Switch to the next wallpaper immediately", &[], &[pos!("connector", false)]),
cmd!("wallpaper-previous", "Switch to the previous wallpaper immediately", &[], &[pos!("connector", false)]),
cmd!("wallpaper-random", "Switch to a random wallpaper immediately", &[], &[pos!("connector", false)]),
cmd!("wallpaper-set", "Set wallpaper for all or a specific output (persisted)", &[], &[pos!("connector", false), pos!("path", true)]),
cmd!("wifi-connect", "Connect to a Wi-Fi network", &[], &[pos!("ssid", true), pos!("password", false)]),
cmd!("wifi-disable", "Disable Wi-Fi"),
cmd!("wifi-disconnect", "Disconnect from the active Wi-Fi network"),
cmd!("wifi-enable", "Enable Wi-Fi"),
cmd!("wifi-scan", "Scan for available Wi-Fi networks"),
cmd!("wifi-status", "Print Wi-Fi state"),
cmd!("wifi-toggle", "Toggle Wi-Fi"),
cmd!("window-switcher", "Open or close the window switcher overlay", &[], &[pos!("action", "", &["close", "hide", "hold"], false, false), pos!("scope", "", &["all", "output", "workspace", "current"], false, false), pos!("direction", "", &["reverse"], false, false)]),
cmd!("workspace-alert-add", "Add a workspace alert (by number, name, or id)", &[], &[pos!("workspace", true)]),
cmd!("workspace-alert-add-window", "Add a workspace alert for a window", &[], &[pos!("window-id", true)]),
cmd!("workspace-alert-clear", "Clear a workspace alert", &[], &[pos!("workspace", true)]),
cmd!("workspace-alert-clear-all", "Clear all workspace alerts"),
cmd!("workspace-alert-status", "Print workspace alerts"),
cmd!("workspace-switch", "Switch to the adjacent workspace on the target monitor (stops at both ends)", &[], &[pos!("direction", "", &["next", "prev"], true, false)]),
];

pub static MSG_CMD: CommandSpec = cmd!(
    "msg",
    "Send a command to the running instance",
    &[],
    &[],
    MSG_SUBCOMMANDS
);
